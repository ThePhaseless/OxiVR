//! The game's textures and the views in which the compositor reads them.
#![cfg(windows)]

use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use oxivr_core::abi::{self, *};
use oxivr_core::textures::{Ring, TexturePlan, mirror_plan, plan};
use windows::Win32::Graphics::Direct3D::{
    D3D_SRV_DIMENSION_TEXTURE2DARRAY, D3D_SRV_DIMENSION_TEXTURE2DMSARRAY,
    D3D_SRV_DIMENSION_TEXTURECUBEARRAY,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_SINGLETHREADED,
    D3D11_RENDER_TARGET_VIEW_DESC, D3D11_RESOURCE_MISC_GENERATE_MIPS,
    D3D11_RESOURCE_MISC_TEXTURECUBE, D3D11_RTV_DIMENSION_TEXTURE2D,
    D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_TEX2D_ARRAY_SRV, D3D11_TEX2DMS_ARRAY_SRV,
    D3D11_TEXCUBE_ARRAY_SRV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11DepthStencilView,
    ID3D11Device, ID3D11Multithread, ID3D11RenderTargetView, ID3D11ShaderResourceView,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::core::{IUnknown, Interface};

use crate::compose::{Copy, Target, depth_view};
use crate::guard::{OvrError, Result};
use crate::session::{Session, display_lost};

/// One `ovrTextureSwapChain`. The game's handle is its key in `Session::chains`.
pub struct Chain {
    /// As the game gave it.
    pub desc: TextureSwapChainDesc,
    plan: TexturePlan,
    /// What the game draws into, one per place in the ring.
    pub buffers: Vec<ID3D11Texture2D>,
    pub ring: Ring,
    /// One per buffer; empty when the compositor reads the copy.
    views: Vec<ID3D11ShaderResourceView>,
    /// See `TexturePlan::copy`.
    copy: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
}

/// The last committed picture of a chain. The references keep it alive when the game destroys the
/// chain during a frame.
pub struct Picture {
    pub size: Sizei,
    /// `Ring::commits` at this picture.
    pub commits: u64,
    // The view is in the field of its kind, and the other two are `None`.
    pub flat: Option<ID3D11ShaderResourceView>,
    pub cube: Option<ID3D11ShaderResourceView>,
    pub multisampled: Option<ID3D11ShaderResourceView>,
    /// What must be copied before the view shows this picture.
    pub copy: Option<Copy>,
}

impl Chain {
    /// `None` before the first commit.
    pub fn picture(&self) -> Option<Picture> {
        let index = self.ring.committed?;
        let mut picture = Picture {
            size: Sizei {
                w: self.desc.width,
                h: self.desc.height,
            },
            commits: self.ring.commits,
            flat: None,
            cube: None,
            multisampled: None,
            copy: None,
        };
        let view = match &self.copy {
            Some((to, view)) => {
                picture.copy = self.ring.pending.then(|| Copy {
                    from: self.buffers[index].clone(),
                    to: to.clone(),
                    view: view.clone(),
                    plan: self.plan,
                });
                view
            }
            None => &self.views[index],
        };
        let field = if self.plan.cube {
            &mut picture.cube
        } else if self.copy.is_none() && self.desc.samples > 1 {
            &mut picture.multisampled
        } else {
            &mut picture.flat
        };
        *field = Some(view.clone());
        Some(picture)
    }
}

/// `EndFrame` may use the device's context while another thread of the game draws.
pub fn protect(device: &ID3D11Device) {
    if unsafe { device.GetCreationFlags() } & D3D11_CREATE_DEVICE_SINGLETHREADED.0 != 0 {
        crate::once!(
            LOG_INFO,
            "the game's Direct3D device is made for one thread only"
        );
    }
    let context = unsafe { device.GetImmediateContext() };
    match context.and_then(|context| context.cast::<ID3D11Multithread>()) {
        // The result is the old setting.
        Ok(context) => _ = unsafe { context.SetMultithreadProtected(true) },
        Err(error) => crate::once!(
            LOG_ERROR,
            "cannot protect the game's Direct3D device against use by several threads: {error}"
        ),
    }
}

/// COM promises equal pointers only for `IUnknown`.
pub fn same_device(a: &ID3D11Device, b: &ID3D11Device) -> bool {
    a.cast::<IUnknown>().ok() == b.cast::<IUnknown>().ok()
}

pub fn other_device() -> OvrError {
    OvrError::new(
        ERROR_INVALID_PARAMETER,
        "the textures of a session must all be on one Direct3D device",
    )
}

fn d3d11_device(device: &IUnknown) -> Result<ID3D11Device> {
    device.cast().map_err(|_| {
        OvrError::new(
            ERROR_UNSUPPORTED,
            "only textures on Direct3D 11 devices are supported yet",
        )
    })
}

/// Never gives a number twice, so the handle of a destroyed object stays unknown.
fn new_handle() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// `ovr_CreateTextureSwapChainDX`
pub fn create_chain(
    session: &Session,
    device: &IUnknown,
    desc: &TextureSwapChainDesc,
) -> Result<SwapChain> {
    let device = d3d11_device(device)?;
    // Before the session changes, so a bad description leaves everything as it is.
    let plan = plan(Some(desc)).map_err(|code| {
        OvrError::new(
            code,
            format!("ovr_CreateTextureSwapChainDX: cannot use {desc:?}"),
        )
    })?;
    session.use_game_device(&device)?;
    session
        .with_link(|link| {
            // Another thread may have brought another device meanwhile.
            if !same_device(&device, &link.device) {
                return Err(other_device());
            }
            let buffers = (0..plan.length)
                .map(|_| create_texture(&device, desc, &plan))
                .collect::<Result<Vec<_>>>()?;
            // Everything is made here, so nothing of it can fail in the middle of a frame.
            let (views, copy) = if plan.copy {
                (Vec::new(), Some(create_copy(&device, desc, &plan)?))
            } else {
                let views = buffers
                    .iter()
                    .map(|buffer| create_view(&device, buffer, &plan, desc.samples > 1))
                    .collect::<Result<_>>()?;
                (views, None)
            };
            // `ovr_Destroy` waits for the link, so it finds every chain that gets past this.
            if session.is_closing() {
                return Err(display_lost());
            }
            let handle = new_handle();
            let chain = Chain {
                desc: *desc,
                plan,
                buffers,
                ring: Ring::new(plan.length),
                views,
                copy,
            };
            session.chains.lock().unwrap().insert(handle, chain);
            Ok(ptr::without_provenance_mut(handle))
        })
        .flatten()
}

/// Runs a `Create*` call of Direct3D and gives its object.
pub fn create<T>(
    step: &str,
    call: impl FnOnce(Option<*mut Option<T>>) -> windows::core::Result<()>,
) -> Result<T> {
    let mut object = None;
    call(Some(&mut object))
        .map_err(|error| OvrError::new(ERROR_INITIALIZE, format!("{step}: {error}")))?;
    object.ok_or_else(|| OvrError::new(ERROR_INITIALIZE, format!("{step} gave no object")))
}

fn create_texture(
    device: &ID3D11Device,
    desc: &TextureSwapChainDesc,
    plan: &TexturePlan,
) -> Result<ID3D11Texture2D> {
    let texture = D3D11_TEXTURE2D_DESC {
        Width: desc.width as u32,
        Height: desc.height as u32,
        MipLevels: plan.mips,
        ArraySize: plan.array_size,
        Format: DXGI_FORMAT(plan.texture_format as i32),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: desc.samples as u32,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: plan.bind_flags,
        CPUAccessFlags: 0,
        MiscFlags: plan.misc_flags,
    };
    create(&format!("CreateTexture2D for {desc:?}"), |out| unsafe {
        device.CreateTexture2D(&texture, None, out)
    })
}

/// The private texture of a chain, see `TexturePlan::copy`.
fn create_copy(
    device: &ID3D11Device,
    desc: &TextureSwapChainDesc,
    plan: &TexturePlan,
) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    let (mut bind_flags, mut misc_flags) = (D3D11_BIND_SHADER_RESOURCE.0, 0);
    if plan.auto_mips {
        // `GenerateMips` needs both.
        bind_flags |= D3D11_BIND_RENDER_TARGET.0;
        misc_flags |= D3D11_RESOURCE_MISC_GENERATE_MIPS.0;
    }
    if plan.cube {
        misc_flags |= D3D11_RESOURCE_MISC_TEXTURECUBE.0;
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: desc.width as u32,
        Height: desc.height as u32,
        // 0 is a full chain.
        MipLevels: if plan.auto_mips { 0 } else { 1 },
        ArraySize: if plan.cube { 6 } else { 1 },
        Format: DXGI_FORMAT(plan.view_format as i32),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind_flags as u32,
        CPUAccessFlags: 0,
        MiscFlags: misc_flags as u32,
    };
    let texture = create("CreateTexture2D for a copy", |out| unsafe {
        device.CreateTexture2D(&desc, None, out)
    })?;
    let view = create_view(device, &texture, plan, false)?;
    Ok((texture, view))
}

