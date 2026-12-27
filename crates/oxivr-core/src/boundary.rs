//! Geometry of the play area.

use crate::abi::*;
use crate::compose::transform;
use crate::origin::inverse;
use crate::tracking::rotate;

/// The walls go from the floor up to here, in metres.
const WALL_HEIGHT: f32 = 2.5;

/// A device this close to a wall, in metres, triggers the boundary.
const TRIGGER_DISTANCE: f32 = 0.25;

/// A rectangular room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boundary {
    /// The room's centre on the floor, in the app's origin.
    pub place: Posef,
    /// Width and depth in metres, both above 0.
    pub size: [f32; 2],
}

impl Boundary {
    /// The corners on the floor, clockwise from above: far left, far right, near right, near left.
    pub fn points(&self) -> [Vector3f; 4] {
        let [x, z] = self.size.map(|side| side / 2.0);
        [(-x, -z), (x, -z), (x, z), (-x, z)].map(|(x, z)| self.in_app(Vector3f { x, y: 0.0, z }))
    }

    /// Width, 0 and depth. They stay the same when the app turns its origin.
    pub fn dimensions(&self) -> Vector3f {
        let [x, z] = self.size;
        Vector3f { x, y: 0.0, z }
    }

    /// The closest point of the walls. The distance is negative outside the room.
    pub fn test(&self, point: Vector3f) -> BoundaryTestResult {
        let at_point = Posef {
            position: point,
            ..Posef::IDENTITY
        };
        let point = transform(inverse(self.place), at_point).position;
        let [half_x, half_z] = self.size.map(|side| side / 2.0);

        // Negative beyond the wall. The smaller one is the nearest wall from inside and the one
        // that is passed further from outside.
        let (gap_x, gap_z) = (half_x - point.x.abs(), half_z - point.z.abs());
        let mut closest = Vector3f {
            x: point.x.clamp(-half_x, half_x),
            y: point.y.clamp(0.0, WALL_HEIGHT),
            z: point.z.clamp(-half_z, half_z),
        };
        let mut normal = Vector3f::default();
        if gap_x < gap_z {
            let side = if point.x > 0.0 { 1.0 } else { -1.0 };
            closest.x = side * half_x;
            normal.x = -side;
        } else {
            let side = if point.z > 0.0 { 1.0 } else { -1.0 };
            closest.z = side * half_z;
            normal.z = -side;
        }

        let (x, y, z) = (
            point.x - closest.x,
            point.y - closest.y,
            point.z - closest.z,
        );
        let length = (x * x + y * y + z * z).sqrt();
        let outside = gap_x.min(gap_z) < 0.0;
        let distance = if outside { -length } else { length };
        BoundaryTestResult {
            triggering: (distance <= TRIGGER_DISTANCE).into(),
            distance,
            point: self.in_app(closest),
            normal: rotate(self.place.orientation, normal),
        }
    }

    /// A point of the room in the app's origin.
    fn in_app(&self, position: Vector3f) -> Vector3f {
        let in_room = Posef {
            position,
            ..Posef::IDENTITY
        };
        transform(self.place, in_room).position
    }
}

