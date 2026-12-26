//! The game's textures and their way into the runtime's swapchains.
//!
//! A game draws into textures of our own on its device. They have exactly the format that LibOVR
//! promises, which the images of an OpenXR swapchain often do not have.
#![cfg(windows)]

use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use openxr_sys::{self as sys, Handle};
use oxivr_core::abi::*;
use oxivr_core::names::STALL_LIMIT;
use oxivr_core::textures::{ImageWait, Ring, TexturePlan, image_wait, plan};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_SINGLETHREADED, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Device,
    ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::core::{IUnknown, Interface};

use crate::guard::{OvrError, Result};
use crate::session::{Link, Session, display_lost};
use crate::xr::{Xr, check, enumerate};

/// One `ovrTextureSwapChain`. The game's handle is its key in `Session::chains`.
pub struct Chain {
    /// As the game gave it.
    pub desc: TextureSwapChainDesc,
    /// What the game draws into, one per place in the ring.
    pub buffers: Vec<ID3D11Texture2D>,
    pub ring: Ring,
    /// `None` for depth, which is not shown yet.
    pub runtime: Option<Arc<RuntimeChain>>,
    /// An image that was acquired but not released, because an earlier copy failed.
    acquired: Option<u32>,
}

/// It has no `Drop`: `xrDestroySession` destroys the swapchain too.
pub struct RuntimeChain {
    pub handle: sys::Swapchain,
    images: Vec<ID3D11Texture2D>,
    view_format: DXGI_FORMAT,
}

impl RuntimeChain {
    fn destroy(&self, xr: &Xr) {
        let result = unsafe { (xr.functions.destroy_swapchain)(self.handle) };
        // The error is in the log; the handle is gone in any case.
        let _ = check("xrDestroySwapchain", result);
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

/// `ovr_CreateTextureSwapChainDX`
pub fn create_chain(
    session: &Session,
    device: &IUnknown,
    desc: &TextureSwapChainDesc,
) -> Result<SwapChain> {
    let device: ID3D11Device = device.cast().map_err(|_| {
        OvrError::new(
            ERROR_UNSUPPORTED,
            "ovr_CreateTextureSwapChainDX: only Direct3D 11 devices are supported yet",
        )
    })?;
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
            // COM promises equal pointers only for `IUnknown`.
            if device.cast::<IUnknown>().ok() != link.device.cast::<IUnknown>().ok() {
                return Err(OvrError::new(
                    ERROR_UNSUPPORTED,
                    "ovr_CreateTextureSwapChainDX: this session uses another Direct3D 11 device, \
                     and a second one is not supported yet",
                ));
            }
            let buffers = (0..plan.length)
                .map(|_| create_texture(&device, desc, &plan))
                .collect::<Result<_>>()?;
            let runtime = if plan.is_depth {
                None
            } else {
                let runtime = create_runtime_chain(&session.xr, link, desc, &plan);
                Some(Arc::new(session.watch(runtime)?))
            };
            // `ovr_Destroy` waits for the link, so it finds every chain that gets past this.
            if session.is_closing() {
                if let Some(runtime) = &runtime {
                    runtime.destroy(&session.xr);
                }
                return Err(display_lost());
            }
            // Never used twice, so the handle of a destroyed chain stays unknown.
            static NEXT: AtomicUsize = AtomicUsize::new(1);
            let handle = NEXT.fetch_add(1, Ordering::Relaxed);
            let chain = Chain {
                desc: *desc,
                buffers,
                ring: Ring::new(plan.length),
                runtime,
                acquired: None,
            };
            session.chains.lock().unwrap().insert(handle, chain);
            Ok(ptr::without_provenance_mut(handle))
        })
        .flatten()
}

fn create_texture(
    device: &ID3D11Device,
    desc: &TextureSwapChainDesc,
    plan: &TexturePlan,
) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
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
    let mut texture = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }.map_err(|error| {
        OvrError::new(
            ERROR_INITIALIZE,
            format!("CreateTexture2D failed for {desc:?}: {error}"),
        )
    })?;
    texture.ok_or_else(|| OvrError::new(ERROR_INITIALIZE, "CreateTexture2D gave no texture"))
}

