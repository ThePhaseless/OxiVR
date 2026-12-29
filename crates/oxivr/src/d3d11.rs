//! The game's textures and the views in which the compositor reads them.
#![cfg(windows)]

use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use oxivr_core::abi::{self, *};
use oxivr_core::graphics::{Content, DXGI_FORMAT_R32_UINT, GameApi, share_plan};
use oxivr_core::textures::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_B8G8R8X8_UNORM,
    DXGI_FORMAT_B8G8R8X8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    Ring, TexturePlan, mirror_plan, plan,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_SRV_DIMENSION_TEXTURE2DARRAY, D3D_SRV_DIMENSION_TEXTURE2DMSARRAY,
    D3D_SRV_DIMENSION_TEXTURECUBEARRAY,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_SINGLETHREADED, D3D11_RENDER_TARGET_VIEW_DESC,
    D3D11_RESOURCE_MISC_GENERATE_MIPS, D3D11_RESOURCE_MISC_TEXTURECUBE,
    D3D11_RTV_DIMENSION_TEXTURE2D, D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_TEX2D_ARRAY_SRV,
    D3D11_TEX2DMS_ARRAY_SRV, D3D11_TEXCUBE_ARRAY_SRV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, ID3D11DepthStencilView, ID3D11Device, ID3D11Multithread,
    ID3D11RenderTargetView, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::core::{IUnknown, Interface};

use crate::compose::{Copy, Target, depth_view};
use crate::guard::{OvrError, Result};
use crate::session::{Session, display_lost};
use crate::shared::{Bring, GameDevice, Share, shared_textures};

/// The textures that the game gets, in its own graphics API: one per place in the ring of a chain,
/// or the one of a mirror.
#[derive(Clone)]
pub enum Buffers {
    D3D11(Vec<ID3D11Texture2D>),
    D3D12(Vec<ID3D12Resource>),
    /// Names
    OpenGl(Vec<u32>),
    /// `VkImage`
    Vulkan(Vec<u64>),
}

impl Buffers {
    /// `None` when the texture is no COM object.
    pub fn com(&self, index: usize) -> Option<IUnknown> {
        match self {
            Self::D3D11(textures) => textures[index].cast().ok(),
            Self::D3D12(resources) => resources[index].cast().ok(),
            Self::OpenGl(_) | Self::Vulkan(_) => None,
        }
    }

    /// The pictures must come over from another graphics API.
    fn are_foreign(&self) -> bool {
        !matches!(self, Self::D3D11(_))
    }
}

/// One `ovrTextureSwapChain`. The game's handle is its key in `Session::chains`.
pub struct Chain {
    /// As the game gave it.
    pub desc: TextureSwapChainDesc,
    plan: TexturePlan,
    /// What the game draws into.
    pub buffers: Buffers,
    pub ring: Ring,
    /// What the compositor reads or copies: the buffers themselves, or for another graphics API
    /// our textures with the last picture, one per face. Empty when no layer can show the chain.
    sources: Vec<ID3D11Texture2D>,
    /// One per source; empty when the compositor reads the copy.
    views: Vec<ID3D11ShaderResourceView>,
    /// The view has the 24 raw bits of a depth texture.
    depth_24: bool,
    /// See `TexturePlan::copy`. Also a cube that comes over as six textures.
    copy: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
}

/// The last committed picture of a chain. The references keep it alive when the game destroys the
/// chain during a frame.
pub struct Picture {
    pub size: Sizei,
    /// `Ring::commits` at this picture.
    pub commits: u64,
    // The view is in the field of its kind, and the others are `None`.
    pub flat: Option<ID3D11ShaderResourceView>,
    pub cube: Option<ID3D11ShaderResourceView>,
    pub multisampled: Option<ID3D11ShaderResourceView>,
    pub depth_24: Option<ID3D11ShaderResourceView>,
    /// What must come over from the game first.
    pub bring: Option<Bring>,
    /// What must be copied before the view shows this picture.
    pub copy: Option<Copy>,
}

