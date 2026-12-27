//! The game's Direct3D 11 device and the picture of the automatic suites.

use std::ffi::c_void;

use oxivr_core::abi::{GraphicsLuid, Sizei};
use windows::Win32::Foundation::{HMODULE, LUID, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CLEAR_DEPTH, D3D11_CPU_ACCESS_READ, D3D11_DEPTH_STENCIL_VIEW_DESC,
    D3D11_DSV_DIMENSION_TEXTURE2D, D3D11_DSV_DIMENSION_TEXTURE2DMS, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext1,
    ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIFactory4,
};
use windows::core::Interface;

pub const WHITE: [f32; 4] = [1.0; 4];
pub const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
pub const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

/// Adds the failing step to a Windows error; use with `map_err`.
pub fn at(step: &str) -> impl Fn(windows::core::Error) -> String {
    move |e| format!("{step}: {e}")
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext1,
    pub adapter_name: String,
    pub luid: LUID,
}

impl Gpu {
    /// Another device on the same adapter.
    pub fn second(&self) -> Result<Self, String> {
        let mut luid = GraphicsLuid::default();
        luid.bytes[..4].copy_from_slice(&self.luid.LowPart.to_ne_bytes());
        luid.bytes[4..].copy_from_slice(&self.luid.HighPart.to_ne_bytes());
        Self::new(luid)
    }

    /// Makes a device on the adapter that `ovr_Create` named.
    pub fn new(luid: GraphicsLuid) -> Result<Self, String> {
        let [a, b, c, d, e, f, g, h] = luid.bytes;
        let luid = LUID {
            LowPart: u32::from_ne_bytes([a, b, c, d]),
            HighPart: i32::from_ne_bytes([e, f, g, h]),
        };
        unsafe {
            let factory: IDXGIFactory4 =
                CreateDXGIFactory1().map_err(at("CreateDXGIFactory1 for IDXGIFactory4"))?;
            let adapter: IDXGIAdapter1 = factory
                .EnumAdapterByLuid(luid)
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
            })
        }
    }

    /// A view with a NULL description, as many games make it.
    pub fn target_view(&self, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView, String> {
        let mut view = None;
        unsafe {
            self.device
                .CreateRenderTargetView(texture, None, Some(&mut view))
        }
        .map_err(at("CreateRenderTargetView with a NULL description"))?;
        view.ok_or("CreateRenderTargetView gave no view".into())
    }

    /// Fills a view with one colour, or only a rectangle (left, top, right, bottom) of it.
    pub fn fill(&self, view: &ID3D11RenderTargetView, color: [f32; 4], part: Option<[i32; 4]>) {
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
                .ClearView(view, &color, part.as_ref().map(|p| &p[..]));
        }
    }

    /// Fills a depth texture with one value and returns the view of it.
    pub fn fill_depth(
        &self,
        texture: &ID3D11Texture2D,
        format: DXGI_FORMAT,
        depth: f32,
    ) -> Result<ID3D11DepthStencilView, String> {
        // The texture itself is typeless, so the view names its format.
        let desc = D3D11_DEPTH_STENCIL_VIEW_DESC {
            Format: format,
            ViewDimension: match texture_desc(texture).SampleDesc.Count {
                1 => D3D11_DSV_DIMENSION_TEXTURE2D,
                _ => D3D11_DSV_DIMENSION_TEXTURE2DMS,
            },
            ..Default::default()
        };
        let mut view = None;
        unsafe {
            self.device
                .CreateDepthStencilView(texture, Some(&desc), Some(&mut view))
                .map_err(at("CreateDepthStencilView"))?;
            let view = view.ok_or("CreateDepthStencilView gave no view")?;
            self.context
                .ClearDepthStencilView(&view, D3D11_CLEAR_DEPTH.0, depth, 0);
            Ok(view)
        }
    }

    /// Writes one whole subresource. `row_pitch` is the length of a row of texels, or of a row of
    /// blocks, in bytes.
    pub fn upload(
        &self,
        texture: &ID3D11Texture2D,
        subresource: u32,
        bytes: &[u8],
        row_pitch: u32,
    ) {
        let data = bytes.as_ptr().cast::<c_void>();
        unsafe {
            self.context
                .UpdateSubresource(texture, subresource, None, data, row_pitch, 0);
        }
    }

    /// The largest level of an R8G8B8A8 texture.
    pub fn read_back(&self, texture: &ID3D11Texture2D) -> Result<Picture, String> {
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
            format: desc.Format,
            bytes,
        })
    }
}

/// The texels of an R8G8B8A8 texture, row by row and without gaps.
pub struct Picture {
    pub size: Sizei,
    pub format: DXGI_FORMAT,
    pub bytes: Vec<u8>,
}

impl Picture {
    /// Red, green and blue around a pixel: the mean of 3 x 3. `None` outside the picture.
    pub fn rgb(&self, [x, y]: [i32; 2]) -> Option<[u8; 3]> {
        let Sizei { w, h } = self.size;
        if !(1..w - 1).contains(&x) || !(1..h - 1).contains(&y) {
            return None;
        }
        Some(std::array::from_fn(|channel| {
            let around =
                (y - 1..=y + 1).flat_map(|y| (x - 1..=x + 1).map(move |x| (y * w + x) * 4));
            let sum: u32 = around
                .map(|start| u32::from(self.bytes[start as usize + channel]))
                .sum();
            ((sum + 4) / 9) as u8
        }))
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

    let mut luid = GraphicsLuid::default();
    luid.bytes[..4].copy_from_slice(&LowPart.to_ne_bytes());
    luid.bytes[4..].copy_from_slice(&HighPart.to_ne_bytes());
    let gpu = Gpu::new(luid)?;
    println!(
        "Direct3D 11 device: feature level 11_0 on {}",
        gpu.adapter_name
    );
    Ok(())
}