fn create_runtime_chain(
    xr: &Xr,
    link: &Link,
    desc: &TextureSwapChainDesc,
    plan: &TexturePlan,
) -> Result<RuntimeChain> {
    let formats = enumerate(
        "xrEnumerateSwapchainFormats",
        0,
        |capacity, count, formats| unsafe {
            (xr.functions.enumerate_swapchain_formats)(link.session, capacity, count, formats)
        },
    )?;
    crate::once!(LOG_INFO, "DXGI formats of the runtime: {formats:?}");
    let format = i64::from(plan.view_format);
    if !formats.contains(&format) {
        return Err(OvrError::new(
            ERROR_UNSUPPORTED,
            format!(
                "ovr_CreateTextureSwapChainDX: the OpenXR runtime does not list the format {} \
                 (DXGI {format})",
                format_name(desc.format)
            ),
        ));
    }
    let info = sys::SwapchainCreateInfo {
        ty: sys::SwapchainCreateInfo::TYPE,
        next: ptr::null(),
        create_flags: sys::SwapchainCreateFlags::EMPTY,
        usage_flags: sys::SwapchainUsageFlags::COLOR_ATTACHMENT
            | sys::SwapchainUsageFlags::SAMPLED
            | sys::SwapchainUsageFlags::TRANSFER_DST,
        format,
        sample_count: 1,
        width: desc.width as u32,
        height: desc.height as u32,
        face_count: 1,
        // A LibOVR layer cannot name a slice, so only slice 0 of the game's texture is shown.
        array_size: 1,
        mip_count: 1,
    };
    let mut handle = sys::Swapchain::NULL;
    check("xrCreateSwapchain", unsafe {
        (xr.functions.create_swapchain)(link.session, &info, &mut handle)
    })?;
    let mut chain = RuntimeChain {
        handle,
        images: Vec::new(),
        view_format: DXGI_FORMAT(plan.view_format as i32),
    };
    match runtime_images(xr, handle) {
        Ok(images) => {
            chain.images = images;
            Ok(chain)
        }
        Err(error) => {
            chain.destroy(xr);
            Err(error)
        }
    }
}

fn runtime_images(xr: &Xr, handle: sys::Swapchain) -> Result<Vec<ID3D11Texture2D>> {
    let empty = sys::SwapchainImageD3D11KHR {
        ty: sys::SwapchainImageD3D11KHR::TYPE,
        next: ptr::null_mut(),
        texture: ptr::null_mut(),
    };
    let images = enumerate(
        "xrEnumerateSwapchainImages",
        empty,
        |capacity, count, images| unsafe {
            (xr.functions.enumerate_swapchain_images)(handle, capacity, count, images.cast())
        },
    )?;
    images
        .iter()
        // SAFETY: OpenXR gives a living texture or, at worst, NULL. The clone adds a reference.
        .map(|image| unsafe { ID3D11Texture2D::from_raw_borrowed(&image.texture) }.cloned())
        .collect::<Option<_>>()
        .ok_or_else(|| {
            OvrError::new(
                ERROR_SERVICE_ERROR,
                "the OpenXR runtime gave a NULL texture",
            )
        })
}

/// The colour formats that get past `plan`.
fn format_name(format: i32) -> &'static str {
    match format {
        FORMAT_R8G8B8A8_UNORM => "R8G8B8A8_UNORM",
        FORMAT_R8G8B8A8_UNORM_SRGB => "R8G8B8A8_UNORM_SRGB",
        FORMAT_B8G8R8A8_UNORM => "B8G8R8A8_UNORM",
        FORMAT_B8G8R8A8_UNORM_SRGB => "B8G8R8A8_UNORM_SRGB",
        FORMAT_B8G8R8X8_UNORM => "B8G8R8X8_UNORM",
        FORMAT_B8G8R8X8_UNORM_SRGB => "B8G8R8X8_UNORM_SRGB",
        FORMAT_R16G16B16A16_FLOAT => "R16G16B16A16_FLOAT",
        FORMAT_R11G11B10_FLOAT => "R11G11B10_FLOAT",
        _ => "unknown",
    }
}