impl Chain {
    /// `handle` is the one of this chain. `None` before the first commit.
    pub fn picture(&self, handle: usize) -> Option<Picture> {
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
            depth_24: None,
            bring: None,
            copy: None,
        };
        let foreign = self.buffers.are_foreign();
        if foreign && self.ring.pending && !self.sources.is_empty() {
            picture.bring = Some(Bring {
                chain: handle,
                index,
                targets: self.sources.clone(),
            });
        }
        let view = match &self.copy {
            Some((to, view)) => {
                picture.copy = self.ring.pending.then(|| Copy {
                    from: if foreign {
                        self.sources.clone()
                    } else {
                        vec![self.sources[index].clone()]
                    },
                    to: to.clone(),
                    view: view.clone(),
                    plan: self.plan,
                });
                Some(view)
            }
            None => self.views.get(if foreign { 0 } else { index }),
        };
        let field = if self.plan.cube {
            &mut picture.cube
        } else if self.depth_24 {
            &mut picture.depth_24
        } else if !foreign && self.copy.is_none() && self.desc.samples > 1 {
            &mut picture.multisampled
        } else {
            &mut picture.flat
        };
        *field = view.cloned();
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

pub fn other_device() -> OvrError {
    OvrError::new(
        ERROR_INVALID_PARAMETER,
        "the textures of a session must all be on one graphics device",
    )
}

/// Never gives a number twice, so the handle of a destroyed object stays unknown.
fn new_handle() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// `ovr_CreateTextureSwapChainDX`, `GL` and `Vk`
pub fn create_chain(
    session: &Session,
    device: &GameDevice,
    desc: &TextureSwapChainDesc,
) -> Result<SwapChain> {
    // Before the session changes, so a bad description leaves everything as it is.
    let plan = plan(Some(desc)).map_err(|code| {
        OvrError::new(code, format!("cannot make a texture chain from {desc:?}"))
    })?;
    let handle = new_handle();
    create_on(session, device, |device, share| {
        let chain = match share {
            None => Chain::new(device, desc, plan)?,
            Some((api, share)) => Chain::foreign(device, api, share, handle, desc, plan)?,
        };
        // `ovr_Destroy` waits for the link, so it finds every chain that gets past this.
        if session.is_closing() {
            return Err(display_lost());
        }
        crate::changed!(
            "texture chain",
            "{handle:#x} is {desc:?}, {} textures",
            chain.ring.len
        );
        session.chains.lock().unwrap().insert(handle, chain);
        Ok(ptr::without_provenance_mut(handle))
    })
}

/// Prepares the session for `device` and runs `make` with the device of the session. A game that
/// does not use Direct3D 11 also gets its `Share`, and when `make` fails, its device is free again
/// unless it has another texture.
fn create_on<T>(
    session: &Session,
    device: &GameDevice,
    make: impl FnOnce(&ID3D11Device, Option<(GameApi, &mut Share)>) -> Result<T>,
) -> Result<T> {
    let wanted = Some(device.identity());
    let Some(api) = device.api() else {
        session.use_device(device)?;
        return session
            .with_link(|link| {
                // Another thread may have brought another device meanwhile.
                if link.game != wanted {
                    return Err(other_device());
                }
                make(&link.device, None)
            })
            .flatten();
    };
    let _submit = loop {
        session.use_device(device)?;
        let submit = session.submit_lock.lock().unwrap();
        // Another thread may have destroyed the last texture meanwhile, and `release_unused` has
        // let go of the device. Then it must come back.
        if session.with_link(|link| link.game.is_some())? {
            break submit;
        }
    };
    let made = session
        .with_link(|link| {
            let mut outputs = session.outputs.lock().unwrap();
            let share = outputs
                .as_mut()
                .and_then(|outputs| outputs.share.as_mut())
                .filter(|_| link.game == wanted)
                .ok_or_else(other_device)?;
            make(&link.device, Some((api, share)))
        })
        .flatten();
    // Only here, because the locks of the closure would block it.
    if made.is_err() {
        session.release_unused();
    }
    made
}

impl Chain {
    /// The game draws into textures on `device`, and the compositor reads them there.
    fn new(device: &ID3D11Device, desc: &TextureSwapChainDesc, plan: TexturePlan) -> Result<Self> {
        let texture = texture_desc(desc, &plan);
        let buffers = (0..plan.length)
            .map(|_| {
                create(&format!("CreateTexture2D for {desc:?}"), |out| unsafe {
                    device.CreateTexture2D(&texture, None, out)
                })
            })
            .collect::<Result<Vec<_>>>()?;
        // Everything is made here, so nothing of it can fail in the middle of a frame.
        let format = plan.view_format;
        let (views, copy) = if plan.copy {
            (
                Vec::new(),
                Some(create_copy(device, desc, &plan, format, 1)?),
            )
        } else {
            let views = buffers
                .iter()
                .map(|buffer| create_view(device, buffer, format, plan.cube, desc.samples > 1))
                .collect::<Result<_>>()?;
            (views, None)
        };
        Ok(Self {
            desc: *desc,
            plan,
            buffers: Buffers::D3D11(buffers.clone()),
            ring: Ring::new(plan.length),
            sources: buffers,
            views,
            depth_24: false,
            copy,
        })
    }

