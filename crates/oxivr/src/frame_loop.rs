//! Wait, Begin, End and Submit. The lock order is written in `session`.
#![cfg(windows)]

use std::ptr;
use std::sync::MutexGuard;
use std::time::{Duration, Instant};

use openxr_sys as sys;
use oxivr_core::abi::*;
use oxivr_core::frame::{CanBegin, FrameLoop, FrameTime};
use oxivr_core::layers::{self, EyeLayer, clean_pose};
use oxivr_core::names::STALL_LIMIT;
use oxivr_core::stats::PerfSample;
use oxivr_core::textures::clip_viewport;

use crate::d3d11;
use crate::guard::{OvrError, Result};
use crate::session::{Link, LinkKind, Session, display_lost, requested_minor};
use crate::xr::now;

fn alive(session: &Session) -> Result<()> {
    if session.is_closing() || session.tracker().is_lost() {
        return Err(display_lost());
    }
    Ok(())
}

/// No frame can be waited before the first texture chain brings the session of the game, so a frame
/// call fails at once instead of waiting for one.
fn need_chain(session: &Session) -> Result<()> {
    if session.with_link(|link| link.kind)? != LinkKind::Game {
        return Err(OvrError::new(
            ERROR_NOT_INITIALIZED,
            "a frame call came before the first texture chain",
        ));
    }
    Ok(())
}

/// Blocks until another frame call changes `frames`. The limit counts from `start`; the caller
/// must hold no other lock.
fn sleep_until_changed(
    session: &Session,
    frames: MutexGuard<FrameLoop>,
    start: Instant,
) -> Result<()> {
    let left = STALL_LIMIT.saturating_sub(start.elapsed());
    if left.is_zero() {
        drop(frames);
        session.lose();
        return Err(OvrError::new(
            ERROR_TIMEOUT,
            "a frame call waited 30 s for the call before it",
        ));
    }
    drop(session.frame_changed.wait_timeout(frames, left).unwrap());
    Ok(())
}

/// `ovr_WaitToBeginFrame`
pub fn wait(session: &Session, index: i64) -> Result<()> {
    alive(session)?;
    need_chain(session)?;
    let mut last_wake = wait_turn(session)?;
    session.pump(false);
    start_or_stop(session)?;

    // `wait_lock` keeps the session alive and running from here on.
    let time = if session.tracker().running() {
        let handle = session.with_link(|link| link.session)?;
        let time = session
            .xr
            .wait_frame(handle)
            .inspect_err(|_| session.lose())?;
        *last_wake = now();
        // The frame is waited, so an error here must not stop it. It is in the log.
        let _ = session.watch(session.input.sync(&session.xr, handle));
        time
    } else {
        let period = session.info.period;
        let now = now();
        let wake = (*last_wake + period).max(now);
        std::thread::sleep(Duration::from_secs_f64(wake - now));
        *last_wake = wake;
        let xr_display = session.watch(session.xr.to_xr_time(wake + period))?;
        FrameTime::local(wake, period, xr_display.as_nanos())
    };

    let mut frames = session.frames.lock().unwrap();
    alive(session)?;
    frames.wait_done(index, time);
    session.wait_returned.lock().unwrap()[1] = now();
    session.frame_changed.notify_all();
    Ok(())
}

/// Waits until the frame before has begun and returns with `wait_lock`.
fn wait_turn(session: &Session) -> Result<MutexGuard<'_, f64>> {
    let start = Instant::now();
    loop {
        let wait = session.wait_lock.lock().unwrap();
        let frames = session.frames.lock().unwrap();
        alive(session)?;
        if !frames.wait_blocked() {
            return Ok(wait);
        }
        drop(wait);
        sleep_until_changed(session, frames, start)?;
    }
}

/// Begins or ends the OpenXR session when its state asks for it. The caller holds `wait_lock`.
/// `submit_lock` is taken only when there is something to do, so an ordinary wait never waits for
/// `EndFrame` on another thread.
fn start_or_stop(session: &Session) -> Result<()> {
    let must_change = {
        let tracker = session.tracker();
        tracker.must_end() || tracker.must_begin()
    };
    if !must_change {
        return Ok(());
    }
    let _submit = session.submit_lock.lock().unwrap();
    alive(session)?;
    let handle = session.with_link(|link| link.session)?;
    if session.tracker().must_end() {
        session.end_session(handle)?;
    }
    if session.tracker().must_begin() {
        session.begin_session(handle)?;
    }
    Ok(())
}

