//! Headset, status, trackers, poses and the render description.
#![cfg(windows)]

use std::ffi::c_void;
use std::slice;
use std::sync::atomic::Ordering;

use oxivr_core::abi::{self, *};
use oxivr_core::optics;
use oxivr_core::tracking::{self, DeviceKind, Location};

use crate::guard::{OvrError, Result, guard, guard_result};
use crate::input::controllers;
use crate::session::{self, Link, find, headset_without_session, need_runtime, requested_minor};
use crate::xr::now;

const TRACKING_CAPS: u32 =
    TRACKING_CAP_ORIENTATION | TRACKING_CAP_MAG_YAW_CORRECTION | TRACKING_CAP_POSITION;

/// The bits that the original keeps in `ovr_SetEnabledCaps`.
const ENABLED_CAPS_MASK: u32 = 0x3400;

fn invalid_parameter(text: &'static str) -> OvrError {
    OvrError::new(ERROR_INVALID_PARAMETER, text)
}

const _: FnGetHmdDesc = ovr_GetHmdDesc;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetHmdDesc(session: abi::Session) -> HmdDesc {
    guard(HmdDesc::default(), || {
        let desc = if session.is_null() {
            headset_without_session()?.desc
        } else {
            find(session)?.info.desc
        };
        crate::changed!(
            "ovr_GetHmdDesc",
            "type {}, {:?}, {:.4} Hz, {:.4?}",
            desc.hmd_type,
            desc.resolution,
            desc.refresh_rate,
            desc.default_eye_fov
        );
        Ok(desc)
    })
}

const _: FnGetSessionStatus = ovr_GetSessionStatus;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetSessionStatus(
    session: abi::Session,
    status: *mut SessionStatus,
) -> OvrResult {
    guard_result(|| {
        if status.is_null() {
            return Err(invalid_parameter(
                "ovr_GetSessionStatus: the output is NULL",
            ));
        }
        let size = match requested_minor() {
            0..17 => 6,
            17..21 => 8,
            _ => size_of::<SessionStatus>(),
        };
        // SAFETY: the struct of the game has this size, and a zero is a valid value.
        unsafe { status.cast::<u8>().write_bytes(0, size) };
        let session = find(session)?;
        session.pump(true);
        session.end_if_stopping();

        // A statement of its own: it locks the tracker itself, and `link` stands above that lock.
        let headset = session.headset_there();
        let filled = session.tracker().status(headset);
        crate::changed!("ovr_GetSessionStatus", "{filled:?}");
        // SAFETY: as above; every field is one byte.
        unsafe {
            status
                .cast::<u8>()
                .copy_from_nonoverlapping((&raw const filled).cast(), size)
        };
        Ok(SUCCESS)
    })
}

const _: FnGetTrackerCount = ovr_GetTrackerCount;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTrackerCount(session: abi::Session) -> u32 {
    guard(0, || find(session).map(|_| 3))
}

const _: FnGetTrackerDesc = ovr_GetTrackerDesc;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTrackerDesc(session: abi::Session, index: u32) -> TrackerDesc {
    guard(TrackerDesc::default(), || {
        find(session).map(|_| tracking::tracker_desc(index))
    })
}

const _: FnGetTrackerPose = ovr_GetTrackerPose;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTrackerPose(session: abi::Session, index: u32) -> TrackerPose {
    guard(TrackerPose::default(), || {
        let session = find(session)?;
        let room = session.with_link(|link| session.room_origin(link));
        let pose = tracking::tracker_pose(index, room.unwrap_or(Posef::IDENTITY));
        Ok(TrackerPose {
            flags: TRACKER_CONNECTED | TRACKER_POSE_TRACKED,
            pose,
            leveled_pose: pose,
        })
    })
}

const _: FnGetTrackingCaps = ovr_GetTrackingCaps;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTrackingCaps(session: abi::Session) -> u32 {
    guard(0, || find(session).map(|_| TRACKING_CAPS))
}

const _: FnConfigureTracking = ovr_ConfigureTracking;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ConfigureTracking(
    session: abi::Session,
    requested: u32,
    required: u32,
) -> OvrResult {
    guard_result(|| {
        crate::changed!(
            "ovr_ConfigureTracking",
            "requested {requested:#x}, required {required:#x}"
        );
        find(session).map(|_| SUCCESS)
    })
}

const _: FnGetEnabledCaps = ovr_GetEnabledCaps;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetEnabledCaps(session: abi::Session) -> u32 {
    guard(0, || {
        Ok(find(session)?.enabled_caps.load(Ordering::Relaxed))
    })
}