    /// The game draws in another graphics API, and its pictures come over to `device`.
    fn foreign(
        device: &ID3D11Device,
        api: GameApi,
        share: &mut Share,
        handle: usize,
        desc: &TextureSwapChainDesc,
        plan: TexturePlan,
    ) -> Result<Self> {
        // It makes no texture. Direct3D 11 judges every size and count, so a bad one gives the
        // same error in each graphics API.
        unsafe { device.CreateTexture2D(&texture_desc(desc, &plan), None, None) }.map_err(
            |error| {
                OvrError::new(
                    ERROR_INITIALIZE,
                    format!("CreateTexture2D for {desc:?}: {error}"),
                )
            },
        )?;
        let shared = share_plan(desc, &plan, api);
        let size = Sizei {
            w: desc.width,
            h: desc.height,
        };
        let (sources, handles) = shared_textures(
            device,
            api,
            shared.faces,
            size,
            shared.mips,
            shared.texture_format,
            shared.content,
        )?;
        // Everything of ours is made here, so nothing of it can fail in the middle of a frame.
        let format = shared.view_format;
        let has_copy = !sources.is_empty() && (plan.cube || plan.auto_mips);
        let (views, copy) = if has_copy {
            let copy = create_copy(device, desc, &plan, format, shared.mips)?;
            (Vec::new(), Some(copy))
        } else {
            let views = sources
                .iter()
                .map(|source| create_view(device, source, format, false, false))
                .collect::<Result<_>>()?;
            (views, None)
        };
        let buffers = share
            .api
            .create_chain(handle, desc, &plan, &shared, handles)?;
        share.prepare().inspect_err(|_| share.api.destroy(handle))?;
        Ok(Self {
            desc: *desc,
            plan,
            buffers,
            ring: Ring::new(plan.length),
            sources,
            views,
            depth_24: format == DXGI_FORMAT_R32_UINT,
            copy,
        })
    }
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

fn texture_desc(desc: &TextureSwapChainDesc, plan: &TexturePlan) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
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
    }
}

/// The private texture of a chain, see `Chain::copy`. With AutoGenerateMips it has all mips.
fn create_copy(
    device: &ID3D11Device,
    desc: &TextureSwapChainDesc,
    plan: &TexturePlan,
    format: u32,
    mips: u32,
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
        MipLevels: if plan.auto_mips { 0 } else { mips },
        ArraySize: if plan.cube { 6 } else { 1 },
        Format: DXGI_FORMAT(format as i32),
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
    let view = create_view(device, &texture, format, plan.cube, false)?;
    Ok((texture, view))
}