/// `ovr_BeginFrame`
pub fn begin(session: &Session, index: i64) -> Result<()> {
    alive(session)?;
    need_chain(session)?;
    let start = Instant::now();
    loop {
        let submit = session.submit_lock.lock().unwrap();
        let frames = session.frames.lock().unwrap();
        alive(session)?;
        let time = match frames.can_begin() {
            CanBegin::AlreadyBegun => {
                return Err(OvrError::new(
                    ERROR_INVALID_OPERATION,
                    "ovr_BeginFrame: a frame has begun already",
                ));
            }
            CanBegin::NeedsWait => {
                drop(submit);
                sleep_until_changed(session, frames, start)?;
                continue;
            }
            CanBegin::Ready(time) => time,
        };
        drop(frames);
        // `submit_lock` guarantees that the session of the frame still runs.
        if time.in_session {
            let handle = session.with_link(|link| link.session)?;
            session.watch(session.xr.begin_frame(handle))?;
        }
        let mut frames = session.frames.lock().unwrap();
        frames.begin(index);
        {
            let mut returned = session.wait_returned.lock().unwrap();
            returned[0] = returned[1];
        }
        session.frame_changed.notify_all();
        return Ok(());
    }
}

/// `ovr_EndFrame`
///
/// # Safety
///
/// See [`layers::read`].
pub unsafe fn end(
    session: &Session,
    index: i64,
    layers: *const *const LayerHeader,
    count: u32,
) -> Result<()> {
    let _submit = session.submit_lock.lock().unwrap();
    alive(session)?;
    let time = session.frames.lock().unwrap().check_end(index);
    let time = time
        .map_err(|code| OvrError::new(code, "ovr_EndFrame: no frame with this index has begun"))?;
    // SAFETY: the caller vouches for the list.
    let layers = unsafe { layers::read(layers, count, requested_minor()) }.map_err(|code| {
        let text = if code == ERROR_UNSUPPORTED {
            "ovr_EndFrame: this kind of layer is not supported yet"
        } else {
            "ovr_EndFrame: bad layer"
        };
        OvrError::new(code, text)
    })?;
    // Also for a frame that is dropped, so a mistake shows with the headset off too.
    let layers = layers
        .iter()
        .flatten()
        .map(|layer| Ok((layer, views(session, layer)?)))
        .collect::<Result<Vec<_>>>()?;

    // Without a session the picture is dropped and its commit stays for the next frame.
    if time.in_session {
        session
            .with_link(|link| show(session, link, &time, &layers))
            .flatten()?;
        session.tracker().frame_accepted();
    }
    session.frames.lock().unwrap().ended();
    let started = session.wait_returned.lock().unwrap()[0];
    session.stats.lock().unwrap().push(PerfSample {
        display: time.display,
        period: time.period,
        app_cpu: (now() - started) as f32,
    });
    Ok(())
}

type Views = [sys::CompositionLayerProjectionView; 2];