const _: FnSetEnabledCaps = ovr_SetEnabledCaps;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetEnabledCaps(session: abi::Session, caps: u32) {
    guard((), || {
        crate::changed!("ovr_SetEnabledCaps", "{caps:#x}");
        find(session)?
            .enabled_caps
            .store(caps & ENABLED_CAPS_MASK, Ordering::Relaxed);
        Ok(())
    })
}

const _: FnGetTrackingOriginType = ovr_GetTrackingOriginType;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTrackingOriginType(session: abi::Session) -> i32 {
    guard(TRACKING_ORIGIN_EYE_LEVEL, || {
        Ok(find(session)?.origin.load(Ordering::Relaxed))
    })
}

const _: FnSetTrackingOriginType = ovr_SetTrackingOriginType;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetTrackingOriginType(
    session: abi::Session,
    origin: i32,
) -> OvrResult {
    guard_result(|| {
        crate::changed!("ovr_SetTrackingOriginType", "{origin}");
        let session = find(session)?;
        if !matches!(
            origin,
            TRACKING_ORIGIN_EYE_LEVEL | TRACKING_ORIGIN_FLOOR_LEVEL
        ) {
            return Err(invalid_parameter(
                "ovr_SetTrackingOriginType: unknown origin",
            ));
        }
        session.origin.store(origin, Ordering::Relaxed);
        Ok(SUCCESS)
    })
}

const _: FnClearShouldRecenterFlag = ovr_ClearShouldRecenterFlag;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_ClearShouldRecenterFlag(session: abi::Session) {
    // Nobody is known to set the flag in the original, so it is never set here.
    guard((), || find(session).map(|_| ()))
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Device {
    Head,
    /// 0 is left, 1 is right.
    Hand(usize),
}

/// The state of a device and its status bits. Every pose that a game gets goes through here.
/// `there` is false for a hand that `Controllers::located` does not report; such a hand is not
/// located.
pub(super) fn pose_state(
    session: &session::Session,
    link: &Link,
    device: Device,
    there: bool,
    seconds: f64,
) -> (PoseStatef, u32) {
    let space = match device {
        Device::Head => link.view_space,
        Device::Hand(hand) => link.hand_spaces[hand],
    };
    let location = if there {
        let location = session.locate(link, space, seconds);
        crate::changed!(
            format!("xrLocateSpace {device:?}"),
            "flags {:#x}",
            location.flags
        );
        location
    } else {
        Location {
            time: seconds,
            ..Default::default()
        }
    };
    let mut memory = session.memory.lock().unwrap();
    match device {
        Device::Head => memory.head.update(&location),
        Device::Hand(hand) => memory.hands[hand].update(&location),
    }
}

fn tracking_state(session: abi::Session, time: f64) -> Result<TrackingState> {
    let session = find(session)?;
    let seconds = tracking::clamp_time(time, now());
    session.with_link(|link| {
        let located = controllers(&session, link).located(&session);
        let (head, status) = pose_state(&session, link, Device::Head, true, seconds);
        let [left, right] = [0, 1]
            .map(|hand| pose_state(&session, link, Device::Hand(hand), located[hand], seconds));
        crate::changed!(
            "ovr_GetTrackingState",
            "head {status:#x}, left {:#x}, right {:#x}",
            left.1,
            right.1
        );
        TrackingState {
            head,
            status,
            hands: [left.0, right.0],
            hand_status: [left.1, right.1],
            calibrated_origin: session.calibrated_origin(),
        }
    })
}

const _: FnGetTrackingState = ovr_GetTrackingState;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTrackingState(
    session: abi::Session,
    time: f64,
    _latency_marker: Bool,
) -> TrackingState {
    guard(tracking::invalid_session_state(), || {
        tracking_state(session, time)
    })
}

const _: FnGetTrackingStateWithSensorData = ovr_GetTrackingStateWithSensorData;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTrackingStateWithSensorData(
    session: abi::Session,
    time: f64,
    _latency_marker: Bool,
    _sensor_data: *mut c_void,
) -> TrackingState {
    guard(tracking::invalid_session_state(), || {
        tracking_state(session, time)
    })
}

const _: FnGetDevicePoses = ovr_GetDevicePoses;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetDevicePoses(
    session: abi::Session,
    types: *const i32,
    count: i32,
    time: f64,
    poses: *mut PoseStatef,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        if poses.is_null() {
            return Err(invalid_parameter("ovr_GetDevicePoses: the output is NULL"));
        }
        if !(1..=7).contains(&count) {
            return Err(invalid_parameter(
                "ovr_GetDevicePoses: the count is not between 1 and 7",
            ));
        }
        if types.is_null() {
            return Err(invalid_parameter(
                "ovr_GetDevicePoses: the type list is NULL",
            ));
        }
        // SAFETY: both lists have `count` entries, which was checked above.
        let (types, poses) = unsafe {
            (
                slice::from_raw_parts(types, count as usize),
                slice::from_raw_parts_mut(poses, count as usize),
            )
        };
        poses.fill(PoseStatef {
            pose: Posef::IDENTITY,
            ..Default::default()
        });
        need_runtime()?;

        let seconds = tracking::clamp_time(time, now());
        // Without input focus the hands of an ordinary game are hidden, not missing.
        let hidden = !session.tracker().has_focus()
            && session.flags & (INIT_FOCUS_AWARE | INIT_INVISIBLE) == 0;
        let result = session.with_link(|link| {
            let (located, connected) = {
                let controllers = controllers(&session, link);
                let connected = controllers.state.hands.map(|hand| hand.connected);
                (controllers.located(&session), connected)
            };
            tracking::device_list_result(types.iter().zip(poses).map(|(&device, pose)| {
                let device = match tracking::device_kind(device) {
                    DeviceKind::Head => Device::Head,
                    DeviceKind::Hand(_) if hidden => return SUCCESS,
                    DeviceKind::Hand(hand) if located[hand] => Device::Hand(hand),
                    DeviceKind::Hand(hand) if connected[hand] => return SUCCESS,
                    DeviceKind::Hand(_) | DeviceKind::Object => return SUCCESS_DEVICE_UNAVAILABLE,
                    DeviceKind::Unknown => return ERROR_INVALID_PARAMETER,
                };
                *pose = pose_state(&session, link, device, true, seconds).0;
                SUCCESS
            }))
        })?;
        crate::changed!(format!("ovr_GetDevicePoses {types:?}"), "{result}");
        if result < 0 {
            return Err(OvrError::new(
                result,
                "ovr_GetDevicePoses: unknown device type",
            ));
        }
        Ok(result)
    })
}

