//! Frames and their statistics.
#![cfg(windows)]

use oxivr_core::abi::*;

use crate::frame_loop;
use crate::guard::{OvrError, guard, guard_result};
use crate::session::{find, requested_minor};
use crate::xr::now;

const _: FnWaitToBeginFrame = ovr_WaitToBeginFrame;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_WaitToBeginFrame(session: Session, frame_index: i64) -> OvrResult {
    guard_result(|| frame_loop::wait(&*find(session)?, frame_index).map(|()| SUCCESS))
}

const _: FnBeginFrame = ovr_BeginFrame;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_BeginFrame(session: Session, frame_index: i64) -> OvrResult {
    guard_result(|| frame_loop::begin(&*find(session)?, frame_index).map(|()| SUCCESS))
}

const _: FnEndFrame = ovr_EndFrame;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_EndFrame(
    session: Session,
    frame_index: i64,
    view_scale: *const ViewScaleDesc,
    layers: *const *const LayerHeader,
    layer_count: u32,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        unsafe {
            let view_scale = view_scale.as_ref().copied();
            frame_loop::end(
                &*find(session)?,
                frame_index,
                view_scale,
                layers,
                layer_count,
            )
        }
        .map(|()| SUCCESS)
    })
}

const _: FnSubmitFrame = ovr_SubmitFrame;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SubmitFrame(
    session: Session,
    frame_index: i64,
    view_scale: *const ViewScaleDescOld,
    layers: *const *const LayerHeader,
    layer_count: u32,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        unsafe {
            let view_scale = view_scale.as_ref().map(|old| ViewScaleDesc {
                poses: old.offsets.map(|position| Posef {
                    position,
                    ..Posef::IDENTITY
                }),
                scale: old.scale,
            });
            frame_loop::submit(
                &*find(session)?,
                frame_index,
                view_scale,
                layers,
                layer_count,
            )
        }
        .map(|()| SUCCESS)
    })
}

const _: FnSubmitFrame2 = ovr_SubmitFrame2;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SubmitFrame2(
    session: Session,
    frame_index: i64,
    view_scale: *const ViewScaleDesc,
    layers: *const *const LayerHeader,
    layer_count: u32,
) -> OvrResult {
    guard_result(|| {
        // SAFETY: see the contract in `exports`.
        unsafe {
            let view_scale = view_scale.as_ref().copied();
            frame_loop::submit(
                &*find(session)?,
                frame_index,
                view_scale,
                layers,
                layer_count,
            )
        }
        .map(|()| SUCCESS)
    })
}

const _: FnGetPredictedDisplayTime = ovr_GetPredictedDisplayTime;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetPredictedDisplayTime(session: Session, frame_index: i64) -> f64 {
    guard(0.0, || {
        let session = find(session)?;
        let mut frames = session.frames.lock().unwrap();
        Ok(frames.predicted(frame_index, now()))
    })
}

const _: FnGetPerfStats = ovr_GetPerfStats;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetPerfStats(session: Session, stats: *mut PerfStats) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        if stats.is_null() {
            return Err(OvrError::new(
                ERROR_INVALID_PARAMETER,
                "ovr_GetPerfStats: the output is NULL",
            ));
        }
        let visible = session.tracker().is_visible();
        let pid = if visible { std::process::id() } else { 0 };
        let (bytes, length) = session
            .stats
            .lock()
            .unwrap()
            .drain(pid)
            .encode(requested_minor());
        // SAFETY: the struct of the game has this size.
        unsafe {
            stats
                .cast::<u8>()
                .copy_from_nonoverlapping(bytes.as_ptr(), length)
        };
        Ok(SUCCESS)
    })
}

const _: FnResetPerfStats = ovr_ResetPerfStats;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ResetPerfStats(session: Session) -> OvrResult {
    guard_result(|| {
        find(session)?.stats.lock().unwrap().reset();
        Ok(SUCCESS)
    })
}
