//! Draws the layers of a frame into one picture per eye, on the device of the OpenXR session.
//!
//! `oxivr_core::compose` decides what each draw shows; `compose.hlsl` does it.
#![cfg(windows)]

use std::ffi::c_void;
use std::time::Instant;

use oxivr_core::abi::*;
use oxivr_core::compose::{
    Constants, DISTANCE_DEPTH, DISTANCE_DEPTH_24, DISTANCE_DEPTH_MS, Draw, KIND_CUBE,
    View as EyeView,
};
use oxivr_core::textures::TexturePlan;
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_IEEE_STRICTNESS, D3DCompile};
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_D32_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::core::{Interface, PCSTR, s};

use crate::d3d11::create;
use crate::guard::{OvrError, Result};
use crate::log;

const SHADER: &str = include_str!("compose.hlsl");

/// The textures of one layer for one eye. A draw without the view it needs shows nothing.
#[derive(Clone, Default)]
pub struct Source {
    /// A `TEXTURE2DARRAY` view.
    pub flat: Option<ID3D11ShaderResourceView>,
    /// A `TEXTURECUBEARRAY` view.
    pub cube: Option<ID3D11ShaderResourceView>,
    /// A `TEXTURE2DARRAY` view.
    pub depth: Option<ID3D11ShaderResourceView>,
    /// A `TEXTURE2DMSARRAY` view, in place of `depth`.
    pub depth_ms: Option<ID3D11ShaderResourceView>,
    /// A `TEXTURE2DARRAY` view of integers, in place of `depth`. The low 24 bits are the depth.
    pub depth_24: Option<ID3D11ShaderResourceView>,
}

/// Where a picture goes.
pub struct Target<'a> {
    pub color: &'a ID3D11RenderTargetView,
    /// As large as the colour texture. Without it the layers only cover each other in order.
    pub depth: Option<&'a ID3D11DepthStencilView>,
    /// The part of the texture that the picture fills.
    pub part: Recti,
}

/// Fills the private texture of a chain, see `TexturePlan::copy`.
pub struct Copy {
    /// One texture with a slice for each face, or one texture for each face.
    pub from: Vec<ID3D11Texture2D>,
    pub to: ID3D11Texture2D,
    /// All mips of `to`.
    pub view: ID3D11ShaderResourceView,
    pub plan: TexturePlan,
}

/// The pipeline objects on one device.
pub struct Compositor {
    context: ID3D11DeviceContext1,
    /// `None` on a device that cannot be locked; `d3d11::protect` logs that.
    lock: Option<ID3D11Multithread>,
    state: ID3DDeviceContextState,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    view: ID3D11Buffer,
    layer: ID3D11Buffer,
    trilinear: ID3D11SamplerState,
    anisotropic: ID3D11SamplerState,
    rasterizer: ID3D11RasterizerState,
    blend: ID3D11BlendState,
    no_color: ID3D11BlendState,
    depth_off: ID3D11DepthStencilState,
    depth_test: ID3D11DepthStencilState,
    depth_write: ID3D11DepthStencilState,
}

fn failed(step: &str, error: impl std::fmt::Display) -> OvrError {
    OvrError::new(ERROR_INITIALIZE, format!("compositor: {step}: {error}"))
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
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
            D3DCOMPILE_IEEE_STRICTNESS,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    // SAFETY: a blob owns this many bytes.
    let bytes = |blob: &ID3DBlob| unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
            .to_vec()
    };
    result.map_err(|error| {
        let text = errors.as_ref().map(bytes).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        failed("D3DCompile", format!("{error}: {text}"))
    })?;
    code.as_ref()
        .map(bytes)
        .ok_or_else(|| failed("D3DCompile", "no code"))
}

impl Compositor {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let start = Instant::now();
        let device1: ID3D11Device1 = device
            .cast()
            .map_err(|error| failed("ID3D11Device1", error))?;
        let context = unsafe { device1.GetImmediateContext1() }
            .map_err(|error| failed("ID3D11DeviceContext1", error))?;
        let lock = context.cast().ok();

        // Direct3D wants the same choice here as for the device.
        let single = unsafe { device.GetCreationFlags() } & D3D11_CREATE_DEVICE_SINGLETHREADED.0;
        let flags = if single != 0 {
            D3D11_1_CREATE_DEVICE_CONTEXT_STATE_SINGLETHREADED.0 as u32
        } else {
            0
        };
        let state = create("CreateDeviceContextState", |out| unsafe {
            device1.CreateDeviceContextState(
                flags,
                &[device.GetFeatureLevel()],
                D3D11_SDK_VERSION,
                &ID3D11Device::IID,
                None,
                out,
            )
        })?;

        let vertex_code = compile(s!("vs_main"), s!("vs_5_0"))?;
        let pixel_code = compile(s!("ps_main"), s!("ps_5_0"))?;
        let buffer = |size: usize| {
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: size as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            create("CreateBuffer", |out| unsafe {
                device.CreateBuffer(&desc, None, out)
            })
        };
        let sampler = |filter| {
            let desc = D3D11_SAMPLER_DESC {
                Filter: filter,
                // Transparent black outside the texture.
                AddressU: D3D11_TEXTURE_ADDRESS_BORDER,
                AddressV: D3D11_TEXTURE_ADDRESS_BORDER,
                AddressW: D3D11_TEXTURE_ADDRESS_BORDER,
                MipLODBias: -0.25,
                MaxAnisotropy: 4,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            create("CreateSamplerState", |out| unsafe {
                device.CreateSamplerState(&desc, out)
            })
        };
        let rasterizer = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let blend = |write_mask: i32| {
            let mut desc = D3D11_BLEND_DESC::default();
            // The picture stays opaque, so alpha is never written.
            desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: write_mask as u8,
            };
            create("CreateBlendState", |out| unsafe {
                device.CreateBlendState(&desc, out)
            })
        };
        let depth = |test: bool, write_mask| {
            let desc = D3D11_DEPTH_STENCIL_DESC {
                DepthEnable: test.into(),
                DepthWriteMask: write_mask,
                DepthFunc: D3D11_COMPARISON_LESS_EQUAL,
                ..Default::default()
            };
            create("CreateDepthStencilState", |out| unsafe {
                device.CreateDepthStencilState(&desc, out)
            })
        };