/// A LibOVR layer cannot name a slice, so the view has only slice 0, or the first cube.
fn create_view(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
    plan: &TexturePlan,
    multisampled: bool,
) -> Result<ID3D11ShaderResourceView> {
    const ALL_MIPS: u32 = u32::MAX;
    let mut desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT(plan.view_format as i32),
        ..Default::default()
    };
    if plan.cube {
        desc.ViewDimension = D3D_SRV_DIMENSION_TEXTURECUBEARRAY;
        desc.Anonymous.TextureCubeArray = D3D11_TEXCUBE_ARRAY_SRV {
            MipLevels: ALL_MIPS,
            NumCubes: 1,
            ..Default::default()
        };
    } else if multisampled {
        desc.ViewDimension = D3D_SRV_DIMENSION_TEXTURE2DMSARRAY;
        desc.Anonymous.Texture2DMSArray = D3D11_TEX2DMS_ARRAY_SRV {
            FirstArraySlice: 0,
            ArraySize: 1,
        };
    } else {
        desc.ViewDimension = D3D_SRV_DIMENSION_TEXTURE2DARRAY;
        desc.Anonymous.Texture2DArray = D3D11_TEX2D_ARRAY_SRV {
            MipLevels: ALL_MIPS,
            ArraySize: 1,
            ..Default::default()
        };
    }
    create("CreateShaderResourceView", |out| unsafe {
        device.CreateShaderResourceView(texture, Some(&desc), out)
    })
}

