//! Rules for poses, velocities, tracked devices and the artificial trackers.

use std::f32::consts::{FRAC_PI_4, PI};

use crate::abi::{self, OvrResult, PoseStatef, Posef, Quatf, TrackerDesc, TrackingState, Vector3f};
use crate::compose::transform;

/// How far ahead a game may ask for a pose, in seconds.
const MAX_PREDICTION: f64 = 0.25;

// `XrSpaceLocationFlags`
const XR_ORIENTATION_VALID: u64 = 1;
const XR_POSITION_VALID: u64 = 2;
const XR_ORIENTATION_TRACKED: u64 = 4;
const XR_POSITION_TRACKED: u64 = 8;

// `XrSpaceVelocityFlags`
const XR_LINEAR_VELOCITY_VALID: u64 = 1;
const XR_ANGULAR_VELOCITY_VALID: u64 = 2;

/// The answer of `xrLocateSpace`: everything is along the axes of the base space.
/// A device that is not there has the default value, which has no flags.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Location {
    /// `XrSpaceLocationFlags`
    pub flags: u64,
    pub pose: Posef,
    /// `XrSpaceVelocityFlags`
    pub velocity_flags: u64,
    pub linear_velocity: Vector3f,
    pub angular_velocity: Vector3f,
    /// LibOVR seconds
    pub time: f64,
}

/// The time to ask the runtime for. The past, 0 and "not a number" mean now.
pub fn clamp_time(abs: f64, now: f64) -> f64 {
    if abs > now {
        abs.min(now + MAX_PREDICTION)
    } else {
        now
    }
}

/// `XrSpaceLocationFlags` as LibOVR status bits.
pub fn status(flags: u64) -> u32 {
    [
        (XR_ORIENTATION_VALID, abi::STATUS_ORIENTATION_VALID),
        (XR_POSITION_VALID, abi::STATUS_POSITION_VALID),
        (XR_ORIENTATION_TRACKED, abi::STATUS_ORIENTATION_TRACKED),
        (XR_POSITION_TRACKED, abi::STATUS_POSITION_TRACKED),
    ]
    .into_iter()
    .filter(|(xr, _)| flags & xr != 0)
    .fold(0, |bits, (_, ovr)| bits | ovr)
}

/// Turns a vector by a unit quaternion.
pub fn rotate(q: Quatf, v: Vector3f) -> Vector3f {
    let cross = |v: Vector3f| Vector3f {
        x: q.y * v.z - q.z * v.y,
        y: q.z * v.x - q.x * v.z,
        z: q.x * v.y - q.y * v.x,
    };
    let once = cross(v);
    let twice = cross(once);
    Vector3f {
        x: v.x + 2.0 * (q.w * once.x + twice.x),
        y: v.y + 2.0 * (q.w * once.y + twice.y),
        z: v.z + 2.0 * (q.w * once.z + twice.z),
    }
}

/// OpenXR gives the angular velocity along the axes of the base space, LibOVR along the axes
/// of the device itself. The linear velocity has the axes of the base space in both.
pub fn body_angular_velocity(orientation: Quatf, omega_in_base: Vector3f) -> Vector3f {
    let inverse = Quatf {
        x: -orientation.x,
        y: -orientation.y,
        z: -orientation.z,
        w: orientation.w,
    };
    rotate(inverse, omega_in_base)
}

/// The last valid orientation and the last valid position of one device.
#[derive(Clone, Copy, Debug)]
struct LastPose(Posef);

impl Default for LastPose {
    fn default() -> Self {
        Self(Posef::IDENTITY)
    }
}

impl LastPose {
    /// OpenXR leaves a value without its valid flag undefined, so the last valid one stays.
    fn update(&mut self, location: &Location) -> PoseStatef {
        let has_orientation = location.flags & XR_ORIENTATION_VALID != 0;
        let has_position = location.flags & XR_POSITION_VALID != 0;
        if has_orientation {
            self.0.orientation = location.pose.orientation;
        }
        if has_position {
            self.0.position = location.pose.position;
        }

        let mut state = PoseStatef {
            pose: self.0,
            time: location.time,
            ..Default::default()
        };
        if has_position && location.velocity_flags & XR_LINEAR_VELOCITY_VALID != 0 {
            state.linear_velocity = location.linear_velocity;
        }
        if has_orientation && location.velocity_flags & XR_ANGULAR_VELOCITY_VALID != 0 {
            state.angular_velocity =
                body_angular_velocity(self.0.orientation, location.angular_velocity);
        }
        state
    }

