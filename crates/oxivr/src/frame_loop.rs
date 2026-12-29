//! Wait, Begin, End and Submit. The lock order is written in `session`.
#![cfg(windows)]

use std::collections::BTreeMap;
use std::ptr;
use std::sync::MutexGuard;
use std::time::{Duration, Instant};

use openxr_sys as sys;
use oxivr_core::abi::*;
use oxivr_core::compose::{self, Eyes, Placed};
use oxivr_core::frame::{CanBegin, FrameLoop, FrameTime};
use oxivr_core::graphics::Identity;
use oxivr_core::layers::{Shape, clean_pose, read_list};
use oxivr_core::names::{STALL_LIMIT, Stage};
use oxivr_core::stats::PerfSample;

use crate::compose::{Source, Target};
use crate::d3d11::{Mirror, Picture};
use crate::guard::{OvrError, Result};
use crate::input;
use crate::output::Outputs;
use crate::session::{Link, Session, display_lost, requested_minor};
use crate::shared::Bring;
use crate::swap::reached;
use crate::xr::{now, pose_to_xr};

/// How long a blocked call sleeps before it reads events: OpenXR has no way to wait for one, and
/// maybe no other thread learns of a loss.
const EVENT_PAUSE: Duration = Duration::from_millis(100);

/// Like in the original, a frame needs a texture chain or a mirror texture: the first one brings
/// the device, and after the last one is gone the next may bring another. So a frame call fails at
/// once.
fn need_texture(session: &Session) -> Result<()> {
    if !session.with_link(|_| session.in_use())? {
        return Err(OvrError::new(
            ERROR_NOT_INITIALIZED,
            "a frame call came while the game has no texture",
        ));
    }
    Ok(())
}

/// Blocks until another frame call changes `frames`, or for a short time. The limit counts from
/// `start`; the caller must hold no other lock.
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
    let (frames, pause) = session
        .frame_changed
        .wait_timeout(frames, left.min(EVENT_PAUSE))
        .unwrap();
    drop(frames);
    if pause.timed_out() {
        session.pump(true);
    }
    Ok(())
}

/// `ovr_WaitToBeginFrame`
pub fn wait(session: &Session, index: i64) -> Result<()> {
    session.alive()?;
    need_texture(session)?;
    let mut last_wake = wait_turn(session)?;
    session.pump(false);
    // `xrWaitFrame` could block for ever in a runtime that goes away.
    session.alive()?;
    start_or_stop(session)?;

    // `wait_lock` keeps the session alive and running from here on.
    let time = if session.tracker().running() {
        let handle = session.with_link(|link| link.session)?;
        let time = session
            .xr
            .wait_frame(handle)
            .inspect_err(|_| session.lose())?;
        *last_wake = now();
        session.follow_runtime(sys::Time::from_nanos(time.xr_display));
        // The frame is waited, so an error here must not stop it. It is in the log.
        let _ = session.with_link(|link| input::refresh(session, link));
        time
    } else {
        let period = session.frames.lock().unwrap().period();
        let period = period.unwrap_or(session.info.period);
        let now = now();
        let wake = (*last_wake + period).max(now);
        std::thread::sleep(Duration::from_secs_f64(wake - now));
        *last_wake = wake;
        let xr_display = session.watch(session.xr.to_xr_time(wake + period))?;
        FrameTime::local(wake, period, xr_display.as_nanos())
    };

    let mut frames = session.frames.lock().unwrap();
    session.alive()?;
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
        session.alive()?;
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
    session.alive()?;
    let handle = session.with_link(|link| link.session)?;
    if session.tracker().must_end() {
        session.end_session(handle)?;
    }
    if session.tracker().must_begin() {
        session.begin_session(handle)?;
    }
    Ok(())
}

/// Like in the original, this mistake counts before a loss and a missing texture.
fn need_no_begun(frames: &FrameLoop) -> Result<()> {
    if frames.begun_index().is_some() {
        return Err(OvrError::new(
            ERROR_INVALID_OPERATION,
            "ovr_BeginFrame: a frame has begun already",
        ));
    }
    Ok(())
}