/// `ovr_DestroyTextureSwapChain`. An unknown handle is ignored.
pub fn destroy_chain(session: &Session, handle: SwapChain) -> Result<()> {
    // No frame may be using the chain.
    let _submit = session.submit_lock.lock().unwrap();
    session.with_link(|_| {
        let chain = session.chains.lock().unwrap().remove(&handle.addr());
        if let Some(Chain {
            runtime: Some(runtime),
            ..
        }) = &chain
        {
            runtime.destroy(&session.xr);
        }
    })
}

/// Brings the last commit of a chain to the runtime, if that has not happened yet. The caller
/// holds `submit_lock` and the link, so the chain and its swapchain cannot go away meanwhile.
pub fn publish(session: &Session, context: &ID3D11DeviceContext, handle: SwapChain) -> Result<()> {
    // shortcut: one GPU copy per texture and frame; use the runtime image directly if
    // measurements show a problem
    let functions = &session.xr.functions;
    // The lock is taken for short accesses only: the game may commit during the wait.
    let with_chain = |body: &mut dyn FnMut(&mut Chain)| {
        if let Some(chain) = session.chains.lock().unwrap().get_mut(&handle.addr()) {
            body(chain);
        }
    };

    let mut work = None;
    with_chain(&mut |chain| {
        if chain.ring.pending {
            work = chain
                .runtime
                .clone()
                .map(|runtime| (runtime, chain.acquired));
        }
    });
    let Some((runtime, acquired)) = work else {
        return Ok(());
    };
    let index = match acquired {
        // A repeated `EndFrame` after an error: OpenXR still waits for this image.
        Some(index) => index,
        None => {
            let info = sys::SwapchainImageAcquireInfo {
                ty: sys::SwapchainImageAcquireInfo::TYPE,
                next: ptr::null(),
            };
            let mut index = 0;
            let result =
                unsafe { (functions.acquire_swapchain_image)(runtime.handle, &info, &mut index) };
            session.watch(check("xrAcquireSwapchainImage", result))?;
            with_chain(&mut |chain| chain.acquired = Some(index));
            index
        }
    };

    let info = sys::SwapchainImageWaitInfo {
        ty: sys::SwapchainImageWaitInfo::TYPE,
        next: ptr::null(),
        timeout: sys::Duration::from_nanos(STALL_LIMIT.as_nanos() as i64),
    };
    let result = unsafe { (functions.wait_swapchain_image)(runtime.handle, &info) };
    session.watch(check("xrWaitSwapchainImage", result))?;
    match image_wait(result.into_raw()) {
        ImageWait::Ready => {}
        ImageWait::Stalled => {
            session.lose();
            return Err(OvrError::new(
                ERROR_TIMEOUT,
                "the OpenXR runtime gave no free image within 30 s",
            ));
        }
        ImageWait::Failed => {
            return Err(OvrError::new(
                ERROR_SERVICE_ERROR,
                format!("xrWaitSwapchainImage: unexpected result {result:?}"),
            ));
        }
    }

    let mut source = None;
    with_chain(&mut |chain| {
        source = chain
            .ring
            .committed
            .map(|i| (chain.buffers[i].clone(), chain.desc.samples));
        // Now, so that a commit during the copy is not forgotten.
        chain.ring.pending = false;
    });
    if let (Some((source, samples)), Some(image)) = (source, runtime.images.get(index as usize)) {
        // Neither call changes the pipeline state of the game. 0 is mip 0 of slice 0.
        unsafe {
            if samples > 1 {
                context.ResolveSubresource(image, 0, &source, 0, runtime.view_format);
            } else {
                context.CopySubresourceRegion(image, 0, 0, 0, 0, &source, 0, None);
            }
        }
    }

    let info = sys::SwapchainImageReleaseInfo {
        ty: sys::SwapchainImageReleaseInfo::TYPE,
        next: ptr::null(),
    };
    let result = unsafe { (functions.release_swapchain_image)(runtime.handle, &info) };
    let released = session.watch(check("xrReleaseSwapchainImage", result));
    with_chain(&mut |chain| match released {
        Ok(()) => chain.acquired = None,
        Err(_) => chain.ring.pending = true,
    });
    released
}
