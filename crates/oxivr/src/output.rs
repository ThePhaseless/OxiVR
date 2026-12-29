//! The two OpenXR swapchains that hold the composed picture, one per eye.
#![cfg(windows)]

use std::ptr;

use openxr_sys::{self as sys, Handle};
use oxivr_core::abi::*;
use oxivr_core::compose::capacity;
use oxivr_core::names::STALL_LIMIT;
use oxivr_core::textures::{
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_FORMAT_R16G16B16A16_FLOAT, ImageWait, image_wait,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_QUERY_DESC, D3D11_QUERY_EVENT, D3D11_RENDER_TARGET_VIEW_DESC,
    D3D11_RTV_DIMENSION_TEXTURE2D, ID3D11DepthStencilView, ID3D11Device, ID3D11DeviceContext,
    ID3D11Query, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::{BOOL, Interface};

use crate::changed;
use crate::compose::{Compositor, depth_view};
use crate::d3d11::{Mirror, create};
use crate::guard::{OvrError, Result};
use crate::session::{Link, Session};
use crate::shared::{Bring, Share};
use crate::xr::{Xr, call, enumerate};

/// The picture is linear light, so a format must be sRGB or float.
const FORMATS: [u32; 3] = [
    DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    DXGI_FORMAT_R16G16B16A16_FLOAT,
];

/// The swapchain of one eye. It has no `Drop`: `xrDestroySession` destroys the swapchain too.
struct Output {
    handle: sys::Swapchain,
    images: Vec<ID3D11RenderTargetView>,
    size: Sizei,
    depth: Option<ID3D11DepthStencilView>,
    /// An image that was not released yet. It stays here when a frame fails, because OpenXR gives
    /// no other one before its release.
    acquired: Option<Acquired>,
}

#[derive(Clone, Copy)]
struct Acquired {
    index: u32,
    /// OpenXR refuses a second wait for the same image.
    waited: bool,
}

/// An image that may be drawn into until its release.
pub struct Image {
    pub swapchain: sys::Swapchain,
    pub color: ID3D11RenderTargetView,
    pub depth: Option<ID3D11DepthStencilView>,
}

/// Everything that draws and shows the picture on the device of the OpenXR session.
pub struct Outputs {
    pub compositor: Compositor,
    context: ID3D11DeviceContext,
    format: i64,
    eyes: [Option<Output>; 2],
    /// Swapchains that became too small. OpenXR allows their end only after the GPU has finished
    /// with them, which the query tells.
    retired: Vec<(Output, ID3D11Query)>,
    /// Only while the game has textures of another graphics API than Direct3D 11.
    pub share: Option<Share>,
}

impl Outputs {
    pub fn new(xr: &Xr, link: &Link) -> Result<Self> {
        let formats = enumerate(
            "xrEnumerateSwapchainFormats",
            0,
            |capacity, count, formats| unsafe {
                (xr.functions.enumerate_swapchain_formats)(link.session, capacity, count, formats)
            },
        )?;
        crate::once!(LOG_INFO, "DXGI formats of the runtime: {formats:?}");
        // The runtime puts the format that it prefers first.
        let format = formats
            .iter()
            .copied()
            .find(|&format| FORMATS.iter().any(|&known| i64::from(known) == format))
            .ok_or_else(|| {
                OvrError::new(
                    ERROR_UNSUPPORTED,
                    format!(
                        "the OpenXR runtime has none of the DXGI formats {FORMATS:?}, only \
                         {formats:?}"
                    ),
                )
            })?;
        let context = unsafe { link.device.GetImmediateContext() }.map_err(|error| {
            OvrError::new(ERROR_INITIALIZE, format!("GetImmediateContext: {error}"))
        })?;
        Ok(Self {
            compositor: Compositor::new(&link.device)?,
            context,
            format,
            eyes: [None, None],
            retired: Vec::new(),
            share: None,
        })
    }

    // The turns of a game that does not use Direct3D 11, see `shared`. For others these do nothing.

    /// Fetches the pictures of the game before we draw.
    pub fn receive(&mut self, pictures: &[Bring]) -> Result<()> {
        self.share
            .as_mut()
            .map_or(Ok(()), |share| share.receive(pictures))
    }

    /// Our drawing is done.
    pub fn composed(&mut self) -> Result<()> {
        self.share.as_mut().map_or(Ok(()), Share::composed)
    }

    /// Hands our picture to the mirror texture of the game.
    pub fn show_mirror(&mut self, mirror: &Mirror) -> Result<()> {
        self.share
            .as_mut()
            .map_or(Ok(()), |share| share.show_mirror(mirror))
    }

    /// Destroys the retired swapchains that the GPU has finished with. It never waits.
    pub fn sweep(&mut self, xr: &Xr) {
        let context = &self.context;
        self.retired.retain(|(output, query)| {
            // It stays false while the GPU is busy.
            let mut done = BOOL(0);
            let size = size_of::<BOOL>() as u32;
            let result = unsafe { context.GetData(query, Some((&raw mut done).cast()), size, 0) };
            let done = result.is_ok() && done.as_bool();
            if done {
                destroy(xr, output.handle);
            }
            !done
        });
    }

    /// An image for this eye that is at least as large as `wanted`. After an error the next try
    /// goes on where this one ended.
    pub fn acquire(
        &mut self,
        session: &Session,
        link: &Link,
        eye: usize,
        wanted: Sizei,
        needs_depth: bool,
    ) -> Result<Image> {
        let output = session.watch(self.prepare(session, link, eye, wanted))?;
        if needs_depth && output.depth.is_none() {
            output.depth = Some(depth_view(&link.device, output.size)?);
        }

        let functions = &session.xr.functions;
        let Acquired { index, waited } = match output.acquired {
            // A repeated `EndFrame` after an error.
            Some(acquired) => acquired,
            None => {
                let info = sys::SwapchainImageAcquireInfo {
                    ty: sys::SwapchainImageAcquireInfo::TYPE,
                    next: ptr::null(),
                };
                let mut index = 0;
                session.watch(call("xrAcquireSwapchainImage", || unsafe {
                    (functions.acquire_swapchain_image)(output.handle, &info, &mut index)
                }))?;
                *output.acquired.insert(Acquired {
                    index,
                    waited: false,
                })
            }
        };
        if !waited {
            wait(session, output.handle)?;
            output.acquired = Some(Acquired {
                index,
                waited: true,
            });
        }
        let color = output.images.get(index as usize).ok_or_else(|| {
            OvrError::new(
                ERROR_SERVICE_ERROR,
                format!("the OpenXR runtime gave the unknown swapchain image {index}"),
            )
        })?;
        Ok(Image {
            swapchain: output.handle,
            color: color.clone(),
            depth: output.depth.clone().filter(|_| needs_depth),
        })
    }

    /// Makes the swapchain of this eye, or a larger one.
    fn prepare(
        &mut self,
        session: &Session,
        link: &Link,
        eye: usize,
        wanted: Sizei,
    ) -> Result<&mut Output> {
        let current = &mut self.eyes[eye];
        let old = current.as_ref().map_or(Sizei::default(), |old| old.size);
        let size = capacity(old, wanted, session.info.max_size[eye]);
        if let Some(output) = current.take_if(|_| size != old) {
            let desc = D3D11_QUERY_DESC {
                Query: D3D11_QUERY_EVENT,
                MiscFlags: 0,
            };
            let query = create("CreateQuery", |out| unsafe {
                link.device.CreateQuery(&desc, out)
            });
            // Without a query it lives until `xrDestroySession`. The error is in the log.
            if let Ok(query) = query {
                unsafe { self.context.End(&query) };
                self.retired.push((output, query));
            }
        }
        match current {
            Some(output) => Ok(output),
            None => {
                let new = Output::new(&session.xr, link, self.format, size)?;
                changed!(
                    format!("swapchain of eye {eye}"),
                    "{size:?}, DXGI format {}",
                    self.format,
                );
                Ok(current.insert(new))
            }
        }
    }

    /// Gives the image of this eye to the runtime.
    pub fn release(&mut self, session: &Session, eye: usize) -> Result<()> {
        let Some(output) = &mut self.eyes[eye] else {
            return Ok(());
        };
        let info = sys::SwapchainImageReleaseInfo {
            ty: sys::SwapchainImageReleaseInfo::TYPE,
            next: ptr::null(),
        };
        session.watch(call("xrReleaseSwapchainImage", || unsafe {
            (session.xr.functions.release_swapchain_image)(output.handle, &info)
        }))?;
        output.acquired = None;
        Ok(())
    }
}

impl Output {
    fn new(xr: &Xr, link: &Link, format: i64, size: Sizei) -> Result<Self> {
        let info = sys::SwapchainCreateInfo {
            ty: sys::SwapchainCreateInfo::TYPE,
            next: ptr::null(),
            create_flags: sys::SwapchainCreateFlags::EMPTY,
            usage_flags: sys::SwapchainUsageFlags::COLOR_ATTACHMENT,
            format,
            sample_count: 1,
            width: size.w as u32,
            height: size.h as u32,
            face_count: 1,
            array_size: 1,
            mip_count: 1,
        };
        let mut handle = sys::Swapchain::NULL;
        call("xrCreateSwapchain", || unsafe {
            (xr.functions.create_swapchain)(link.session, &info, &mut handle)
        })?;
        let images = render_targets(xr, &link.device, handle, format)
            .inspect_err(|_| destroy(xr, handle))?;
        Ok(Self {
            handle,
            images,
            size,
            depth: None,
            acquired: None,
        })
    }
}

fn destroy(xr: &Xr, handle: sys::Swapchain) {
    // The error is in the log; the handle is gone in any case.
    let _ = call("xrDestroySwapchain", || unsafe {
        (xr.functions.destroy_swapchain)(handle)
    });
}

fn render_targets(
    xr: &Xr,
    device: &ID3D11Device,
    handle: sys::Swapchain,
    format: i64,
) -> Result<Vec<ID3D11RenderTargetView>> {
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
    // Runtimes may give typeless images, so the view must name the format.
    let desc = D3D11_RENDER_TARGET_VIEW_DESC {
        Format: DXGI_FORMAT(format as i32),
        ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
        ..Default::default()
    };
    images
        .iter()
        .map(|image| {
            // SAFETY: OpenXR gives a living texture or, at worst, NULL.
            let texture = unsafe { ID3D11Texture2D::from_raw_borrowed(&image.texture) }
                .ok_or_else(|| {
                    OvrError::new(
                        ERROR_SERVICE_ERROR,
                        "the OpenXR runtime gave a NULL texture",
                    )
                })?;
            create("CreateRenderTargetView", |out| unsafe {
                device.CreateRenderTargetView(texture, Some(&desc), out)
            })
        })
        .collect()
}

fn wait(session: &Session, handle: sys::Swapchain) -> Result<()> {
    let info = sys::SwapchainImageWaitInfo {
        ty: sys::SwapchainImageWaitInfo::TYPE,
        next: ptr::null(),
        timeout: sys::Duration::from_nanos(STALL_LIMIT.as_nanos() as i64),
    };
    let result = session.watch(call("xrWaitSwapchainImage", || unsafe {
        (session.xr.functions.wait_swapchain_image)(handle, &info)
    }))?;
    match image_wait(result.into_raw()) {
        ImageWait::Ready => Ok(()),
        ImageWait::Stalled => {
            session.lose();
            Err(OvrError::new(
                ERROR_TIMEOUT,
                "the OpenXR runtime gave no free image within 30 s",
            ))
        }
        ImageWait::Failed => Err(OvrError::new(
            ERROR_SERVICE_ERROR,
            format!("xrWaitSwapchainImage: unexpected result {result:?}"),
        )),
    }
}
