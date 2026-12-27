//! The play area and the tracking origin.
#![cfg(windows)]

use std::sync::atomic::Ordering;

use oxivr_core::abi::{self, *};
use oxivr_core::boundary::{Boundary, nearest};

use crate::exports::tracking::{Device, pose_state};
use crate::frame_loop::usable_pose;
use crate::guard::{OvrError, Result, guard_result};
use crate::input::controllers;
use crate::session::{Link, Session, find};
use crate::xr::now;

fn invalid_parameter(text: &'static str) -> OvrError {
    OvrError::new(ERROR_INVALID_PARAMETER, text)
}

/// Both types are the same area: OpenXR knows only one.
fn check_type(boundary: i32) -> Result<()> {
    match boundary {
        BOUNDARY_OUTER | BOUNDARY_PLAY_AREA => Ok(()),
        _ => Err(invalid_parameter("unknown boundary type")),
    }
}

/// Runs `body` with the play area. Without one the answer is `SUCCESS_BOUNDARY_INVALID`.
fn with_boundary(
    session: &Session,
    body: impl FnOnce(&Link, Boundary) -> OvrResult,
) -> Result<OvrResult> {
    session.with_link(|link| match session.boundary(link) {
        Some(boundary) => body(link, boundary),
        None => SUCCESS_BOUNDARY_INVALID,
    })
}

/// The result for the nearest of the asked devices, `None` when none of them can be used. A hand
/// counts only while the player uses it, and like in the original, no device counts while the
/// position of the head is not known.
fn test_devices(
    session: &Session,
    link: &Link,
    boundary: &Boundary,
    asked: i32,
) -> Option<BoundaryTestResult> {
    let (located, active) = {
        let controllers = controllers(session, link);
        (controllers.located(session), controllers.state.active())
    };
    let seconds = now();
    let state = |device| pose_state(session, link, device, true, seconds);
    let (head, status) = state(Device::Head);
    if status & STATUS_POSITION_VALID == 0 {
        return None;
    }
    let head = (asked & TRACKED_DEVICE_HMD != 0).then_some(head);
    let hands = [
        (TRACKED_DEVICE_LTOUCH, CONTROLLER_LTOUCH),
        (TRACKED_DEVICE_RTOUCH, CONTROLLER_RTOUCH),
    ]
    .into_iter()
    .enumerate()
    .filter(|&(hand, (device, controller))| {
        asked & device != 0 && active & controller != 0 && located[hand]
    })
    .map(|(hand, _)| state(Device::Hand(hand)).0);
    nearest(
        head.into_iter()
            .chain(hands)
            .map(|device| boundary.test(device.pose.position)),
    )
}

const _: FnTestBoundary = ovr_TestBoundary;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_TestBoundary(
    session: abi::Session,
    devices: i32,
    boundary: i32,
    result: *mut BoundaryTestResult,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        check_type(boundary)?;
        // SAFETY: see the contract in `exports`.
        let result = unsafe { result.as_mut() }
            .ok_or_else(|| invalid_parameter("ovr_TestBoundary: the output is NULL"))?;
        with_boundary(&session, |link, boundary| {
            match test_devices(&session, link, &boundary, devices) {
                Some(nearest) => {
                    *result = nearest;
                    SUCCESS
                }
                None => SUCCESS_DEVICE_UNAVAILABLE,
            }
        })
    })
}

const _: FnTestBoundaryPoint = ovr_TestBoundaryPoint;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_TestBoundaryPoint(
    session: abi::Session,
    point: *const Vector3f,
    boundary: i32,
    result: *mut BoundaryTestResult,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        check_type(boundary)?;
        // A copy, because the game may use one place for both.
        // SAFETY: see the contract in `exports`.
        let point = unsafe { point.as_ref() }
            .copied()
            .ok_or_else(|| invalid_parameter("ovr_TestBoundaryPoint: the point is NULL"))?;
        // SAFETY: as above.
        let result = unsafe { result.as_mut() }
            .ok_or_else(|| invalid_parameter("ovr_TestBoundaryPoint: the output is NULL"))?;
        with_boundary(&session, |_, boundary| {
            *result = boundary.test(point);
            SUCCESS
        })
    })
}

