//! The game in Direct3D 11.

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::OnceLock;

use oxivr_core::abi::*;
use oxivr_core::textures;
use windows::Win32::Foundation::{HMODULE, LUID, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_VERTEX_BUFFER, D3D11_BUFFER_DESC, D3D11_CLEAR_DEPTH, D3D11_CPU_ACCESS_READ,
    D3D11_CULL_NONE, D3D11_DEPTH_STENCIL_VIEW_DESC, D3D11_DSV_DIMENSION_TEXTURE2D,
    D3D11_DSV_DIMENSION_TEXTURE2DMS, D3D11_FILL_SOLID, D3D11_INPUT_ELEMENT_DESC,
    D3D11_INPUT_PER_VERTEX_DATA, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC,
    D3D11_RENDER_TARGET_VIEW_DESC, D3D11_RTV_DIMENSION_TEXTURE2D, D3D11_RTV_DIMENSION_TEXTURE2DMS,
    D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_IMMUTABLE,
    D3D11_USAGE_STAGING, D3D11_VIEWPORT, D3D11CreateDevice, ID3D11DepthStencilView, ID3D11Device,
    ID3D11DeviceContext1, ID3D11InputLayout, ID3D11PixelShader, ID3D11RasterizerState,
    ID3D11RenderTargetView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_D16_UNORM, DXGI_FORMAT_D24_UNORM_S8_UINT, DXGI_FORMAT_D32_FLOAT,
    DXGI_FORMAT_D32_FLOAT_S8X24_UINT, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R32G32B32A32_FLOAT,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory4,
};
use windows::core::{Interface, PCSTR, s};

use crate::checks::Outcome;
use crate::geometry::Vertex;
use crate::graphics::{self, Picture, Shape, Texture, ovr_luid, windows_luid};
use crate::libovr::{Api, guid};

/// Adds the failing step to a Windows error; use with `map_err`.
pub fn at(step: &str) -> impl Fn(windows::core::Error) -> String {
    move |e| format!("{step}: {e}")
}

/// Passes the corners of `geometry` on. Direct3D 12 uses it too.
const SHADER: &str = r"
struct Corner {
    float4 place : SV_Position;
    float4 color : COLOR;
};

Corner vs_main(float4 place : PLACE, float4 color : COLOR) {
    Corner corner = { place, color };
    return corner;
}

float4 ps_main(Corner corner) : SV_Target {
    return corner.color;
}
";

/// The code of the vertex shader and of the pixel shader.
pub fn shaders() -> Result<[Vec<u8>; 2], String> {
    Ok([
        compile(s!("vs_main"), s!("vs_5_0"))?,
        compile(s!("ps_main"), s!("ps_5_0"))?,
    ])
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>, String> {
    let (mut code, mut errors) = (None, None);
    let result = unsafe {
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            None,
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    let bytes = |blob: &ID3DBlob| unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
            .to_vec()
    };
    result.map_err(|e| {
        let text = errors.as_ref().map(bytes).unwrap_or_default();
        format!("D3DCompile: {e}: {}", String::from_utf8_lossy(&text))
    })?;
    code.as_ref()
        .map(bytes)
        .ok_or("D3DCompile gave no code".into())
}

/// Everything that drawing needs beside the textures and the corners.
struct Pipeline {
    layout: ID3D11InputLayout,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    rasterizer: ID3D11RasterizerState,
}

impl Pipeline {
    fn new(device: &ID3D11Device) -> Result<Self, String> {
        let [vertex_code, pixel_code] = shaders()?;
        let element = |name, offset| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
            AlignedByteOffset: offset,
            InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA,
            ..Default::default()
        };
        let elements = [element(s!("PLACE"), 0), element(s!("COLOR"), 16)];
        // The corners of a face have no fixed order.
        let state = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let (mut layout, mut vertex, mut pixel, mut rasterizer) = (None, None, None, None);
        unsafe {
            device
                .CreateInputLayout(&elements, &vertex_code, Some(&mut layout))
                .map_err(at("CreateInputLayout"))?;
            device
                .CreateVertexShader(&vertex_code, None, Some(&mut vertex))
                .map_err(at("CreateVertexShader"))?;
            device
                .CreatePixelShader(&pixel_code, None, Some(&mut pixel))
                .map_err(at("CreatePixelShader"))?;
            device
                .CreateRasterizerState(&state, Some(&mut rasterizer))
                .map_err(at("CreateRasterizerState"))?;
        }
        match (layout, vertex, pixel, rasterizer) {
            (Some(layout), Some(vertex), Some(pixel), Some(rasterizer)) => Ok(Self {
                layout,
                vertex,
                pixel,
                rasterizer,
            }),
            _ => Err("Direct3D 11 succeeded without an object".into()),
        }
    }
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext1,
    adapter_name: String,
    luid: LUID,
    /// Made by the first drawing, because most sessions only fill their textures.
    pipeline: OnceLock<Pipeline>,
}