    /// The origin was replaced. `old_origin` is the old one, seen from the new one.
    fn rebase(&mut self, old_origin: Posef) {
        self.0 = transform(old_origin, self.0);
    }
}

/// A hand whose position is lost stays where it was and goes on turning. A hand that is lost
/// completely, or is not there, has the identity pose.
#[derive(Clone, Copy, Debug, Default)]
pub struct HandMemory(LastPose);

impl HandMemory {
    /// The state for the game and its status bits.
    pub fn update(&mut self, location: &Location) -> (PoseStatef, u32) {
        let mut state = self.0.update(location);
        if location.flags & (XR_ORIENTATION_VALID | XR_POSITION_VALID) == 0 {
            state.pose = Posef::IDENTITY;
        }
        (state, status(location.flags))
    }

    /// The origin was replaced. `old_origin` is the old one, seen from the new one.
    pub fn rebase(&mut self, old_origin: Posef) {
        self.0.rebase(old_origin);
    }
}

/// A head that is lost keeps its last pose, with status 0. What the original does is unknown.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeadMemory(LastPose);

impl HeadMemory {
    /// The state for the game and its status bits.
    pub fn update(&mut self, location: &Location) -> (PoseStatef, u32) {
        (self.0.update(location), status(location.flags))
    }

    /// The origin was replaced. `old_origin` is the old one, seen from the new one.
    pub fn rebase(&mut self, old_origin: Posef) {
        self.0.rebase(old_origin);
    }
}

/// A move of the LOCAL or STAGE space that the runtime announced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpaceChange {
    /// `XrTime`
    pub time: i64,
    /// The new space seen from the old one. `None` when the runtime does not know it.
    pub pose: Option<Posef>,
}

/// Takes the moves of LOCAL and STAGE out once `now` has reached the time of the one of LOCAL. A
/// move of STAGE counts only when it has the same time, else STAGE did not move.
pub fn take_change(
    [local, stage]: &mut [Option<SpaceChange>; 2],
    now: i64,
) -> Option<[Option<Posef>; 2]> {
    let local = local.take_if(|change| change.time <= now)?;
    let stage = stage.take().filter(|change| change.time == local.time);
    Some([
        local.pose,
        stage.map_or(Some(Posef::IDENTITY), |change| change.pose),
    ])
}

/// What `ovr_GetTrackingState` returns for a bad session: zero, except that the head has a
/// valid rotation.
pub fn invalid_session_state() -> TrackingState {
    let mut state = TrackingState::default();
    state.head.pose = Posef::IDENTITY;
    state
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Head,
    /// 0 is left, 1 is right.
    Hand(usize),
    Object,
    Unknown,
}

/// `ovrTrackedDeviceType`, one device at a time.
pub fn device_kind(device_type: i32) -> DeviceKind {
    match device_type {
        abi::TRACKED_DEVICE_HMD => DeviceKind::Head,
        abi::TRACKED_DEVICE_LTOUCH => DeviceKind::Hand(0),
        abi::TRACKED_DEVICE_RTOUCH => DeviceKind::Hand(1),
        abi::TRACKED_DEVICE_OBJECT0
        | abi::TRACKED_DEVICE_OBJECT1
        | abi::TRACKED_DEVICE_OBJECT2
        | abi::TRACKED_DEVICE_OBJECT3 => DeviceKind::Object,
        _ => DeviceKind::Unknown,
    }
}

/// One result for a list of devices: the last error, else the first success code that is not
/// 0, else 0.
pub fn device_list_result(results: impl Iterator<Item = OvrResult>) -> OvrResult {
    results.fold(abi::SUCCESS, |so_far, result| {
        if result < 0 || so_far == abi::SUCCESS {
            result
        } else {
            so_far
        }
    })
}

/// The original places artificial trackers around the player of a CV1 and ignores real ones. They
/// stand still in the room, so they get another pose when the tracking origin moves. `room` is the
/// LOCAL space seen from that origin.
pub fn tracker_pose(index: u32, room: Posef) -> Posef {
    let (yaw, x, z) = match index {
        0 => (FRAC_PI_4, -1.0, -1.0),
        1 => (-FRAC_PI_4, 1.0, -1.0),
        _ => (0.75 * PI, -1.0, 1.0),
    };
    let (y, w) = (yaw / 2.0).sin_cos();
    let fixed = Posef {
        orientation: Quatf {
            x: 0.0,
            y,
            z: 0.0,
            w,
        },
        position: Vector3f { x, y: 0.0, z },
    };
    transform(room, fixed)
}