const _: FnGetBoundaryGeometry = ovr_GetBoundaryGeometry;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetBoundaryGeometry(
    session: abi::Session,
    boundary: i32,
    points: *mut Vector3f,
    count: *mut i32,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        check_type(boundary)?;
        if points.is_null() && count.is_null() {
            return Err(invalid_parameter(
                "ovr_GetBoundaryGeometry: both outputs are NULL",
            ));
        }
        let area = session.with_link(|link| session.boundary(link))?;
        let corners = area.map(|area| area.points());
        // SAFETY: see the contract in `exports`.
        if let Some(count) = unsafe { count.as_mut() } {
            *count = corners.map_or(0, |corners| corners.len() as i32);
        }
        let Some(corners) = corners else {
            return Ok(SUCCESS_BOUNDARY_INVALID);
        };
        if !points.is_null() {
            // SAFETY: the game vouches for the room, whose size it knows from an earlier call.
            unsafe { points.copy_from_nonoverlapping(corners.as_ptr(), corners.len()) };
        }
        Ok(SUCCESS)
    })
}

const _: FnGetBoundaryDimensions = ovr_GetBoundaryDimensions;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetBoundaryDimensions(
    session: abi::Session,
    boundary: i32,
    dimensions: *mut Vector3f,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        check_type(boundary)?;
        // SAFETY: see the contract in `exports`.
        let dimensions = unsafe { dimensions.as_mut() }
            .ok_or_else(|| invalid_parameter("ovr_GetBoundaryDimensions: the output is NULL"))?;
        with_boundary(&session, |_, boundary| {
            *dimensions = boundary.dimensions();
            SUCCESS
        })
    })
}

const _: FnGetBoundaryVisible = ovr_GetBoundaryVisible;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetBoundaryVisible(
    session: abi::Session,
    visible: *mut Bool,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        // SAFETY: see the contract in `exports`.
        let visible = unsafe { visible.as_mut() }
            .ok_or_else(|| invalid_parameter("ovr_GetBoundaryVisible: the output is NULL"))?;
        with_boundary(&session, |link, boundary| {
            const ALL: i32 = TRACKED_DEVICE_HMD | TRACKED_DEVICE_LTOUCH | TRACKED_DEVICE_RTOUCH;
            let is_visible = session.boundary_requested.load(Ordering::Relaxed)
                || test_devices(&session, link, &boundary, ALL)
                    .is_some_and(|nearest| nearest.triggering != 0);
            *visible = is_visible.into();
            SUCCESS
        })
    })
}

const _: FnRequestBoundaryVisible = ovr_RequestBoundaryVisible;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_RequestBoundaryVisible(
    session: abi::Session,
    visible: Bool,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        // OpenXR cannot show the boundary, so only `ovr_GetBoundaryVisible` sees the request.
        session
            .boundary_requested
            .store(visible != 0, Ordering::Relaxed);
        with_boundary(&session, |_, _| SUCCESS)
    })
}

const _: FnSetBoundaryLookAndFeel = ovr_SetBoundaryLookAndFeel;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetBoundaryLookAndFeel(
    session: abi::Session,
    color: *const [f32; 4],
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        if color.is_null() {
            return Err(invalid_parameter(
                "ovr_SetBoundaryLookAndFeel: the input is NULL",
            ));
        }
        with_boundary(&session, |_, _| SUCCESS)
    })
}

const _: FnResetBoundaryLookAndFeel = ovr_ResetBoundaryLookAndFeel;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ResetBoundaryLookAndFeel(session: abi::Session) -> OvrResult {
    guard_result(|| with_boundary(&*find(session)?, |_, _| SUCCESS))
}

const _: FnRecenterTrackingOrigin = ovr_RecenterTrackingOrigin;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_RecenterTrackingOrigin(session: abi::Session) -> OvrResult {
    guard_result(|| {
        if !find(session)?.move_origin(None)? {
            return Err(OvrError::new(
                ERROR_INVALID_HEADSET_ORIENTATION,
                "ovr_RecenterTrackingOrigin: the player looks almost straight up or down",
            ));
        }
        Ok(SUCCESS)
    })
}

const _: FnSpecifyTrackingOrigin = ovr_SpecifyTrackingOrigin;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SpecifyTrackingOrigin(
    session: abi::Session,
    origin: Posef,
) -> OvrResult {
    guard_result(|| {
        if !find(session)?.move_origin(Some(usable_pose(origin)))? {
            return Err(invalid_parameter(
                "ovr_SpecifyTrackingOrigin: the pose looks almost straight up or down",
            ));
        }
        Ok(SUCCESS)
    })
}