impl Gpu {
    /// Makes a device on the adapter that `ovr_Create` named.
    pub fn new(luid: GraphicsLuid) -> Result<Self, String> {
        unsafe {
            let factory: IDXGIFactory4 =
                CreateDXGIFactory1().map_err(at("CreateDXGIFactory1 for IDXGIFactory4"))?;
            let adapter: IDXGIAdapter1 = factory
                .EnumAdapterByLuid(windows_luid(luid))
                .map_err(at("EnumAdapterByLuid"))?;
            Self::on(&adapter)
        }
    }

    fn on(adapter: &IDXGIAdapter1) -> Result<Self, String> {
        let mut device: Option<ID3D11Device> = None;
        unsafe {
            let desc = adapter.GetDesc1().map_err(at("IDXGIAdapter1::GetDesc1"))?;
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                Default::default(),
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
            .map_err(at("D3D11CreateDevice"))?;
            let device = device.ok_or("D3D11CreateDevice gave no device")?;
            let context = device
                .GetImmediateContext()
                .and_then(|context| context.cast())
                .map_err(at("ID3D11DeviceContext1"))?;
            let length = desc.Description.iter().position(|&c| c == 0);
            Ok(Self {
                device,
                context,
                adapter_name: String::from_utf16_lossy(
                    &desc.Description[..length.unwrap_or(desc.Description.len())],
                ),
                luid: desc.AdapterLuid,
                pipeline: OnceLock::new(),
            })
        }
    }

    /// A view with a NULL description, as many games make it.
    pub fn target_view(&self, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView, String> {
        self.view_as(texture, None)
            .map_err(at("CreateRenderTargetView with a NULL description"))?
            .ok_or("CreateRenderTargetView gave no view".into())
    }

    fn view_as(
        &self,
        texture: &ID3D11Texture2D,
        desc: Option<*const D3D11_RENDER_TARGET_VIEW_DESC>,
    ) -> windows::core::Result<Option<ID3D11RenderTargetView>> {
        let mut view = None;
        unsafe {
            self.device
                .CreateRenderTargetView(texture, desc, Some(&mut view))
        }?;
        Ok(view)
    }

    /// A view with a NULL description, except for a texture that has no format of its own.
    fn color_view(
        &self,
        texture: &ID3D11Texture2D,
        desc: &TextureSwapChainDesc,
    ) -> Result<ID3D11RenderTargetView, String> {
        if desc.misc_flags & TEXTURE_MISC_DX_TYPELESS == 0 {
            return self.target_view(texture);
        }
        let plan = textures::plan(Some(desc)).map_err(|code| format!("{desc:?}: {code}"))?;
        let desc = D3D11_RENDER_TARGET_VIEW_DESC {
            Format: DXGI_FORMAT(plan.view_format as i32),
            ViewDimension: match desc.samples {
                1 => D3D11_RTV_DIMENSION_TEXTURE2D,
                _ => D3D11_RTV_DIMENSION_TEXTURE2DMS,
            },
            ..Default::default()
        };
        self.view_as(texture, Some(&desc))
            .map_err(at("CreateRenderTargetView"))?
            .ok_or("CreateRenderTargetView gave no view".into())
    }

    /// The view names its format, because the texture itself is typeless.
    pub fn depth_view(
        &self,
        texture: &ID3D11Texture2D,
        desc: &TextureSwapChainDesc,
    ) -> Result<ID3D11DepthStencilView, String> {
        let desc = D3D11_DEPTH_STENCIL_VIEW_DESC {
            Format: match desc.format {
                FORMAT_D16_UNORM => DXGI_FORMAT_D16_UNORM,
                FORMAT_D24_UNORM_S8_UINT => DXGI_FORMAT_D24_UNORM_S8_UINT,
                FORMAT_D32_FLOAT_S8X24_UINT => DXGI_FORMAT_D32_FLOAT_S8X24_UINT,
                _ => DXGI_FORMAT_D32_FLOAT,
            },
            ViewDimension: match desc.samples {
                1 => D3D11_DSV_DIMENSION_TEXTURE2D,
                _ => D3D11_DSV_DIMENSION_TEXTURE2DMS,
            },
            ..Default::default()
        };
        let mut view = None;
        unsafe {
            self.device
                .CreateDepthStencilView(texture, Some(&desc), Some(&mut view))
        }
        .map_err(at("CreateDepthStencilView"))?;
        view.ok_or("CreateDepthStencilView gave no view".into())
    }

    fn pipeline(&self) -> Result<&Pipeline, String> {
        if let Some(pipeline) = self.pipeline.get() {
            return Ok(pipeline);
        }
        let pipeline = Pipeline::new(&self.device)?;
        Ok(self.pipeline.get_or_init(|| pipeline))
    }
}

/// The Direct3D 11 texture behind a [`Texture`].
pub fn texture(texture: &Texture) -> Result<&ID3D11Texture2D, String> {
    match texture {
        Texture::D3D11(texture) => Ok(texture),
        other => Err(format!("{other:?} is no Direct3D 11 texture")),
    }
}

/// What a call that gives a texture wrote.
fn given(result: OvrResult, buffer: *mut c_void) -> (OvrResult, Option<Texture>) {
    // The call gave us one reference.
    let texture =
        (!buffer.is_null()).then(|| Texture::D3D11(unsafe { ID3D11Texture2D::from_raw(buffer) }));
    (result, texture)
}

impl graphics::Gpu for Gpu {
    fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    fn luid(&self) -> LUID {
        self.luid
    }