/// `ovr_DestroyTextureSwapChain`. An unknown handle is ignored. A running frame has references of
/// its own, so this does not wait for it.
pub fn destroy_chain(session: &Session, handle: SwapChain) {
    let chain = session.chains.lock().unwrap().remove(&handle.addr());
    // Its textures end here, without the lock.
    drop(chain);
}

/// The `ovrMirrorTexture`: the picture of the headset, flat, for the game's window.
#[derive(Clone)]
pub struct Mirror {
    pub texture: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
    depth: ID3D11DepthStencilView,
    pub size: Sizei,
    /// `MIRROR_` flags
    pub options: u32,
    /// The game got this number as a pointer.
    pub handle: usize,
}

impl Mirror {
    fn new(device: &ID3D11Device, desc: &MirrorTextureDesc) -> Result<Self> {
        let (view_format, texture_format) = mirror_plan(desc).map_err(|code| {
            OvrError::new(code, format!("cannot make a mirror texture from {desc:?}"))
        })?;
        let texture = D3D11_TEXTURE2D_DESC {
            Width: desc.width as u32,
            Height: desc.height as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT(texture_format as i32),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            ..Default::default()
        };
        let texture = create(&format!("CreateTexture2D for {desc:?}"), |out| unsafe {
            device.CreateTexture2D(&texture, None, out)
        })?;
        let view = D3D11_RENDER_TARGET_VIEW_DESC {
            Format: DXGI_FORMAT(view_format as i32),
            ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        let view = create("CreateRenderTargetView for a mirror", |out| unsafe {
            device.CreateRenderTargetView(&texture, Some(&view), out)
        })?;
        let size = Sizei {
            w: desc.width,
            h: desc.height,
        };
        Ok(Self {
            texture,
            view,
            depth: depth_view(device, size)?,
            size,
            options: desc.options,
            handle: new_handle(),
        })
    }

    /// Clearing ignores `part` and takes the whole texture.
    pub fn target(&self, part: Recti) -> Target<'_> {
        Target {
            color: &self.view,
            depth: Some(&self.depth),
            part,
        }
    }
}

/// `ovr_CreateMirrorTextureWithOptionsDX`. Like in the original, the device is checked first,
/// then for a second mirror, then the description.
pub fn create_mirror(
    session: &Session,
    device: &IUnknown,
    desc: &MirrorTextureDesc,
) -> Result<abi::Mirror> {
    let second = || {
        OvrError::new(
            ERROR_REINITIALIZATION,
            "the session has a mirror texture already",
        )
    };
    let device = d3d11_device(device)?;
    session.use_game_device(&device)?;
    session
        .with_link(|link| {
            // Another thread may have brought another device meanwhile.
            if !same_device(&device, &link.device) {
                return Err(other_device());
            }
            if session.mirror.lock().unwrap().is_some() {
                return Err(second());
            }
            // Without the lock, because Direct3D may wait for another thread of the game.
            let mirror = Mirror::new(&device, desc)?;
            // `ovr_Destroy` waits for the link, so it finds every mirror that gets past this.
            if session.is_closing() {
                return Err(display_lost());
            }
            let mut slot = session.mirror.lock().unwrap();
            if slot.is_some() {
                return Err(second());
            }
            Ok(ptr::without_provenance_mut(slot.insert(mirror).handle))
        })
        .flatten()
}

/// `ovr_DestroyMirrorTexture`. An unknown handle is ignored.
pub fn destroy_mirror(session: &Session, handle: abi::Mirror) {
    let mut slot = session.mirror.lock().unwrap();
    let mirror = slot.take_if(|mirror| mirror.handle == handle.addr());
    drop(slot);
    // Its textures end here, without the lock.
    drop(mirror);
}