        let compositor = Self {
            context,
            lock,
            state,
            vertex: create("CreateVertexShader", |out| unsafe {
                device.CreateVertexShader(&vertex_code, None, out)
            })?,
            pixel: create("CreatePixelShader", |out| unsafe {
                device.CreatePixelShader(&pixel_code, None, out)
            })?,
            view: buffer(size_of::<[f32; 4]>())?,
            layer: buffer(size_of::<Constants>())?,
            trilinear: sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR)?,
            anisotropic: sampler(D3D11_FILTER_ANISOTROPIC)?,
            rasterizer: create("CreateRasterizerState", |out| unsafe {
                device.CreateRasterizerState(&rasterizer, out)
            })?,
            blend: blend(
                D3D11_COLOR_WRITE_ENABLE_RED.0
                    | D3D11_COLOR_WRITE_ENABLE_GREEN.0
                    | D3D11_COLOR_WRITE_ENABLE_BLUE.0,
            )?,
            no_color: blend(0)?,
            depth_off: depth(false, D3D11_DEPTH_WRITE_MASK_ZERO)?,
            depth_test: depth(true, D3D11_DEPTH_WRITE_MASK_ZERO)?,
            depth_write: depth(true, D3D11_DEPTH_WRITE_MASK_ALL)?,
        };
        let time = start.elapsed().as_millis();
        log::write(LOG_INFO, &format!("compositor ready after {time} ms"));
        Ok(compositor)
    }

    /// Runs `body` with our pipeline state. No other thread of the game can draw meanwhile, so
    /// `body` must not wait for one.
    pub fn with_state<T>(&self, body: impl FnOnce(&Painter) -> T) -> T {
        let _swapped = Swapped::new(self);
        let context = &self.context;
        unsafe {
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.vertex, None);
            context.VSSetConstantBuffers(0, Some(&[Some(self.view.clone())]));
            context.RSSetState(&self.rasterizer);
            context.PSSetShader(&self.pixel, None);
            context.PSSetConstantBuffers(1, Some(&[Some(self.layer.clone())]));
        }
        body(&Painter(self))
    }
}

/// Gives the game its state and its context back, after a panic too.
struct Swapped<'a> {
    compositor: &'a Compositor,
    game: Option<ID3DDeviceContextState>,
}

impl<'a> Swapped<'a> {
    fn new(compositor: &'a Compositor) -> Self {
        let mut game = None;
        unsafe {
            if let Some(lock) = &compositor.lock {
                lock.Enter();
            }
            compositor
                .context
                .SwapDeviceContextState(&compositor.state, Some(&mut game));
        }
        Self { compositor, game }
    }
}

impl Drop for Swapped<'_> {
    fn drop(&mut self) {
        let Compositor { context, lock, .. } = self.compositor;
        unsafe {
            // Our state must not keep textures of the game alive.
            context.ClearState();
            context.SwapDeviceContextState(self.game.as_ref(), None);
            if let Some(lock) = lock {
                lock.Leave();
            }
        }
    }
}

/// Draws while our pipeline state is active.
pub struct Painter<'a>(&'a Compositor);