const _: FnGetConnectedControllerTypes = ovr_GetConnectedControllerTypes;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetConnectedControllerTypes(session: abi::Session) -> u32 {
    guard(0, || {
        let session = find(session)?;
        need_runtime()?;
        let types = session.with_link(|link| controllers(&session, link).state.connected())?;
        crate::changed!("ovr_GetConnectedControllerTypes", "{types:#x}");
        Ok(types)
    })
}

const _: FnGetFovTextureSize = ovr_GetFovTextureSize;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetFovTextureSize(
    session: abi::Session,
    eye: i32,
    fov: FovPort,
    scale: f32,
) -> Sizei {
    guard(Sizei::default(), || {
        let pixels_per_tan = find(session)?.info.pixels_per_tan;
        let size = optics::texture_size(pixels_per_tan, fov, scale);
        crate::changed!(
            format!("ovr_GetFovTextureSize {eye}"),
            "{fov:.4?}, scale {scale:.4}: {size:?}"
        );
        Ok(size)
    })
}

fn render_desc(session: abi::Session, eye: i32, fov: FovPort) -> Result<EyeRenderDesc> {
    let session = find(session)?;
    let desc = EyeRenderDesc {
        eye,
        fov,
        viewport: optics::viewport(eye, session.info.recommended),
        pixels_per_tan: session.info.pixels_per_tan,
        // Like in the original, every number except 0 is the right eye.
        hmd_to_eye_pose: session.eye_poses()[usize::from(eye != 0)],
    };
    crate::changed!(format!("ovr_GetRenderDesc {eye}"), "{desc:.4?}");
    Ok(desc)
}

const _: FnGetRenderDesc = ovr_GetRenderDesc;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetRenderDesc(
    session: abi::Session,
    eye: i32,
    fov: FovPort,
) -> EyeRenderDescOld {
    guard(EyeRenderDescOld::default(), || {
        let desc = render_desc(session, eye, fov)?;
        Ok(EyeRenderDescOld {
            eye: desc.eye,
            fov: desc.fov,
            viewport: desc.viewport,
            pixels_per_tan: desc.pixels_per_tan,
            hmd_to_eye_offset: desc.hmd_to_eye_pose.position,
        })
    })
}

const _: FnGetRenderDesc2 = ovr_GetRenderDesc2;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetRenderDesc2(
    session: abi::Session,
    eye: i32,
    fov: FovPort,
) -> EyeRenderDesc {
    guard(EyeRenderDesc::default(), || render_desc(session, eye, fov))
}

const _: FnGetTimeInSeconds = ovr_GetTimeInSeconds;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTimeInSeconds() -> f64 {
    guard(0.0, || Ok(now()))
}