/// Checks the chains and rectangles of a layer and builds its OpenXR views.
fn views(session: &Session, layer: &EyeLayer) -> Result<Views> {
    let chains = session.chains.lock().unwrap();
    let view = |eye: usize| {
        let chain = chains.get(&layer.textures[eye].addr()).ok_or_else(|| {
            OvrError::new(
                ERROR_INVALID_PARAMETER,
                "ovr_EndFrame: a layer uses a texture chain that does not exist",
            )
        })?;
        let runtime = chain.runtime.as_ref().ok_or_else(|| {
            OvrError::new(
                ERROR_INVALID_PARAMETER,
                "ovr_EndFrame: a layer uses a depth chain as its picture",
            )
        })?;
        if chain.ring.committed.is_none() {
            return Err(OvrError::new(
                ERROR_TEXTURE_SWAP_CHAIN_INVALID,
                "ovr_EndFrame: a layer uses a texture chain that was never committed",
            ));
        }
        let size = Sizei {
            w: chain.desc.width,
            h: chain.desc.height,
        };
        let rect = clip_viewport(layer.viewport[eye], size).map_err(|code| {
            OvrError::new(code, "ovr_EndFrame: a viewport lies outside of its texture")
        })?;
        let (pose, replaced) = clean_pose(layer.render_pose[eye]);
        if replaced {
            crate::once!(LOG_INFO, "the game gave a render pose that is no pose");
        }
        let fov = layer.fov[eye];
        Ok(sys::CompositionLayerProjectionView {
            ty: sys::CompositionLayerProjectionView::TYPE,
            next: ptr::null(),
            pose: sys::Posef {
                orientation: sys::Quaternionf {
                    x: pose.orientation.x,
                    y: pose.orientation.y,
                    z: pose.orientation.z,
                    w: pose.orientation.w,
                },
                position: sys::Vector3f {
                    x: pose.position.x,
                    y: pose.position.y,
                    z: pose.position.z,
                },
            },
            fov: sys::Fovf {
                angle_left: -fov.left.atan(),
                angle_right: fov.right.atan(),
                angle_up: fov.up.atan(),
                angle_down: -fov.down.atan(),
            },
            sub_image: sys::SwapchainSubImage {
                swapchain: runtime.handle,
                image_rect: sys::Rect2Di {
                    offset: sys::Offset2Di {
                        x: rect.pos.x,
                        y: rect.pos.y,
                    },
                    extent: sys::Extent2Di {
                        width: rect.size.w,
                        height: rect.size.h,
                    },
                },
                image_array_index: 0,
            },
        })
    };
    Ok([view(0)?, view(1)?])
}

/// Copies the new textures and ends the frame. A failed copy leaves the frame open, so the game
/// may end it again.
fn show(
    session: &Session,
    link: &Link,
    time: &FrameTime,
    layers: &[(&EyeLayer, Views)],
) -> Result<()> {
    let context = unsafe { link.device.GetImmediateContext() }.map_err(|error| {
        OvrError::new(ERROR_SERVICE_ERROR, format!("GetImmediateContext: {error}"))
    })?;
    for (layer, _) in layers {
        for texture in layer.textures {
            d3d11::publish(session, &context, texture)?;
        }
    }

    let projections: Vec<_> = layers
        .iter()
        .enumerate()
        .map(|(i, (layer, views))| sys::CompositionLayerProjection {
            ty: sys::CompositionLayerProjection::TYPE,
            next: ptr::null(),
            layer_flags: if i == 0 {
                sys::CompositionLayerFlags::EMPTY
            } else {
                sys::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
            },
            space: if layer.head_locked {
                link.view_space
            } else {
                session.base_space(link)
            },
            view_count: views.len() as u32,
            views: views.as_ptr(),
        })
        .collect();
    let pointers: Vec<_> = projections
        .iter()
        .map(|layer| ptr::from_ref(layer).cast())
        .collect();
    session
        .watch(
            session
                .xr
                .end_frame(link.session, time, link.blend_mode, &pointers),
        )
        // The runtime would refuse a second try too, so the next one ends only our own frame.
        .inspect_err(|_| session.frames.lock().unwrap().detach_begun())
}

/// `ovr_SubmitFrame` and `ovr_SubmitFrame2`: ends the frame, then waits for the next one and
/// begins it. No lock is held between the calls.
///
/// # Safety
///
/// See [`layers::read`].
pub unsafe fn submit(
    session: &Session,
    index: i64,
    layers: *const *const LayerHeader,
    count: u32,
) -> Result<()> {
    let (index, open, needs_wait) = {
        let frames = session.frames.lock().unwrap();
        (
            frames.resolve(index),
            frames.begun_index().is_some(),
            frames.needs_wait_before_submit(),
        )
    };
    // Nothing is open at the first call and after a failed one.
    if needs_wait {
        wait(session, index.wrapping_sub(1))?;
    }
    if !open {
        let cur = session.frames.lock().unwrap().cur();
        begin(session, cur)?;
    }
    let begun = session.frames.lock().unwrap().begun_index();
    // SAFETY: the caller vouches for the list. Without a begun frame, `end` refuses any index.
    unsafe { end(session, begun.unwrap_or(index), layers, count) }?;
    wait(session, index)?;
    let next = session.frames.lock().unwrap().advance();
    begin(session, next)
}