impl Painter<'_> {
    pub fn copy(&self, copy: &Copy) {
        let context = &self.0.context;
        let Copy {
            from,
            to,
            view,
            plan,
        } = copy;
        let (mut source, mut target) = Default::default();
        unsafe {
            from[0].GetDesc(&mut source);
            to.GetDesc(&mut target);
        }
        let slices = if plan.cube { 6 } else { 1 };
        // The others are made below.
        let levels = if plan.auto_mips { 1 } else { target.MipLevels };
        for slice in 0..slices {
            let (from, from_slice) = match &from[..] {
                [from] => (from, slice),
                faces => (&faces[slice as usize], 0),
            };
            for level in 0..levels {
                let from_index = from_slice * source.MipLevels + level;
                let to_index = slice * target.MipLevels + level;
                unsafe {
                    if source.SampleDesc.Count > 1 {
                        let format = DXGI_FORMAT(plan.view_format as i32);
                        context.ResolveSubresource(to, to_index, from, from_index, format);
                    } else {
                        context
                            .CopySubresourceRegion(to, to_index, 0, 0, 0, from, from_index, None);
                    }
                }
            }
        }
        if plan.auto_mips {
            unsafe { context.GenerateMips(view) };
        }
    }

    /// Makes the whole texture opaque black and empties the depth buffer.
    pub fn clear(&self, target: &Target) {
        let context = &self.0.context;
        unsafe {
            context.ClearRenderTargetView(target.color, &[0.0, 0.0, 0.0, 1.0]);
            if let Some(depth) = target.depth {
                context.ClearDepthStencilView(depth, D3D11_CLEAR_DEPTH.0, 1.0, 0);
            }
        }
    }

    /// Draws the layers of one eye, bottom first. `Draw::layer` is the index into `sources`.
    pub fn draw(&self, target: &Target, view: &EyeView, draws: &[Draw], sources: &[Source]) {
        let Compositor {
            context,
            blend,
            no_color,
            depth_off,
            depth_test,
            depth_write,
            ..
        } = self.0;
        let Recti { pos, size } = target.part;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: pos.x as f32,
            TopLeftY: pos.y as f32,
            Width: size.w as f32,
            Height: size.h as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let fov = view.fov;
        self.fill(&self.0.view, &[fov.left, fov.right, fov.up, fov.down]);
        unsafe {
            context.OMSetRenderTargets(Some(&[Some(target.color.clone())]), target.depth);
            context.RSSetViewports(Some(&[viewport]));
        }

        // shortcut: every layer runs over the whole view; limit it to the panel's rectangle if
        // GPU times show a need
        for (index, draw) in draws.iter().enumerate() {
            let Some(source) = sources.get(draw.layer) else {
                continue;
            };
            let mut constants = draw.constants;
            if constants.distance_from == DISTANCE_DEPTH && source.depth_ms.is_some() {
                constants.distance_from = DISTANCE_DEPTH_MS;
            }
            if constants.distance_from == DISTANCE_DEPTH && source.depth_24.is_some() {
                constants.distance_from = DISTANCE_DEPTH_24;
            }
            let picture = if constants.kind == KIND_CUBE {
                &source.cube
            } else {
                &source.flat
            };
            let no_depth = constants.distance_from == DISTANCE_DEPTH && source.depth.is_none();
            if picture.is_none() || no_depth {
                continue;
            }
            let sampler = if draw.high_quality {
                &self.0.anisotropic
            } else {
                &self.0.trilinear
            };
            let views = [
                &source.flat,
                &source.cube,
                &source.depth,
                &source.depth_ms,
                &source.depth_24,
            ];
            unsafe {
                context.PSSetShaderResources(0, Some(&views.map(Option::clone)));
                context.PSSetSamplers(0, Some(&[Some(sampler.clone())]));
            }
            let pass = |constants: &Constants, blend: &ID3D11BlendState, depth| {
                self.fill(&self.0.layer, constants);
                unsafe {
                    context.OMSetBlendState(blend, None, u32::MAX);
                    context.OMSetDepthStencilState(depth, 0);
                    context.Draw(3, 0);
                }
            };
            if !(draw.depth && target.depth.is_some()) {
                pass(&constants, blend, depth_off);
                continue;
            }
            pass(&constants, blend, depth_test);
            // Transparent pixels show, but hide nothing, so depth needs a pass of its own.
            if index + 1 < draws.len() {
                constants.solid = 1;
                pass(&constants, no_color, depth_write);
            }
        }
    }

    /// `buffer` was made with the size of `T`.
    fn fill<T>(&self, buffer: &ID3D11Buffer, data: &T) {
        let data = (&raw const *data).cast::<c_void>();
        unsafe {
            self.0
                .context
                .UpdateSubresource(buffer, 0, None, data, 0, 0)
        };
    }
}

/// A depth buffer for [`Target::depth`].
pub fn depth_view(device: &ID3D11Device, size: Sizei) -> Result<ID3D11DepthStencilView> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size.w as u32,
        Height: size.h as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_D32_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32,
        ..Default::default()
    };
    let texture = create("CreateTexture2D for depth", |out| unsafe {
        device.CreateTexture2D(&desc, None, out)
    })?;
    create("CreateDepthStencilView", |out| unsafe {
        device.CreateDepthStencilView(&texture, None, out)
    })
}

/// On the software adapter WARP, so they need no graphics card and no OpenXR.
#[cfg(test)]
mod tests {
    use oxivr_core::compose::*;
    use oxivr_core::textures::{self, plan};
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::*;

    const SQUARE: FovPort = FovPort {
        up: 1.0,
        down: 1.0,
        left: 1.0,
        right: 1.0,
    };
    const FULL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    const CENTER: [u32; 2] = [32, 32];
    /// Width and height of a target.
    const SIZE: u32 = 64;
    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLACK: [u8; 4] = [0, 0, 0, 255];

    struct Gpu {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        compositor: Compositor,
    }

    struct Picture {
        width: u32,
        pixels: Vec<[u8; 4]>,
    }

    impl Picture {
        fn at(&self, [x, y]: [u32; 2]) -> [u8; 4] {
            self.pixels[(y * self.width + x) as usize]
        }
    }

    impl Gpu {
        fn new() -> Self {
            Self::with_flags(Default::default())
        }

        fn with_flags(flags: D3D11_CREATE_DEVICE_FLAG) -> Self {
            let device = crate::d3d11::warp(flags);
            crate::d3d11::protect(&device);
            Self {
                context: unsafe { device.GetImmediateContext() }.unwrap(),
                compositor: Compositor::new(&device).unwrap(),
                device,
            }
        }

        fn texture(&self, desc: &D3D11_TEXTURE2D_DESC) -> ID3D11Texture2D {
            create("CreateTexture2D", |out| unsafe {
                self.device.CreateTexture2D(desc, None, out)
            })
            .unwrap()
        }

        fn upload(
            &self,
            texture: &ID3D11Texture2D,
            subresource: u32,
            [w, h]: [u32; 2],
            pixel: impl Fn(u32, u32) -> [u8; 4],
        ) {
            let pixels: Vec<_> = (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .map(|(x, y)| pixel(x, y))
                .collect();
            let data = pixels.as_ptr().cast();
            unsafe {
                self.context
                    .UpdateSubresource(texture, subresource, None, data, w * 4, 0)
            };
        }

        fn read(&self, texture: &ID3D11Texture2D, subresource: u32, [w, h]: [u32; 2]) -> Picture {
            let mut format = Default::default();
            unsafe { texture.GetDesc(&mut format) };
            let staging = self.texture(&D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..color_desc(format.Format, [w, h])
            });
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            let mut pixels = Vec::new();
            unsafe {
                self.context.CopySubresourceRegion(
                    &staging,
                    0,
                    0,
                    0,
                    0,
                    texture,
                    subresource,
                    None,
                );
                self.context
                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .unwrap();
                for y in 0..h {
                    let row = mapped
                        .pData
                        .cast::<u8>()
                        .add((y * mapped.RowPitch) as usize);
                    pixels.extend_from_slice(std::slice::from_raw_parts(row.cast(), w as usize));
                }
                self.context.Unmap(&staging, 0);
            }
            Picture { width: w, pixels }
        }