    fn second(&self) -> Result<Option<Box<dyn graphics::Gpu>>, String> {
        Ok(Some(Box::new(Self::new(ovr_luid(self.luid))?)))
    }

    fn create_chain(
        &self,
        api: &Api,
        session: Session,
        desc: *const TextureSwapChainDesc,
        chain: *mut SwapChain,
    ) -> OvrResult {
        unsafe { (api.create_chain)(session, self.device.as_raw(), desc, chain) }
    }

    fn chain_buffer(
        &self,
        api: &Api,
        session: Session,
        chain: SwapChain,
        index: i32,
    ) -> (OvrResult, Option<Texture>) {
        let (iid, mut buffer) = (guid(&ID3D11Texture2D::IID), null_mut());
        let result = unsafe { (api.get_chain_buffer)(session, chain, index, iid, &mut buffer) };
        given(result, buffer)
    }

    fn create_mirror(
        &self,
        api: &Api,
        session: Session,
        desc: *const MirrorTextureDesc,
        mirror: *mut Mirror,
        with_options: bool,
    ) -> Option<OvrResult> {
        let device = self.device.as_raw();
        Some(unsafe {
            if with_options {
                (api.create_mirror)(session, device, desc, mirror)
            } else {
                (api.create_mirror_dx)(session, device, desc, mirror)
            }
        })
    }

    fn mirror_buffer(
        &self,
        api: &Api,
        session: Session,
        mirror: Mirror,
    ) -> (OvrResult, Option<Texture>) {
        let (iid, mut buffer) = (guid(&ID3D11Texture2D::IID), null_mut());
        let result = unsafe { (api.get_mirror_buffer)(session, mirror, iid, &mut buffer) };
        given(result, buffer)
    }

    fn shape(&self, texture: &Texture, _: &TextureSwapChainDesc) -> Option<Shape> {
        let desc = texture_desc(self::texture(texture).ok()?);
        Some(Shape {
            mips: desc.MipLevels,
            slices: desc.ArraySize,
            samples: desc.SampleDesc.Count,
        })
    }

    fn fill(
        &self,
        texture: &Texture,
        desc: &TextureSwapChainDesc,
        parts: &[(Option<[i32; 4]>, [f32; 4])],
    ) -> Outcome {
        let view = self.color_view(self::texture(texture)?, desc)?;
        for (part, color) in parts {
            let part = part.map(|[left, top, right, bottom]| {
                [RECT {
                    left,
                    top,
                    right,
                    bottom,
                }]
            });
            unsafe {
                self.context
                    .ClearView(&view, color, part.as_ref().map(|p| &p[..]));
            }
        }
        Ok(())
    }

    fn fill_depth(&self, texture: &Texture, desc: &TextureSwapChainDesc, depth: f32) -> Outcome {
        let view = self.depth_view(self::texture(texture)?, desc)?;
        unsafe {
            self.context
                .ClearDepthStencilView(&view, D3D11_CLEAR_DEPTH.0, depth, 0);
        }
        Ok(())
    }

    fn upload(
        &self,
        texture: &Texture,
        _: &TextureSwapChainDesc,
        subresource: u32,
        bytes: &[u8],
        row_pitch: u32,
    ) -> Outcome {
        let texture = self::texture(texture)?;
        let data = bytes.as_ptr().cast::<c_void>();
        unsafe {
            self.context
                .UpdateSubresource(texture, subresource, None, data, row_pitch, 0);
        }
        Ok(())
    }