/// The result that counts when several devices are asked about.
pub fn nearest(results: impl Iterator<Item = BoundaryTestResult>) -> Option<BoundaryTestResult> {
    results.min_by(|a, b| a.distance.total_cmp(&b.distance))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Boundary = Boundary {
        place: Posef::IDENTITY,
        size: [3.0, 2.5],
    };

    const fn vec3(x: f32, y: f32, z: f32) -> Vector3f {
        Vector3f { x, y, z }
    }

    /// Turned by 90 degrees to the left, with its centre at (1, -1.5, 2).
    fn moved_room() -> Boundary {
        let half = std::f32::consts::FRAC_1_SQRT_2;
        Boundary {
            place: Posef {
                orientation: Quatf {
                    y: half,
                    w: half,
                    ..Default::default()
                },
                position: vec3(1.0, -1.5, 2.0),
            },
            ..ROOM
        }
    }

    #[track_caller]
    fn assert_near(actual: Vector3f, expected: Vector3f) {
        let near = |a: f32, b: f32| (a - b).abs() < 0.0001;
        assert!(
            near(actual.x, expected.x) && near(actual.y, expected.y) && near(actual.z, expected.z),
            "{actual:?} is not {expected:?}"
        );
    }

    #[track_caller]
    fn assert_result(
        actual: BoundaryTestResult,
        distance: f32,
        point: Vector3f,
        normal: Vector3f,
        triggering: Bool,
    ) {
        assert!((actual.distance - distance).abs() < 0.001, "{actual:?}");
        assert_near(actual.point, point);
        assert_near(actual.normal, normal);
        assert_eq!(actual.triggering, triggering, "{actual:?}");
    }

    #[test]
    fn corners_go_clockwise_from_far_left() {
        let corners = [(-1.5, -1.25), (1.5, -1.25), (1.5, 1.25), (-1.5, 1.25)];
        for (point, (x, z)) in ROOM.points().into_iter().zip(corners) {
            assert_near(point, vec3(x, 0.0, z));
        }
        let corners = [(-0.25, 3.5), (-0.25, 0.5), (2.25, 0.5), (2.25, 3.5)];
        for (point, (x, z)) in moved_room().points().into_iter().zip(corners) {
            assert_near(point, vec3(x, -1.5, z));
        }
    }

    #[test]
    fn dimensions_do_not_turn() {
        assert_eq!(ROOM.dimensions(), vec3(3.0, 0.0, 2.5));
        assert_eq!(moved_room().dimensions(), vec3(3.0, 0.0, 2.5));
    }

    #[test]
    fn distance_is_positive_inside_and_negative_outside() {
        assert_result(
            ROOM.test(vec3(0.0, 1.0, 0.0)),
            1.25,
            vec3(0.0, 1.0, -1.25),
            vec3(0.0, 0.0, 1.0),
            0,
        );
        assert_result(
            ROOM.test(vec3(2.0, 1.0, 0.0)),
            -0.5,
            vec3(1.5, 1.0, 0.0),
            vec3(-1.0, 0.0, 0.0),
            1,
        );
        // Outside a corner, the wall that is passed further gives the normal.
        assert_result(
            ROOM.test(vec3(-1.8, 1.0, 1.65)),
            -0.5,
            vec3(-1.5, 1.0, 1.25),
            vec3(0.0, 0.0, -1.0),
            1,
        );
    }

    #[test]
    fn walls_end_at_the_floor_and_at_their_top() {
        let normal = vec3(0.0, 0.0, 1.0);
        let above = ROOM.test(vec3(0.0, 3.0, 0.0));
        assert_result(above, 1.346, vec3(0.0, 2.5, -1.25), normal, 0);
        let below = ROOM.test(vec3(0.0, -0.5, 0.0));
        assert_result(below, 1.346, vec3(0.0, 0.0, -1.25), normal, 0);
    }

    #[test]
    fn a_quarter_of_a_metre_triggers() {
        assert_eq!(ROOM.test(vec3(1.25, 1.0, 0.0)).triggering, 1);
        assert_eq!(ROOM.test(vec3(1.24, 1.0, 0.0)).triggering, 0);
    }

    #[test]
    fn a_moved_room_answers_in_the_apps_origin() {
        // The far wall of the room is now to the left.
        assert_result(
            moved_room().test(vec3(-0.05, 0.0, 2.0)),
            0.2,
            vec3(-0.25, 0.0, 2.0),
            vec3(1.0, 0.0, 0.0),
            1,
        );
        // The walls end 2.5 m above the floor of the room, not of the app.
        assert_near(
            moved_room().test(vec3(0.0, 1.5, 2.0)).point,
            vec3(-0.25, 1.0, 2.0),
        );
    }

    #[test]
    fn the_smallest_distance_wins() {
        let result = |distance| BoundaryTestResult {
            distance,
            ..Default::default()
        };
        let of = |all: &[f32]| nearest(all.iter().copied().map(result)).map(|r| r.distance);
        assert_eq!(of(&[0.5, 0.2, 0.9]), Some(0.2));
        assert_eq!(of(&[0.1, -0.3, -0.2]), Some(-0.3));
        assert_eq!(of(&[]), None);
    }
}