        fn view(
            &self,
            texture: &ID3D11Texture2D,
            format: DXGI_FORMAT,
            dimension: D3D_SRV_DIMENSION,
        ) -> Option<ID3D11ShaderResourceView> {
            let mut desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: dimension,
                ..Default::default()
            };
            match dimension {
                D3D_SRV_DIMENSION_TEXTURE2DMSARRAY => {
                    desc.Anonymous.Texture2DMSArray = D3D11_TEX2DMS_ARRAY_SRV {
                        FirstArraySlice: 0,
                        ArraySize: 1,
                    }
                }
                D3D_SRV_DIMENSION_TEXTURECUBEARRAY => {
                    desc.Anonymous.TextureCubeArray = D3D11_TEXCUBE_ARRAY_SRV {
                        MipLevels: u32::MAX,
                        NumCubes: 1,
                        ..Default::default()
                    }
                }
                _ => {
                    desc.Anonymous.Texture2DArray = D3D11_TEX2D_ARRAY_SRV {
                        MipLevels: u32::MAX,
                        ArraySize: 1,
                        ..Default::default()
                    }
                }
            }
            let view = create("CreateShaderResourceView", |out| unsafe {
                self.device
                    .CreateShaderResourceView(texture, Some(&desc), out)
            });
            Some(view.unwrap())
        }

        fn flat(
            &self,
            format: DXGI_FORMAT,
            size: [u32; 2],
            pixel: impl Fn(u32, u32) -> [u8; 4],
        ) -> Source {
            let texture = self.texture(&color_desc(format, size));
            self.upload(&texture, 0, size, pixel);
            Source {
                flat: self.view(&texture, format, D3D_SRV_DIMENSION_TEXTURE2DARRAY),
                ..Default::default()
            }
        }

        fn solid(&self, color: [u8; 4]) -> Source {
            self.flat(DXGI_FORMAT_R8G8B8A8_UNORM, [4, 4], |_, _| color)
        }

        /// Red is the column and green the row, so a pixel tells where it was sampled.
        fn ramp(&self) -> Source {
            self.flat(DXGI_FORMAT_R8G8B8A8_UNORM, [256, 256], |x, y| {
                [x as u8, y as u8, 255, 255]
            })
        }

        /// A depth texture with one value everywhere, as large as the target.
        fn depth(
            &self,
            samples: u32,
            value: f32,
        ) -> (ID3D11DepthStencilView, Option<ID3D11ShaderResourceView>) {
            let texture = self.texture(&D3D11_TEXTURE2D_DESC {
                BindFlags: (D3D11_BIND_DEPTH_STENCIL.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: samples,
                    Quality: 0,
                },
                ..color_desc(DXGI_FORMAT_R32_TYPELESS, [SIZE; 2])
            });
            let (of_target, of_source) = if samples > 1 {
                (
                    D3D11_DSV_DIMENSION_TEXTURE2DMS,
                    D3D_SRV_DIMENSION_TEXTURE2DMSARRAY,
                )
            } else {
                (
                    D3D11_DSV_DIMENSION_TEXTURE2D,
                    D3D_SRV_DIMENSION_TEXTURE2DARRAY,
                )
            };
            let desc = D3D11_DEPTH_STENCIL_VIEW_DESC {
                Format: DXGI_FORMAT_D32_FLOAT,
                ViewDimension: of_target,
                ..Default::default()
            };
            let target = create("CreateDepthStencilView", |out| unsafe {
                self.device
                    .CreateDepthStencilView(&texture, Some(&desc), out)
            })
            .unwrap();
            unsafe {
                self.context
                    .ClearDepthStencilView(&target, D3D11_CLEAR_DEPTH.0, value, 0)
            };
            (
                target,
                self.view(&texture, DXGI_FORMAT_R32_FLOAT, of_source),
            )
        }

        fn target(&self, texture: &ID3D11Texture2D) -> ID3D11RenderTargetView {
            create("CreateRenderTargetView", |out| unsafe {
                self.device.CreateRenderTargetView(texture, None, out)
            })
            .unwrap()
        }

        fn draw_on(
            &self,
            format: DXGI_FORMAT,
            size: [u32; 2],
            draws: &[Draw],
            sources: &[Source],
        ) -> Picture {
            let texture = self.texture(&color_desc(format, size));
            let color = self.target(&texture);
            let size_i = Sizei {
                w: size[0] as i32,
                h: size[1] as i32,
            };
            let depth = depth_view(&self.device, size_i).unwrap();
            let target = Target {
                color: &color,
                depth: Some(&depth),
                part: Recti {
                    size: size_i,
                    ..Default::default()
                },
            };
            let view = EyeView {
                pose: Posef::IDENTITY,
                fov: SQUARE,
                size: size_i,
            };
            self.compositor.with_state(|painter| {
                painter.clear(&target);
                painter.draw(&target, &view, draws, sources);
            });
            self.read(&texture, 0, size)
        }

        fn draw(&self, draws: &[Draw], sources: &[Source]) -> Picture {
            self.draw_on(DXGI_FORMAT_R8G8B8A8_UNORM, [SIZE; 2], draws, sources)
        }

