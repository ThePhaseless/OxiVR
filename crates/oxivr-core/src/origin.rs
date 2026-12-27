//! Maths for moving the tracking origin.

use crate::abi::*;
use crate::compose::{conjugate, transform};
use crate::tracking::rotate;

/// The eyes seen from the joint of the neck, in metres.
const NECK_TO_EYES: Vector3f = Vector3f {
    x: 0.0,
    y: 0.075,
    z: -0.0805,
};

/// A direction closer to the vertical than this, in degrees, has no usable yaw.
const STEEP: f32 = 20.0;

pub fn inverse(pose: Posef) -> Posef {
    let orientation = conjugate(pose.orientation);
    let Vector3f { x, y, z } = rotate(orientation, pose.position);
    Posef {
        orientation,
        position: Vector3f {
            x: -x,
            y: -y,
            z: -z,
        },
    }
}

/// The pose that the eyes have when the head turns about the neck until it is level. `None` when
/// the pose looks within 20 degrees of straight up or down.
pub fn level(pose: Posef) -> Option<Posef> {
    let back = rotate(
        pose.orientation,
        Vector3f {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        },
    );
    if back.y.abs() >= STEEP.to_radians().cos() {
        return None;
    }
    let (y, w) = (back.x.atan2(back.z) / 2.0).sin_cos();
    let orientation = Quatf {
        x: 0.0,
        y,
        z: 0.0,
        w,
    };
    let now = rotate(pose.orientation, NECK_TO_EYES);
    let level = rotate(orientation, NECK_TO_EYES);
    Some(Posef {
        orientation,
        position: Vector3f {
            x: pose.position.x - now.x + level.x,
            y: pose.position.y - now.y + level.y,
            z: pose.position.z - now.z + level.z,
        },
    })
}

/// The origin after a move by `by`, which is given in the origin itself.
pub fn moved(origin: Posef, by: Posef, keep_height: bool) -> Posef {
    let mut new = transform(origin, by);
    if keep_height {
        new.position.y = origin.position.y;
    }
    new
}

/// The old origin seen from the new one. `before` and `after` are the origin in its reference
/// space, and `change` is that reference space after a move, seen from where it was.
pub fn old_in_new(before: Posef, change: Posef, after: Posef) -> Posef {
    transform(inverse(transform(change, after)), before)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(x: f32, y: f32, z: f32) -> Posef {
        Posef {
            orientation: Quatf::IDENTITY,
            position: Vector3f { x, y, z },
        }
    }

    /// First roll about Z, then pitch about X, then yaw about Y, all in degrees.
    fn turned(yaw: f32, pitch: f32, roll: f32, position: Vector3f) -> Posef {
        let half = |degrees: f32| (degrees.to_radians() / 2.0).sin_cos();
        let ((y, yw), (x, xw), (z, zw)) = (half(yaw), half(pitch), half(roll));
        let turn = |x, y, z, w| Posef {
            orientation: Quatf { x, y, z, w },
            ..Posef::IDENTITY
        };
        Posef {
            position,
            ..transform(
                transform(turn(0.0, y, 0.0, yw), turn(x, 0.0, 0.0, xw)),
                turn(0.0, 0.0, z, zw),
            )
        }
    }

    #[track_caller]
    fn assert_near(actual: Posef, expected: Posef) {
        let numbers = |pose: Posef| {
            let (q, p) = (pose.orientation, pose.position);
            // A quaternion and its negative are the same rotation.
            let sign = if q.w < 0.0 { -1.0 } else { 1.0 };
            [
                q.x * sign,
                q.y * sign,
                q.z * sign,
                q.w * sign,
                p.x,
                p.y,
                p.z,
            ]
        };
        let (a, b) = (numbers(actual), numbers(expected));
        assert!(
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.0001),
            "{actual:?} is not {expected:?}"
        );
    }

    #[test]
    fn the_inverse_takes_a_pose_back() {
        let pose = turned(70.0, -20.0, 35.0, at(1.0, 2.0, -3.0).position);
        assert_near(transform(inverse(pose), pose), Posef::IDENTITY);
        assert_near(transform(pose, inverse(pose)), Posef::IDENTITY);
    }

    #[test]
    fn a_level_head_stays_where_it_is() {
        for yaw in [0.0, 40.0, -90.0, 179.0] {
            let head = turned(yaw, 0.0, 0.0, at(0.5, 1.6, -0.7).position);
            assert_near(level(head).unwrap(), head);
        }
    }

    #[test]
    fn a_pitched_head_turns_about_the_neck() {
        let head = |pitch| turned(0.0, pitch, 0.0, Vector3f::default());
        assert_near(level(head(-30.0)).unwrap(), at(0.0, 0.0503, 0.0267));
        assert_near(level(head(30.0)).unwrap(), at(0.0, -0.0302, -0.0483));

        // The same move, along the axes of a turned head.
        let head = turned(90.0, -30.0, 0.0, at(1.0, 1.0, 1.0).position);
        let expected = turned(90.0, 0.0, 0.0, at(1.0267, 1.0503, 1.0).position);
        assert_near(level(head).unwrap(), expected);
    }

    #[test]
    fn roll_disappears() {
        for pitch in [0.0, 40.0] {
            let head = turned(25.0, pitch, 50.0, Vector3f::default());
            let expected = turned(25.0, 0.0, 0.0, Vector3f::default()).orientation;
            let level = level(head).unwrap();
            let position = level.position;
            assert_near(
                level,
                Posef {
                    orientation: expected,
                    position,
                },
            );
        }
    }

    #[test]
    fn a_steep_look_has_no_yaw() {
        for (pitch, accepted) in [(69.0, true), (71.0, false), (90.0, false)] {
            for pitch in [pitch, -pitch] {
                let head = turned(33.0, pitch, 0.0, Vector3f::default());
                assert_eq!(level(head).is_some(), accepted, "{pitch}");
            }
        }
    }

    #[test]
    fn moves_add_up() {
        let by = turned(60.0, 0.0, 0.0, at(1.0, 0.5, 0.0).position);
        let once = moved(Posef::IDENTITY, by, false);
        assert_near(once, by);
        let twice = turned(120.0, 0.0, 0.0, at(1.5, 1.0, -0.8660).position);
        assert_near(moved(once, by, false), twice);
    }

    #[test]
    fn the_floor_keeps_its_height() {
        let by = turned(90.0, 0.0, 0.0, at(1.0, 0.5, 2.0).position);
        let expected = turned(90.0, 0.0, 0.0, at(1.0, 0.2, 2.0).position);
        assert_near(moved(at(0.0, 0.2, 0.0), by, true), expected);
    }

    #[test]
    fn an_old_origin_is_found_from_the_new_one() {
        let after = turned(40.0, 0.0, 0.0, at(1.0, 0.0, 2.0).position);
        assert_near(
            old_in_new(Posef::IDENTITY, Posef::IDENTITY, after),
            inverse(after),
        );

        // The runtime moved its space. The same place, from two old origins.
        let change = turned(90.0, 0.0, 0.0, at(1.0, 0.0, 0.0).position);
        for (before, point) in [(0.0, 1.0), (0.5, 0.5)] {
            let old = old_in_new(at(before, 0.0, 0.0), change, Posef::IDENTITY);
            let seen = transform(old, at(point, 1.5, -2.0)).position;
            assert_near(at(seen.x, seen.y, seen.z), at(2.0, 1.5, 0.0));
        }
    }
}