    fn draw(
        &self,
        (color, desc): (&Texture, &TextureSwapChainDesc),
        depth: Option<(&Texture, &TextureSwapChainDesc)>,
        vertices: &[Vertex],
    ) -> Outcome {
        // Direct3D makes no empty buffer.
        if vertices.is_empty() {
            return Ok(());
        }
        let pipeline = self.pipeline()?;
        let view = self.color_view(texture(color)?, desc)?;
        let depth = depth
            .map(|(depth, desc)| self.depth_view(texture(depth)?, desc))
            .transpose()?;
        let buffer = D3D11_BUFFER_DESC {
            ByteWidth: size_of_val(vertices) as u32,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA {
            pSysMem: vertices.as_ptr().cast(),
            ..Default::default()
        };
        let mut corners = None;
        let context = &self.context;
        unsafe {
            self.device
                .CreateBuffer(&buffer, Some(&data), Some(&mut corners))
                .map_err(at("CreateBuffer"))?;
            context.OMSetRenderTargets(Some(&[Some(view)]), depth.as_ref());
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: desc.width as f32,
                Height: desc.height as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            context.RSSetState(&pipeline.rasterizer);
            context.IASetInputLayout(&pipeline.layout);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            let stride = size_of::<Vertex>() as u32;
            context.IASetVertexBuffers(0, 1, Some(&corners), Some(&stride), Some(&0));
            context.VSSetShader(&pipeline.vertex, None);
            context.PSSetShader(&pipeline.pixel, None);
            context.Draw(vertices.len() as u32, 0);
        }
        Ok(())
    }

    fn read_back(&self, texture: &Texture, _: &TextureSwapChainDesc) -> Result<Picture, String> {
        let texture = self::texture(texture)?;
        let desc = texture_desc(texture);
        if !matches!(
            desc.Format,
            DXGI_FORMAT_R8G8B8A8_TYPELESS
                | DXGI_FORMAT_R8G8B8A8_UNORM
                | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
        ) {
            return Err(format!("cannot read back a texture of {:?}", desc.Format));
        }
        let staging = D3D11_TEXTURE2D_DESC {
            MipLevels: 1,
            ArraySize: 1,
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
            ..desc
        };
        let (mut copy, mut mapped) = (None, D3D11_MAPPED_SUBRESOURCE::default());
        let mut bytes = Vec::new();
        unsafe {
            self.device
                .CreateTexture2D(&staging, None, Some(&mut copy))
                .map_err(at("CreateTexture2D of a staging texture"))?;
            let copy = copy.ok_or("CreateTexture2D gave no texture")?;
            self.context
                .CopySubresourceRegion(&copy, 0, 0, 0, 0, texture, 0, None);
            self.context
                .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(at("Map"))?;
            for row in 0..desc.Height as usize {
                let start = mapped
                    .pData
                    .cast::<u8>()
                    .add(row * mapped.RowPitch as usize);
                bytes.extend_from_slice(std::slice::from_raw_parts(start, desc.Width as usize * 4));
            }
            self.context.Unmap(&copy, 0);
        }
        Ok(Picture {
            size: Sizei {
                w: desc.Width as i32,
                h: desc.Height as i32,
            },
            bytes,
        })
    }
}

pub fn texture_desc(texture: &ID3D11Texture2D) -> D3D11_TEXTURE2D_DESC {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    desc
}

/// `--probe-gpu`: can Direct3D 11 work here at all? Needs no LibOVR.
pub fn probe() -> i32 {
    match probe_steps() {
        Ok(()) => 0,
        Err(text) => {
            eprintln!("oxivr-testgame: {text}");
            2
        }
    }
}

fn probe_steps() -> Result<(), String> {
    let adapter = unsafe {
        CreateDXGIFactory1::<IDXGIFactory1>()
            .map_err(at("CreateDXGIFactory1"))?
            .EnumAdapters1(0)
            .map_err(at("EnumAdapters1(0)"))?
    };
    let desc = unsafe { adapter.GetDesc1() }.map_err(at("IDXGIAdapter1::GetDesc1"))?;
    let LUID { LowPart, HighPart } = desc.AdapterLuid;
    let name = String::from_utf16_lossy(&desc.Description);
    println!(
        "adapter: {}, LUID {HighPart:#x}:{LowPart:#x}",
        name.trim_end_matches('\0')
    );

    let gpu = Gpu::new(ovr_luid(desc.AdapterLuid))?;
    println!(
        "Direct3D 11 device: feature level 11_0 on {}",
        gpu.adapter_name
    );
    Ok(())
}