/// `ovr_BeginFrame`
pub fn begin(session: &Session, index: i64) -> Result<()> {
    need_no_begun(&session.frames.lock().unwrap())?;
    session.alive()?;
    need_texture(session)?;
    let start = Instant::now();
    loop {
        let submit = session.submit_lock.lock().unwrap();
        let frames = session.frames.lock().unwrap();
        need_no_begun(&frames)?;
        session.alive()?;
        let CanBegin::Ready(time) = frames.can_begin() else {
            drop(submit);
            sleep_until_changed(session, frames, start)?;
            continue;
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
/// See [`read_list`].
pub unsafe fn end(
    session: &Session,
    index: i64,
    view_scale: Option<ViewScaleDesc>,
    layers: *const *const LayerHeader,
    count: u32,
) -> Result<()> {
    let _submit = session.submit_lock.lock().unwrap();
    if session.is_closing() {
        return Err(display_lost());
    }
    let time = session.frames.lock().unwrap().check_end(index);
    let time = time
        .map_err(|code| OvrError::new(code, "ovr_EndFrame: no frame with this index has begun"))?;
    // Also for a frame that is dropped, so a mistake shows with the headset off too.
    // SAFETY: the caller vouches for the list.
    let frame = unsafe { Frame::read(session, layers, count) }?;
    // Like in the original, only after the mistakes of the game.
    session.alive()?;
    need_queue(session, &frame)?;
    crate::changed!("view scale", "{view_scale:.4?}");
    crate::changed!("frame", "in the OpenXR session: {}", time.in_session);

    // Without a session the picture is dropped and its commit stays for the next frame.
    if time.in_session {
        // Now, because `eye_poses` takes the link itself.
        let own = session.eye_poses();
        let (offsets, world_scale) = match view_scale {
            // Like in the original, only the position of the game counts.
            Some(ViewScaleDesc { poses, scale }) => {
                let offsets = [0, 1].map(|eye| Posef {
                    position: usable_pose(poses[eye]).position,
                    ..own[eye]
                });
                (offsets, scale)
            }
            None => (own, 1.0),
        };
        session
            .with_link(|link| show(session, link, &time, &frame, offsets, world_scale))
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
    // The frame is over, so an error here must not reach the game. It is in the log.
    let _ = session.with_link(|link| input::vibrate(session, link, time.period));
    Ok(())
}

/// Without the queue of a Vulkan game nothing can come over. The frame stays open, so the game may
/// set the queue and end it again.
fn need_queue(session: &Session, frame: &Frame) -> Result<()> {
    let is_vulkan = session.with_link(|link| matches!(link.game, Some(Identity::Vulkan(_))))?;
    if !is_vulkan || session.vulkan.lock().unwrap().has_queue() {
        return Ok(());
    }
    let code = if frame.layers.is_empty() {
        ERROR_NOT_INITIALIZED
    } else {
        ERROR_INITIALIZE
    };
    Err(OvrError::new(
        code,
        "ovr_EndFrame: the game has not called ovr_SetSynchronizationQueueVk",
    ))
}

/// A pose that OpenXR takes.
pub fn usable_pose(pose: Posef) -> Posef {
    let (pose, replaced) = clean_pose(pose);
    if replaced {
        log_replaced_pose();
    }
    pose
}

fn log_replaced_pose() {
    crate::once!(LOG_INFO, "the game gave a pose that is no pose");
}

/// The layers of one `EndFrame` and what they show.
#[derive(Default)]
struct Frame {
    layers: Vec<Placed>,
    /// By the handle of the chain. The game may commit during the frame, so every chain is looked
    /// at only once.
    pictures: BTreeMap<usize, Picture>,
}

impl Frame {
    /// Checks the layers and their chains in the order of the list; the first error wins.
    ///
    /// # Safety
    ///
    /// See [`read_list`].
    unsafe fn read(
        session: &Session,
        layers: *const *const LayerHeader,
        count: u32,
    ) -> Result<Self> {
        let bad = |code| OvrError::new(code, "ovr_EndFrame: bad layer");
        let mut frame = Self::default();
        // SAFETY: the caller vouches for the list.
        let layers = unsafe { read_list(layers, count, requested_minor()) }.map_err(bad)?;
        for (slot, layer) in layers.enumerate() {
            let Some(layer) = layer.map_err(bad)? else {
                continue;
            };
            let color = frame.look_up(session, layer.color)?;
            let depth = match layer.depth {
                Some(depth) => frame.look_up(session, depth)?,
                None => Default::default(),
            };
            if layer.pose_replaced {
                log_replaced_pose();
            }
            if let Shape::Eye { viewport, .. } = layer.shape
                && viewport.iter().any(|v| v.size.w <= 0 || v.size.h <= 0)
            {
                crate::once!(
                    LOG_INFO,
                    "the eye layer in slot {slot} has an empty viewport and shows nothing there: \
                     {viewport:?}"
                );
            }
            frame.layers.push(Placed {
                layer,
                color,
                depth,
            });
        }
        // Five, because the precision also cuts words, and `false` has five letters.
        crate::changed!(
            "layers",
            "{:.5?}",
            frame
                .layers
                .iter()
                .map(|placed| Placed {
                    layer: placed.layer.without_poses(),
                    ..*placed
                })
                .collect::<Vec<_>>()
        );
        Ok(frame)
    }

    /// Remembers the pictures of both eyes and gives their sizes.
    fn look_up(&mut self, session: &Session, [left, right]: [SwapChain; 2]) -> Result<[Sizei; 2]> {
        let mut size = |handle: SwapChain| {
            if let Some(picture) = self.pictures.get(&handle.addr()) {
                return Ok(picture.size);
            }
            let chains = session.chains.lock().unwrap();
            let chain = chains.get(&handle.addr()).ok_or_else(|| {
                OvrError::new(
                    ERROR_INVALID_PARAMETER,
                    "ovr_EndFrame: a layer uses a texture chain that does not exist",
                )
            })?;
            let picture = chain.picture(handle.addr()).ok_or_else(|| {
                OvrError::new(
                    ERROR_TEXTURE_SWAP_CHAIN_INVALID,
                    "ovr_EndFrame: a layer uses a texture chain that was never committed",
                )
            })?;
            let size = picture.size;
            self.pictures.insert(handle.addr(), picture);
            Ok(size)
        };
        Ok([size(left)?, size(right)?])
    }

    /// One entry per layer.
    fn sources(&self, eye: usize) -> Vec<Source> {
        let picture = |chains: [SwapChain; 2]| &self.pictures[&chains[eye].addr()];
        self.layers
            .iter()
            .map(|Placed { layer, .. }| {
                let color = picture(layer.color);
                let depth = layer.depth.map(picture);
                Source {
                    flat: color.flat.clone(),
                    cube: color.cube.clone(),
                    depth: depth.and_then(|depth| depth.flat.clone()),
                    depth_ms: depth.and_then(|depth| depth.multisampled.clone()),
                    depth_24: depth.and_then(|depth| depth.depth_24.clone()),
                }
            })
            .collect()
    }
}

/// Draws the layers into one picture per eye and ends the frame. An error before `xrEndFrame`
/// leaves the frame open, so the game may end it again.
fn show(
    session: &Session,
    link: &Link,
    time: &FrameTime,
    frame: &Frame,
    offsets: [Posef; 2],
    world_scale: f32,
) -> Result<()> {
    let layers = &frame.layers;
    // A copy, so the game may destroy the mirror during the frame. The mirror keeps its last
    // picture while the player does not see the game.
    let mirror = session.mirror.lock().unwrap().clone();
    let mirror = mirror.filter(|_| session.tracker().is_visible());
    if layers.is_empty() {
        let mut outputs = session.outputs.lock().unwrap();
        let outputs = outputs.as_mut().ok_or_else(display_lost)?;
        // No picture, but a new mirror may still have to be finished.
        outputs.receive(&[])?;
        if let Some(mirror) = &mirror {
            outputs
                .compositor
                .with_state(|painter| painter.clear(&mirror.target(Recti::default())));
        }
        outputs.composed()?;
        end_frame(session, link, time, &[])?;
        show_mirror(outputs, mirror.as_ref());
        return Ok(());
    }
    // A picture that only follows the head stays steady when a frame is late.
    let head_locked = compose::all_head_locked(layers);
    let (space, head) = if head_locked {
        (link.view_space, Posef::IDENTITY)
    } else {
        let location = session.locate(link, link.view_space, time.display);
        let (head, _) = session.memory.lock().unwrap().head.update(&location);
        (session.base_space(link), head.pose)
    };
    let eyes = Eyes {
        head,
        offsets,
        world_scale,
        fov: session.info.desc.default_eye_fov,
        density: session.info.pixels_per_tan,
        max_size: session.info.max_size,
    };

    let mut outputs = session.outputs.lock().unwrap();
    let outputs = outputs.as_mut().ok_or_else(display_lost)?;
    outputs.sweep(&session.xr);
    // Both images come before the game's device is locked, because this may wait.
    let mut acquire = |eye| {
        let view = compose::output_view(layers, eye, &eyes);
        let draws = compose::draws(layers, eye, &view, &eyes);
        crate::changed!(
            format!("picture of eye {eye}"),
            "{:?}, {:.4?}, {} draws",
            view.size,
            view.fov,
            draws.len()
        );
        let needs_depth = compose::depth_test(layers) && draws.len() >= 2;
        let image = outputs.acquire(session, link, eye, view.size, needs_depth)?;
        Ok((view, draws, image, frame.sources(eye)))
    };
    let pictures = [acquire(0)?, acquire(1)?];
    let bring: Vec<Bring> = frame
        .pictures
        .values()
        .filter_map(|picture| picture.bring.clone())
        .collect();
    outputs.receive(&bring)?;

    outputs.compositor.with_state(|painter| {
        for copy in frame.pictures.values().filter_map(|p| p.copy.as_ref()) {
            painter.copy(copy);
        }
        for (view, draws, image, sources) in &pictures {
            let target = Target {
                color: &image.color,
                depth: image.depth.as_ref(),
                part: Recti {
                    pos: Vector2i::default(),
                    size: view.size,
                },
            };
            painter.clear(&target);
            painter.draw(&target, view, draws, sources);
        }
        if let Some(mirror) = &mirror {
            painter.clear(&mirror.target(Recti::default()));
            for (eye, part, view) in compose::mirror_views(mirror.size, mirror.options, &eyes) {
                crate::changed!(
                    format!("mirror of eye {eye}"),
                    "{part:?} shows {:.4?}",
                    view.fov
                );
                let draws = compose::draws(layers, eye, &view, &eyes);
                painter.draw(&mirror.target(part), &view, &draws, &pictures[eye].3);
            }
        }
    });
    outputs.composed()?;
    outputs.release(session, 0)?;
    outputs.release(session, 1)?;
    {
        let mut chains = session.chains.lock().unwrap();
        for (handle, picture) in &frame.pictures {
            if let Some(chain) = chains.get_mut(handle) {
                chain.ring.shown(picture.commits);
            }
        }
    }

    let views = pictures.map(|(view, _, image, _)| sys::CompositionLayerProjectionView {
        ty: sys::CompositionLayerProjectionView::TYPE,
        next: ptr::null(),
        pose: pose_to_xr(view.pose),
        fov: sys::Fovf {
            angle_left: -view.fov.left.atan(),
            angle_right: view.fov.right.atan(),
            angle_up: view.fov.up.atan(),
            angle_down: -view.fov.down.atan(),
        },
        sub_image: sys::SwapchainSubImage {
            swapchain: image.swapchain,
            image_rect: sys::Rect2Di {
                offset: sys::Offset2Di { x: 0, y: 0 },
                extent: sys::Extent2Di {
                    width: view.size.w,
                    height: view.size.h,
                },
            },
            image_array_index: 0,
        },
    });
    let projection = sys::CompositionLayerProjection {
        ty: sys::CompositionLayerProjection::TYPE,
        next: ptr::null(),
        layer_flags: sys::CompositionLayerFlags::EMPTY,
        space,
        view_count: views.len() as u32,
        views: views.as_ptr(),
    };
    end_frame(session, link, time, &[(&raw const projection).cast()])?;
    reached(Stage::Picture);
    show_mirror(outputs, mirror.as_ref());
    Ok(())
}

/// Hands our picture to a mirror texture in another graphics API.
fn show_mirror(outputs: &mut Outputs, mirror: Option<&Mirror>) {
    if let Some(mirror) = mirror {
        // The headset has its picture. Only now, because the runtime works on this context too and
        // must not wait for the picture on the monitor. The frame counts as shown, so an error here
        // must not reach the game. It is in the log.
        let _ = outputs.show_mirror(mirror);
    }
}

fn end_frame(
    session: &Session,
    link: &Link,
    time: &FrameTime,
    layers: &[*const sys::CompositionLayerBaseHeader],
) -> Result<()> {
    session
        .watch(
            session
                .xr
                .end_frame(link.session, time, link.blend_mode, layers),
        )
        // The runtime would refuse a second try too, so the next one ends only our own frame.
        .inspect_err(|_| session.frames.lock().unwrap().detach_begun())
}

/// `ovr_SubmitFrame` and `ovr_SubmitFrame2`: ends the frame, then waits for the next one and
/// begins it. No lock is held between the calls.
///
/// # Safety
///
/// See [`read_list`].
pub unsafe fn submit(
    session: &Session,
    index: i64,
    view_scale: Option<ViewScaleDesc>,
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
    unsafe { end(session, begun.unwrap_or(index), view_scale, layers, count) }?;
    wait(session, index)?;
    let next = session.frames.lock().unwrap().advance();
    begin(session, next)
}