/// All zero from index 4 on.
pub fn tracker_desc(index: u32) -> TrackerDesc {
    if index >= 4 {
        return TrackerDesc::default();
    }
    TrackerDesc {
        h_fov: 1.7453293,
        v_fov: 1.2217306,
        near: 0.4,
        far: 2.5,
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    const ALL_VALID: u64 = 0b1111;
    const ALL_STATUS: u32 = 0b1111;

    const fn vec3(x: f32, y: f32, z: f32) -> Vector3f {
        Vector3f { x, y, z }
    }

    #[track_caller]
    fn assert_near(actual: Vector3f, expected: Vector3f) {
        let near = |a: f32, b: f32| (a - b).abs() < 0.0001;
        assert!(
            near(actual.x, expected.x) && near(actual.y, expected.y) && near(actual.z, expected.z),
            "{actual:?} is not {expected:?}"
        );
    }

    /// First pitch about X, then yaw about Y, both in degrees.
    fn yaw_pitch(yaw: f32, pitch: f32) -> Quatf {
        let (sy, cy) = (yaw.to_radians() / 2.0).sin_cos();
        let (sp, cp) = (pitch.to_radians() / 2.0).sin_cos();
        Quatf {
            x: cy * sp,
            y: sy * cp,
            z: -sy * sp,
            w: cy * cp,
        }
    }

    fn moving(position: Vector3f) -> Location {
        Location {
            flags: ALL_VALID,
            pose: Posef {
                orientation: yaw_pitch(0.0, 30.0),
                position,
            },
            velocity_flags: 0b11,
            linear_velocity: vec3(0.0, 0.0, -1.0),
            angular_velocity: vec3(0.0, FRAC_PI_2, 0.0),
            time: 5.0,
        }
    }

    fn at_rest(pose: Posef, time: f64) -> PoseStatef {
        PoseStatef {
            pose,
            time,
            ..Default::default()
        }
    }

    #[test]
    fn time_is_kept_between_now_and_a_quarter_second() {
        assert_eq!(clamp_time(10.1, 10.0), 10.1);
        assert_eq!(clamp_time(10.25, 10.0), 10.25);
        assert_eq!(clamp_time(20.0, 10.0), 10.25);
        assert_eq!(clamp_time(f64::INFINITY, 10.0), 10.25);
        for past in [0.0, 9.9, -1.0, f64::NAN, f64::NEG_INFINITY] {
            assert_eq!(clamp_time(past, 10.0), 10.0, "{past}");
        }
    }

    #[test]
    fn status_bits() {
        assert_eq!(status(0), 0);
        assert_eq!(status(0b0001), abi::STATUS_ORIENTATION_VALID);
        assert_eq!(status(0b0010), abi::STATUS_POSITION_VALID);
        assert_eq!(status(0b0100), abi::STATUS_ORIENTATION_TRACKED);
        assert_eq!(status(0b1000), abi::STATUS_POSITION_TRACKED);
        assert_eq!(status(ALL_VALID), ALL_STATUS);
    }

    #[test]
    fn angular_velocity_is_along_the_axes_of_the_device() {
        let turn = vec3(0.0, FRAC_PI_2, 0.0);
        assert_eq!(body_angular_velocity(Quatf::IDENTITY, turn), turn);
        for yaw in [0.0, 70.0, -120.0] {
            assert_near(
                body_angular_velocity(yaw_pitch(yaw, 30.0), turn),
                vec3(0.0, 1.3603, -FRAC_PI_4),
            );
        }
    }

    #[test]
    fn linear_velocity_stays_along_the_axes_of_the_origin() {
        let location = moving(vec3(1.0, 2.0, 3.0));
        let (hand, _) = HandMemory::default().update(&location);
        let (head, _) = HeadMemory::default().update(&location);
        assert_eq!(hand, head);
        assert_eq!(hand.pose, location.pose);
        assert_eq!(hand.linear_velocity, vec3(0.0, 0.0, -1.0));
        assert_near(hand.angular_velocity, vec3(0.0, 1.3603, -FRAC_PI_4));
        assert_eq!(hand.angular_acceleration, Vector3f::default());
        assert_eq!(hand.linear_acceleration, Vector3f::default());
        assert_eq!(hand.time, 5.0);
    }

    #[test]
    fn velocity_without_its_flag_is_zero() {
        let update = |velocity_flags| {
            let location = Location {
                velocity_flags,
                ..moving(Vector3f::default())
            };
            HandMemory::default().update(&location).0
        };
        assert_eq!(update(0).linear_velocity, Vector3f::default());
        assert_eq!(update(0).angular_velocity, Vector3f::default());
        assert_eq!(update(0b01).linear_velocity, vec3(0.0, 0.0, -1.0));
        assert_eq!(update(0b01).angular_velocity, Vector3f::default());
        assert_eq!(update(0b10).linear_velocity, Vector3f::default());
        assert_near(update(0b10).angular_velocity, vec3(0.0, 1.3603, -FRAC_PI_4));
    }

    #[test]
    fn hand_keeps_its_position_while_the_orientation_goes_on() {
        let mut hand = HandMemory::default();
        hand.update(&moving(vec3(1.0, 2.0, 3.0)));

        let orientation = yaw_pitch(40.0, 0.0);
        let (state, status) = hand.update(&Location {
            flags: 0b0101,
            pose: Posef {
                orientation,
                position: vec3(9.0, 9.0, 9.0),
            },
            velocity_flags: 0,
            ..moving(Vector3f::default())
        });
        assert_eq!(state.pose.orientation, orientation);
        assert_eq!(state.pose.position, vec3(1.0, 2.0, 3.0));
        assert_eq!(
            status,
            abi::STATUS_ORIENTATION_VALID | abi::STATUS_ORIENTATION_TRACKED
        );
    }

    #[test]
    fn hand_goes_away_and_comes_back() {
        let mut hand = HandMemory::default();
        hand.update(&moving(vec3(1.0, 2.0, 3.0)));

        let gone = Location {
            time: 6.0,
            ..Default::default()
        };
        assert_eq!(hand.update(&gone), (at_rest(Posef::IDENTITY, 6.0), 0));

        let back = moving(vec3(4.0, 5.0, 6.0));
        let (state, status) = hand.update(&back);
        assert_eq!(state.pose, back.pose);
        assert_eq!(state.linear_velocity, back.linear_velocity);
        assert_eq!(status, ALL_STATUS);
    }

    #[test]
    fn one_hand_does_not_change_the_other() {
        let mut hands = [HandMemory::default(); 2];
        let location = moving(vec3(1.0, 2.0, 3.0));
        let (left, left_status) = hands[0].update(&location);
        let (right, right_status) = hands[1].update(&Location::default());
        assert_eq!((left.pose, left_status), (location.pose, ALL_STATUS));
        assert_eq!((right.pose, right_status), (Posef::IDENTITY, 0));
    }

    #[test]
    fn lost_head_keeps_its_last_pose() {
        let mut head = HeadMemory::default();
        let lost = Location {
            time: 6.0,
            ..Default::default()
        };
        assert_eq!(head.update(&lost), (at_rest(Posef::IDENTITY, 6.0), 0));

        let seen = moving(vec3(1.0, 2.0, 3.0));
        head.update(&seen);
        assert_eq!(head.update(&lost), (at_rest(seen.pose, 6.0), 0));
    }

    #[test]
    fn held_poses_move_with_the_origin() {
        let old_origin = Posef {
            orientation: yaw_pitch(90.0, 0.0),
            position: vec3(1.0, 0.0, 0.0),
        };
        let seen = Location {
            pose: Posef {
                position: vec3(1.0, 1.5, -2.0),
                ..Posef::IDENTITY
            },
            ..moving(Vector3f::default())
        };
        let lost = Location::default();
        let turned = Location {
            flags: 0b0101,
            pose: Posef {
                orientation: yaw_pitch(40.0, 0.0),
                position: vec3(9.0, 9.0, 9.0),
            },
            ..Default::default()
        };
        let moved = vec3(-1.0, 1.5, -1.0);

        let mut head = HeadMemory::default();
        head.update(&seen);
        head.rebase(old_origin);
        let pose = head.update(&lost).0.pose;
        assert_near(pose.position, moved);
        assert_eq!(pose.orientation, old_origin.orientation);
        let pose = head.update(&turned).0.pose;
        assert_near(pose.position, moved);
        assert_eq!(pose.orientation, turned.pose.orientation);

        let mut hand = HandMemory::default();
        hand.update(&seen);
        hand.rebase(old_origin);
        assert_eq!(hand.update(&lost).0.pose, Posef::IDENTITY);
        assert_near(hand.update(&turned).0.pose.position, moved);
    }

    #[test]
    fn a_move_of_the_spaces_waits_for_its_time() {
        let pose = |x| {
            Some(Posef {
                position: vec3(x, 0.0, 0.0),
                ..Posef::IDENTITY
            })
        };
        let change = |time, pose| Some(SpaceChange { time, pose });
        let stays = Some(Posef::IDENTITY);

        let mut announced = [change(10, pose(1.0)), change(10, pose(2.0))];
        assert_eq!(take_change(&mut announced, 9), None);
        assert_eq!(
            take_change(&mut announced, 10),
            Some([pose(1.0), pose(2.0)])
        );
        assert_eq!(announced, [None, None]);
        assert_eq!(take_change(&mut announced, 11), None);

        // Without a stage, with one from another time, and with unknown moves.
        for (local, stage, expected) in [
            (pose(1.0), None, [pose(1.0), stays]),
            (pose(1.0), change(8, pose(2.0)), [pose(1.0), stays]),
            (None, change(10, None), [None, None]),
        ] {
            let mut announced = [change(10, local), stage];
            assert_eq!(take_change(&mut announced, 12), Some(expected));
            assert_eq!(announced, [None, None]);
        }

        let mut stage_only = [None, change(10, pose(2.0))];
        assert_eq!(take_change(&mut stage_only, 12), None);
    }

    #[test]
    fn state_of_an_invalid_session() {
        let mut state = invalid_session_state();
        assert_eq!(state.head.pose.orientation.w, 1.0);
        state.head.pose.orientation.w = 0.0;
        assert_eq!(state, TrackingState::default());
    }

    #[test]
    fn device_kinds() {
        assert_eq!(device_kind(1), DeviceKind::Head);
        assert_eq!(device_kind(2), DeviceKind::Hand(0));
        assert_eq!(device_kind(4), DeviceKind::Hand(1));
        for object in [0x10, 0x20, 0x40, 0x80] {
            assert_eq!(device_kind(object), DeviceKind::Object);
        }
        for unknown in [0, 3, 6, 8, 0x30, 0x100, -1, i32::MIN] {
            assert_eq!(device_kind(unknown), DeviceKind::Unknown);
        }
    }

    #[test]
    fn device_list_results() {
        for (results, expected) in [
            (&[][..], 0),
            (&[0, 0], 0),
            (&[0, 1002], 1002),
            (&[1002, 0], 1002),
            (&[1001, 1002], 1001),
            (&[1002, -1005], -1005),
            (&[-1005, 1002], -1005),
            (&[-1005, 0], -1005),
            (&[-1005, -1006], -1006),
        ] {
            let actual = device_list_result(results.iter().copied());
            assert_eq!(actual, expected, "{results:?}");
        }
    }

    #[test]
    fn tracker_poses_depend_on_the_index() {
        for (index, position, y, w) in [
            (0, vec3(-1.0, 0.0, -1.0), 0.382683, 0.923880),
            (1, vec3(1.0, 0.0, -1.0), -0.382683, 0.923880),
            (2, vec3(-1.0, 0.0, 1.0), 0.923880, 0.382683),
            (u32::MAX, vec3(-1.0, 0.0, 1.0), 0.923880, 0.382683),
        ] {
            let pose = tracker_pose(index, Posef::IDENTITY);
            assert_eq!(pose.position, position);
            let q = pose.orientation;
            assert_near(vec3(q.x, q.y, q.z), vec3(0.0, y, 0.0));
            assert!((q.w - w).abs() < 0.0001);
        }
    }

    #[test]
    fn trackers_stand_still_in_the_room() {
        // A quarter turn to the left, and 1.5 m up.
        let room = Posef {
            orientation: yaw_pitch(90.0, 0.0),
            position: vec3(2.0, 1.5, 0.0),
        };
        for (index, position, yaw) in [
            (0, vec3(1.0, 1.5, 1.0), 135.0),
            (1, vec3(1.0, 1.5, -1.0), 45.0),
            (2, vec3(3.0, 1.5, 1.0), 225.0),
        ] {
            let pose = tracker_pose(index, room);
            assert_near(pose.position, position);
            let ahead = vec3(0.0, 0.0, -1.0);
            assert_near(
                rotate(pose.orientation, ahead),
                rotate(yaw_pitch(yaw, 0.0), ahead),
            );
        }
    }

    #[test]
    fn tracker_descriptions() {
        for index in 0..4 {
            let desc = tracker_desc(index);
            assert_eq!((desc.h_fov, desc.v_fov), (1.7453293, 1.2217306));
            assert_eq!((desc.near, desc.far), (0.4, 2.5));
        }
        assert_eq!(tracker_desc(4), TrackerDesc::default());
        assert_eq!(tracker_desc(u32::MAX), TrackerDesc::default());
    }
}