/// A LibOVR layer cannot name a slice, so the view has only slice 0, or the first cube.
fn create_view(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
    format: u32,
    cube: bool,
    multisampled: bool,
) -> Result<ID3D11ShaderResourceView> {
    const ALL_MIPS: u32 = u32::MAX;
    let mut desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT(format as i32),
        ..Default::default()
    };
    if cube {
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

/// Ends the part of a chain or mirror that is in the graphics API of the game. The caller holds
/// `submit_lock` and has taken it out of the session.
fn destroy_foreign(session: &Session, handle: usize) {
    if let Some(outputs) = &mut *session.outputs.lock().unwrap()
        && let Some(share) = &mut outputs.share
    {
        share.api.destroy(handle);
    }
    session.release_unused();
}

/// `ovr_DestroyTextureSwapChain`. An unknown handle is ignored. With Direct3D 11 a running frame
/// has references of its own, so this does not wait for it.
pub fn destroy_chain(session: &Session, handle: SwapChain) {
    let handle = handle.addr();
    let take = || {
        let chain = session.chains.lock().unwrap().remove(&handle);
        if chain.is_some() {
            crate::changed!("texture chain", "{handle:#x} destroyed");
        }
        chain
    };
    let is_foreign = |chain: &Chain| chain.buffers.are_foreign();
    // A statement of its own, so its lock ends before the next one.
    let foreign = session
        .chains
        .lock()
        .unwrap()
        .get(&handle)
        .is_some_and(is_foreign);
    if !foreign {
        // Its textures end here, without the lock.
        drop(take());
        return;
    }
    let _submit = session.submit_lock.lock().unwrap();
    // `None`: another thread was faster.
    if take().is_some() {
        destroy_foreign(session, handle);
    }
}

/// The `ovrMirrorTexture`: the picture of the headset, flat, for the game's window.
#[derive(Clone)]
pub struct Mirror {
    /// What we draw into: the texture of the game, or one of ours for another graphics API.
    pub texture: ID3D11Texture2D,
    /// What the game gets.
    pub buffer: Buffers,
    /// Takes the picture on its way through memory.
    pub download: Option<ID3D11Texture2D>,
    view: ID3D11RenderTargetView,
    depth: ID3D11DepthStencilView,
    pub size: Sizei,
    /// `MIRROR_` flags
    pub options: u32,
    /// The game got this number as a pointer.
    pub handle: usize,
}

impl Mirror {
    fn new(
        device: &ID3D11Device,
        share: Option<(GameApi, &mut Share)>,
        desc: &MirrorTextureDesc,
    ) -> Result<Self> {
        let (view_format, texture_format) = mirror_plan(desc).map_err(|code| {
            OvrError::new(code, format!("cannot make a mirror texture from {desc:?}"))
        })?;
        let size = Sizei {
            w: desc.width,
            h: desc.height,
        };
        let handle = new_handle();
        let Some((api, share)) = share else {
            let texture = create(&format!("CreateTexture2D for {desc:?}"), |out| unsafe {
                device.CreateTexture2D(&mirror_desc(size, texture_format), None, out)
            })?;
            return Ok(Self {
                view: target_view(device, &texture, view_format)?,
                depth: depth_view(device, size)?,
                buffer: Buffers::D3D11(vec![texture.clone()]),
                texture,
                download: None,
                size,
                options: desc.options,
                handle,
            });
        };

        let format = match view_format {
            // OpenGL has no internal format with the order BGR.
            DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8X8_UNORM if api == GameApi::OpenGl => {
                DXGI_FORMAT_R8G8B8A8_UNORM
            }
            DXGI_FORMAT_B8G8R8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8X8_UNORM_SRGB
                if api == GameApi::OpenGl =>
            {
                DXGI_FORMAT_R8G8B8A8_UNORM_SRGB
            }
            format => format,
        };
        let (mut textures, mut handles) =
            shared_textures(device, api, 1, size, 1, format, Content::Color)?;
        let texture = textures.remove(0);
        // Made now, because nothing may fail in the middle of a frame, and only a frame shows
        // whether it is needed. Direct3D 12 always shares.
        let download = if api == GameApi::D3D12 {
            None
        } else {
            let desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..mirror_desc(size, format)
            };
            Some(create(
                "CreateTexture2D for a mirror in memory",
                |out| unsafe { device.CreateTexture2D(&desc, None, out) },
            )?)
        };
        let view = target_view(device, &texture, format)?;
        let depth = depth_view(device, size)?;
        let buffer =
            share
                .api
                .create_mirror(handle, desc, texture_format, view_format, handles.pop())?;
        share.prepare().inspect_err(|_| share.api.destroy(handle))?;
        Ok(Self {
            texture,
            buffer,
            download,
            view,
            depth,
            size,
            options: desc.options,
            handle,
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

fn mirror_desc(size: Sizei, format: u32) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: size.w as u32,
        Height: size.h as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT(format as i32),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        ..Default::default()
    }
}

fn target_view(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
    format: u32,
) -> Result<ID3D11RenderTargetView> {
    let desc = D3D11_RENDER_TARGET_VIEW_DESC {
        Format: DXGI_FORMAT(format as i32),
        ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
        ..Default::default()
    };
    create("CreateRenderTargetView for a mirror", |out| unsafe {
        device.CreateRenderTargetView(texture, Some(&desc), out)
    })
}

/// `ovr_CreateMirrorTextureWithOptionsDX`, `GL` and `Vk`. Like in the original, the device is
/// checked first, then for a second mirror, then the description.
pub fn create_mirror(
    session: &Session,
    device: &GameDevice,
    desc: &MirrorTextureDesc,
) -> Result<abi::Mirror> {
    let second = || {
        OvrError::new(
            ERROR_REINITIALIZATION,
            "the session has a mirror texture already",
        )
    };
    create_on(session, device, |device, share| {
        if session.mirror.lock().unwrap().is_some() {
            return Err(second());
        }
        // Without the lock, because Direct3D may wait for another thread of the game.
        let mirror = Mirror::new(device, share, desc)?;
        // `ovr_Destroy` waits for the link, so it finds every mirror that gets past this.
        if session.is_closing() {
            return Err(display_lost());
        }
        let mut slot = session.mirror.lock().unwrap();
        if slot.is_some() {
            return Err(second());
        }
        crate::changed!("mirror texture", "{:#x} is {desc:?}", mirror.handle);
        Ok(ptr::without_provenance_mut(slot.insert(mirror).handle))
    })
}

/// `ovr_DestroyMirrorTexture`. An unknown handle is ignored.
pub fn destroy_mirror(session: &Session, handle: abi::Mirror) {
    let handle = handle.addr();
    let is_it = |mirror: &Mirror| mirror.handle == handle;
    let take = || {
        let mirror = session
            .mirror
            .lock()
            .unwrap()
            .take_if(|mirror| is_it(mirror));
        if mirror.is_some() {
            crate::changed!("mirror texture", "{handle:#x} destroyed");
        }
        mirror
    };
    // A statement of its own, so its lock ends before the next one.
    let foreign = session
        .mirror
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|mirror| is_it(mirror) && mirror.buffer.are_foreign());
    if !foreign {
        // Its textures end here, without the lock.
        drop(take());
        return;
    }
    let _submit = session.submit_lock.lock().unwrap();
    // `None`: another thread was faster.
    if take().is_some() {
        destroy_foreign(session, handle);
    }
}

/// A device on the software adapter WARP.
#[cfg(test)]
pub fn warp(flags: windows::Win32::Graphics::Direct3D11::D3D11_CREATE_DEVICE_FLAG) -> ID3D11Device {
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0};
    use windows::Win32::Graphics::Direct3D11::{D3D11_SDK_VERSION, D3D11CreateDevice};

    create("D3D11CreateDevice", |out| unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            Default::default(),
            flags,
            Some(&[D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            out,
            None,
            None,
        )
    })
    .unwrap()
}