        /// The place in the texture where a pixel was sampled, `None` where nothing was drawn.
        fn uv(&self, constants: Constants, pixel: [u32; 2]) -> Option<[f32; 2]> {
            let [r, g, b, a] = self.draw(&[draw(0, constants)], &[self.ramp()]).at(pixel);
            assert_eq!(a, 255);
            assert!(b == 0 || b >= 254, "half transparent: {b}");
            (b != 0).then(|| [r, g].map(|level| (f32::from(level) + 0.5) / 256.0))
        }
    }

    fn color_desc(format: DXGI_FORMAT, [w, h]: [u32; 2]) -> D3D11_TEXTURE2D_DESC {
        D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            ..Default::default()
        }
    }

    /// A layer without rotation, seen from `eye`, that shows the whole texture.
    fn constants(kind: u32, eye: [f32; 3], map: [[f32; 4]; 3]) -> Constants {
        Constants {
            ray: [
                [1.0, 0.0, 0.0, eye[0]],
                [0.0, 1.0, 0.0, eye[1]],
                [0.0, 0.0, 1.0, eye[2]],
            ],
            map,
            rect: FULL,
            depth_rect: FULL,
            kind,
            ..Default::default()
        }
    }

    fn draw(layer: usize, constants: Constants) -> Draw {
        Draw {
            layer,
            constants,
            high_quality: false,
            depth: true,
        }
    }

    /// An eye layer with the view of the target and no depth.
    fn eye_layer() -> Constants {
        Constants {
            distance_from: DISTANCE_FARTHEST,
            ..constants(
                KIND_EYE,
                [0.0; 3],
                [[1.0, 2.0, 1.0, 2.0], [0.0; 4], [0.0; 4]],
            )
        }
    }

    /// An eye layer whose depth texture holds 0.05, which means 2 m.
    fn scene() -> Constants {
        Constants {
            distance_from: DISTANCE_DEPTH,
            projection: [0.0, 0.1, -1.0, 1.0],
            ..eye_layer()
        }
    }

    fn quad(metres: f32, w: f32, h: f32) -> Constants {
        constants(
            KIND_QUAD,
            [0.0, 0.0, metres],
            [[w, h, 0.0, 0.0], [0.0; 4], [0.0; 4]],
        )
    }

    /// A quad that fills the view.
    fn panel(metres: f32) -> Constants {
        quad(metres, 4.0 * metres, 4.0 * metres)
    }

    /// The tangents of the middle of a pixel, x right and y up.
    fn tangent([x, y]: [u32; 2]) -> [f32; 2] {
        [(x as f32 + 0.5) / 32.0 - 1.0, 1.0 - (y as f32 + 0.5) / 32.0]
    }

    #[track_caller]
    fn assert_uv(actual: Option<[f32; 2]>, u: f32, v: f32) {
        let [x, y] = actual.expect("a pixel");
        assert!(
            (x - u).abs() < 0.01 && (y - v).abs() < 0.01,
            "{x} {y} is not {u} {v}"
        );
    }

    #[test]
    fn shaders_compile() {
        compile(s!("vs_main"), s!("vs_5_0")).unwrap();
        compile(s!("ps_main"), s!("ps_5_0")).unwrap();
    }

    #[test]
    fn device_made_for_one_thread() {
        let gpu = Gpu::with_flags(D3D11_CREATE_DEVICE_SINGLETHREADED);
        let picture = gpu.draw(&[draw(0, eye_layer())], &[gpu.solid(RED)]);
        assert_eq!(picture.at(CENTER), RED);
    }

    #[test]
    fn eye_and_matrix() {
        let gpu = Gpu::new();
        let pixel = [40, 10];
        let [x, y] = tangent(pixel);
        let (u, v) = (0.5 + x / 2.0, 0.5 - y / 2.0);
        assert_uv(gpu.uv(eye_layer(), pixel), u, v);

        let part = Constants {
            rect: [0.5, 0.25, 0.5, 0.5],
            ..eye_layer()
        };
        assert_uv(gpu.uv(part, pixel), 0.5 + u / 2.0, 0.25 + v / 2.0);
        let mirrored = Constants {
            bottom_left: 1,
            ..part
        };
        assert_uv(gpu.uv(mirrored, pixel), 0.5 + u / 2.0, 0.75 - v / 2.0);

        let map = [
            [0.25, 0.0, 0.5, 0.0],
            [0.0, 0.125, 0.0, 0.5],
            [0.0, 0.0, 0.5, 0.5],
        ];
        let matrix = constants(KIND_MATRIX, [0.0; 3], map);
        assert_uv(gpu.uv(matrix, pixel), 0.5 + x / 4.0, 0.5 - y / 8.0);
    }

    #[test]
    fn octilinear() {
        let gpu = Gpu::new();
        let map = [
            [1.0, 2.0, 1.0, 2.0],
            [1.0, 3.0, 0.5, 2.0],
            [0.25, 0.75, 0.4, 0.6],
        ];
        let layer = constants(KIND_OCTILINEAR, [0.0; 3], map);
        // Right and down, then left and up. Worked out by hand.
        assert_uv(gpu.uv(layer, [40, 44]), 0.5591, 0.6727);
        assert_uv(gpu.uv(layer, [20, 12]), 0.1420, 0.1803);
    }

    #[test]
    fn quad_and_cylinder() {
        let gpu = Gpu::new();
        let pixel = [40, 28];
        let [x, y] = tangent(pixel);
        let panel = quad(2.0, 2.0, 1.0);
        assert_uv(gpu.uv(panel, pixel), 0.5 + x, 0.5 - 2.0 * y);
        assert_eq!(gpu.uv(panel, [10, 10]), None);
        assert_eq!(gpu.uv(quad(-2.0, 2.0, 1.0), pixel), None);

        // Radius 2, one radian to each side, 2 m high.
        let map = [[2.0, 2.0, 2.0, 0.0], [0.0; 4], [0.0; 4]];
        let cylinder = constants(KIND_CYLINDER, [0.0; 3], map);
        let far = 2.0 / (x * x + 1.0).sqrt();
        assert_uv(
            gpu.uv(cylinder, pixel),
            0.5 + x.atan() / 2.0,
            0.5 - y * far / 2.0,
        );
        // It is behind the viewer.
        let behind = constants(KIND_CYLINDER, [0.0, 0.0, -5.0], map);
        assert_eq!(gpu.uv(behind, pixel), None);
    }

    #[test]
    fn cube_faces() {
        let gpu = Gpu::new();
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let texture = gpu.texture(&D3D11_TEXTURE2D_DESC {
            ArraySize: 6,
            MiscFlags: D3D11_RESOURCE_MISC_TEXTURECUBE.0 as u32,
            ..color_desc(format, [64, 64])
        });
        for face in 0..6 {
            gpu.upload(&texture, face, [64, 64], |x, y| {
                [4 * x as u8, 4 * y as u8, 40 * face as u8 + 20, 255]
            });
        }
        let source = Source {
            cube: gpu.view(&texture, format, D3D_SRV_DIMENSION_TEXTURECUBEARRAY),
            ..Default::default()
        };
        let pixel = [40, 10];
        let [x, y] = tangent(pixel);
        // Direct3D looks at a cube from outside, so the picture is mirrored.
        let level = |part: f32| (part * 64.0 - 0.5) * 4.0;
        let expected = [level(0.5 - x / 2.0), level(0.5 - y / 2.0)];

        let ahead = constants(KIND_CUBE, [0.0; 3], [[0.0; 4]; 3]);
        // A quarter turn, so the viewer looks along +X.
        let right = Constants {
            ray: [
                [0.0, 0.0, -1.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
            ],
            ..ahead
        };
        for (layer, face) in [(ahead, 5), (right, 0)] {
            let color = gpu
                .draw(&[draw(0, layer)], std::slice::from_ref(&source))
                .at(pixel);
            assert_eq!(color[2], 40 * face + 20);
            for (actual, expected) in color.into_iter().zip(expected) {
                assert!((f32::from(actual) - expected).abs() < 3.0, "{color:?}");
            }
        }

        // A cube in a flat layer and a flat texture in a cube layer show nothing.
        let flat = gpu.draw(&[draw(0, eye_layer())], &[source]);
        assert_eq!(flat.at(pixel), BLACK);
        let cube = gpu.draw(&[draw(0, ahead)], &[gpu.ramp()]);
        assert_eq!(cube.at(pixel), BLACK);
    }

    #[test]
    fn premultiplied_blending() {
        let gpu = Gpu::new();
        let sources = [
            gpu.solid([100, 200, 0, 255]),
            gpu.solid([50, 0, 0, 128]),
            gpu.solid([0, 0, 30, 0]),
        ];
        let draws = [0, 1, 2].map(|layer| draw(layer, eye_layer()));
        let [r, g, b, a] = gpu.draw(&draws, &sources).at(CENTER);
        assert!(r.abs_diff(100) <= 1 && g.abs_diff(100) <= 1, "{r} {g}");
        assert_eq!((b, a), (30, 255));
    }

    #[test]
    fn layers_hide_each_other_by_distance() {
        let gpu = Gpu::new();
        // 24 bits of 0.05 below the stencil bits, which must not count.
        let raw = ((0.05 * 16777215.0) as u32 | 0xAB00_0000).to_le_bytes();
        let depth_24 = gpu.flat(DXGI_FORMAT_R32_UINT, [SIZE; 2], |_, _| raw).flat;
        let depths = [
            Source {
                depth: gpu.depth(1, 0.05).1,
                ..Default::default()
            },
            Source {
                depth_ms: gpu.depth(4, 0.05).1,
                ..Default::default()
            },
            Source {
                depth_24,
                ..Default::default()
            },
        ];
        for depth in depths {
            let with_depth = |color| Source {
                flat: gpu.solid(color).flat,
                ..depth.clone()
            };
            // The scene is red and 2 m away, the panel is green.
            let sources = [with_depth(RED), gpu.solid(GREEN)];
            let shown = |draws: [Draw; 2]| gpu.draw(&draws, &sources).at(CENTER);
            let (scene_2m, near, far) =
                (draw(0, scene()), draw(1, panel(1.0)), draw(1, panel(3.0)));
            assert_eq!(shown([scene_2m, near]), GREEN);
            assert_eq!(shown([scene_2m, far]), RED);
            assert_eq!(shown([near, scene_2m]), GREEN);
            assert_eq!(shown([far, scene_2m]), RED);

            // The world scale halves the distance of the scene, not the one of the panel.
            let mut half = scene();
            half.projection[3] = 0.5;
            let between = draw(1, panel(1.5));
            assert_eq!(shown([scene_2m, between]), GREEN);
            assert_eq!(shown([draw(0, half), between]), RED);

            let in_front = Constants {
                distance_from: DISTANCE_NEAREST,
                ..panel(3.0)
            };
            assert_eq!(shown([scene_2m, draw(1, in_front)]), GREEN);
            let untested = Draw {
                depth: false,
                ..draw(0, eye_layer())
            };
            assert_eq!(shown([near, untested]), RED);

            // Pixels with little alpha hide nothing.
            let sources = [with_depth([100, 0, 0, 100]), gpu.solid(GREEN)];
            assert_eq!(gpu.draw(&[scene_2m, far], &sources).at(CENTER), GREEN);
        }
    }

    #[test]
    fn depth_with_samples_is_read_from_the_middle_one() {
        let gpu = Gpu::new();
        for sample in 0..4 {
            // Every sample means 0.1 m, except this one, which means 2 m.
            let (target, depth_ms) = gpu.depth(4, 1.0);
            let viewport = D3D11_VIEWPORT {
                Width: SIZE as f32,
                Height: SIZE as f32,
                MinDepth: 0.05,
                MaxDepth: 0.05,
                ..Default::default()
            };
            unsafe {
                let context = &gpu.context;
                context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                context.VSSetShader(&gpu.compositor.vertex, None);
                context.RSSetState(&gpu.compositor.rasterizer);
                context.RSSetViewports(Some(&[viewport]));
                context.OMSetRenderTargets(None, &target);
                context.OMSetBlendState(None, None, 1 << sample);
                context.Draw(3, 0);
                context.ClearState();
            }
            let sources = [
                Source {
                    depth_ms,
                    ..gpu.solid(RED)
                },
                gpu.solid(GREEN),
            ];
            let color = gpu
                .draw(&[draw(0, scene()), draw(1, panel(1.0))], &sources)
                .at(CENTER);
            // The panel is 1 m away.
            let expected = if sample == 2 { GREEN } else { RED };
            assert_eq!(color, expected, "sample {sample}");
        }
    }

    /// `draws` never gives such numbers for a quad, so these are written by hand.
    #[test]
    fn nan_in_the_shader() {
        let gpu = Gpu::new();
        for (w, h) in [(f32::NAN, 8.0), (8.0, f32::NAN)] {
            let picture = gpu.draw(&[draw(0, quad(2.0, w, h))], &[gpu.solid(RED)]);
            assert!(picture.pixels.iter().all(|&pixel| pixel == BLACK));
        }

        // 0 / 0 is far away, not in front of everything.
        let (_, depth) = gpu.depth(1, 0.05);
        let red = Source {
            depth,
            ..gpu.solid(RED)
        };
        let sources = [red, gpu.solid(GREEN)];
        let empty = draw(
            0,
            Constants {
                projection: [0.0, 0.0, 0.0, 1.0],
                ..scene()
            },
        );
        let panel = draw(1, panel(2.0));
        assert_eq!(gpu.draw(&[empty, panel], &sources).at(CENTER), GREEN);
        assert_eq!(gpu.draw(&[panel, empty], &sources).at(CENTER), GREEN);
    }

    #[test]
    fn colour_values() {
        let gpu = Gpu::new();
        // One texel for each pixel. The edges fade, so all 256 values are in the middle.
        let size = [512, 8];
        let level = |x: u32| x.saturating_sub(128).min(255) as u8;
        let srgb = DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;
        let gray = gpu.flat(srgb, size, |x, _| [level(x), level(x), level(x), 255]);
        let picture = gpu.draw_on(srgb, size, &[draw(0, eye_layer())], &[gray]);
        for x in 128..384 {
            let v = level(x);
            assert_eq!(picture.at([x, 4]), [v, v, v, 255]);
        }

        // UNORM values count as linear light.
        let half = gpu.solid([128, 128, 128, 255]);
        let picture = gpu.draw_on(srgb, [SIZE; 2], &[draw(0, eye_layer())], &[half]);
        assert!(picture.at(CENTER)[0].abs_diff(188) <= 1);
    }

    #[test]
    fn high_quality_is_sharper_at_a_steep_angle() {
        let gpu = Gpu::new();
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let texture = gpu.texture(&D3D11_TEXTURE2D_DESC {
            MipLevels: 9,
            ..color_desc(format, [256, 256])
        });
        for mip in 0..9 {
            gpu.upload(&texture, mip, [256 >> mip; 2], |_, _| {
                [28 * mip as u8, 0, 0, 255]
            });
        }
        let sources = [Source {
            flat: gpu.view(&texture, format, D3D_SRV_DIMENSION_TEXTURE2DARRAY),
            ..Default::default()
        }];
        // A floor of 4 x 4 m, 0.3 m below the eye, with its centre 2 m ahead.
        let floor = Constants {
            ray: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, -1.0, -2.0],
                [0.0, 1.0, 0.0, 0.3],
            ],
            ..quad(0.0, 4.0, 4.0)
        };
        let mip = |high_quality| {
            let draw = Draw {
                high_quality,
                ..draw(0, floor)
            };
            gpu.draw(&[draw], &sources).at([32, 36])[0]
        };
        let (trilinear, anisotropic) = (mip(false), mip(true));
        assert!(anisotropic > 0, "nothing was drawn");
        assert!(
            trilinear > anisotropic + 14,
            "{trilinear} {anisotropic}: less than half a mip level apart"
        );
    }

    #[test]
    fn private_copies() {
        let gpu = Gpu::new();
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let desc = TextureSwapChainDesc {
            texture_type: TEXTURE_2D,
            format: FORMAT_R8G8B8A8_UNORM,
            array_size: 1,
            width: 16,
            height: 16,
            mips: 1,
            samples: 4,
            misc_flags: TEXTURE_MISC_AUTO_GENERATE_MIPS,
            bind_flags: TEXTURE_BIND_RENDER_TARGET,
            ..Default::default()
        };
        let copied = |from: &[ID3D11Texture2D], desc: &TextureSwapChainDesc, dimension| {
            let plan = plan(Some(desc)).unwrap();
            let to = gpu.texture(&D3D11_TEXTURE2D_DESC {
                MipLevels: if plan.auto_mips { 0 } else { plan.mips },
                ArraySize: plan.array_size,
                MiscFlags: plan.misc_flags | textures::D3D11_RESOURCE_MISC_GENERATE_MIPS,
                ..color_desc(format, [16, 16])
            });
            let copy = Copy {
                from: from.to_vec(),
                view: gpu.view(&to, format, dimension).unwrap(),
                to,
                plan,
            };
            gpu.compositor.with_state(|painter| painter.copy(&copy));
            copy.to
        };

        let from = gpu.texture(&D3D11_TEXTURE2D_DESC {
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 4,
                Quality: 0,
            },
            ..color_desc(format, [16, 16])
        });
        let green = [0.0, 1.0, 0.0, 1.0];
        unsafe {
            gpu.context
                .ClearRenderTargetView(&gpu.target(&from), &green)
        };
        let to = copied(&[from], &desc, D3D_SRV_DIMENSION_TEXTURE2DARRAY);
        for mip in [0, 2] {
            assert_eq!(gpu.read(&to, mip, [16 >> mip; 2]).at([1, 1]), GREEN);
        }

        // The game's cube has two mips and the copy has five, so their faces are numbered
        // differently.
        let desc = TextureSwapChainDesc {
            texture_type: TEXTURE_CUBE,
            array_size: 6,
            mips: 2,
            samples: 1,
            ..desc
        };
        let from = gpu.texture(&D3D11_TEXTURE2D_DESC {
            MipLevels: 2,
            ArraySize: 6,
            MiscFlags: textures::D3D11_RESOURCE_MISC_TEXTURECUBE,
            ..color_desc(format, [16, 16])
        });
        let color = |face: u32| [40 * face as u8, 0, 255, 255];
        for face in 0..6 {
            gpu.upload(&from, face * 2, [16, 16], |_, _| color(face));
        }
        let to = copied(&[from], &desc, D3D_SRV_DIMENSION_TEXTURECUBEARRAY);
        for face in 0..6 {
            for mip in [0, 2] {
                let picture = gpu.read(&to, face * 5 + mip, [16 >> mip; 2]);
                assert_eq!(picture.at([1, 1]), color(face), "face {face} mip {mip}");
            }
        }

        // The faces of a game in another graphics API come as one texture each, with its own mips.
        let desc = TextureSwapChainDesc {
            misc_flags: 0,
            ..desc
        };
        let color = |face: u32, mip: u32| [40 * face as u8, 100 * mip as u8, 255, 255];
        let faces: Vec<_> = (0..6)
            .map(|face| {
                let texture = gpu.texture(&D3D11_TEXTURE2D_DESC {
                    MipLevels: 2,
                    ..color_desc(format, [16, 16])
                });
                for mip in 0..2 {
                    gpu.upload(&texture, mip, [16 >> mip; 2], |_, _| color(face, mip));
                }
                texture
            })
            .collect();
        let to = copied(&faces, &desc, D3D_SRV_DIMENSION_TEXTURECUBEARRAY);
        for face in 0..6 {
            for mip in 0..2 {
                let picture = gpu.read(&to, face * 2 + mip, [16 >> mip; 2]);
                assert_eq!(
                    picture.at([1, 1]),
                    color(face, mip),
                    "face {face} mip {mip}"
                );
            }
        }
    }

    /// Many games keep the textures of the frame bound while they call `EndFrame`.
    #[test]
    fn state_of_the_game() {
        let gpu = Gpu::new();
        let context = &gpu.context;
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let texture = gpu.texture(&color_desc(format, [SIZE; 2]));
        let color = Some(gpu.target(&texture));
        let (depth, depth_source) = gpu.depth(1, 0.05);
        let depth = Some(depth);
        let bound = [gpu.solid(GREEN).flat];
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 3.0,
            TopLeftY: 4.0,
            Width: 20.0,
            Height: 10.0,
            MinDepth: 0.25,
            MaxDepth: 0.75,
        };
        let factor = [0.1, 0.2, 0.3, 0.4];
        unsafe {
            context.ClearRenderTargetView(color.as_ref(), &[1.0, 0.0, 0.0, 1.0]);
            context.OMSetRenderTargets(Some(std::slice::from_ref(&color)), depth.as_ref());
            context.RSSetViewports(Some(&[viewport]));
            context.OMSetBlendState(None, Some(&factor), 0xff);
            context.PSSetShaderResources(0, Some(&bound));
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_LINELIST);
        }

        // Red shows only when the colour and the depth of the bound textures can be read.
        let scene_source = Source {
            flat: gpu.view(&texture, format, D3D_SRV_DIMENSION_TEXTURE2DARRAY),
            depth: depth_source,
            ..Default::default()
        };
        let draws = [draw(0, scene()), draw(1, panel(3.0))];
        let picture = gpu.draw(&draws, &[scene_source, gpu.solid(GREEN)]);
        assert_eq!(picture.at(CENTER), RED);

        let (mut colors, mut depth_after, mut views) = ([None], None, [None]);
        let (mut factor_after, mut mask) = ([0.0; 4], 0);
        let (mut count, mut viewport_after) = (1, D3D11_VIEWPORT::default());
        let topology = unsafe {
            context.OMGetRenderTargets(Some(&mut colors), Some(&mut depth_after));
            context.RSGetViewports(&mut count, Some(&mut viewport_after));
            context.OMGetBlendState(None, Some(&mut factor_after), Some(&mut mask));
            context.PSGetShaderResources(0, Some(&mut views));
            context.IAGetPrimitiveTopology()
        };
        assert_eq!(colors, [color]);
        assert_eq!(depth_after, depth);
        assert_eq!(views, bound);
        assert_eq!((count, viewport_after), (1, viewport));
        assert_eq!((factor_after, mask), (factor, 0xff));
        assert_eq!(topology, D3D_PRIMITIVE_TOPOLOGY_LINELIST);
    }
}
