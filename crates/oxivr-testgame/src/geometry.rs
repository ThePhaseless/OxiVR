//! The rooms as coloured triangles in clip space, so that every graphics API only passes them on.

use oxivr_core::abi::{Posef, Vector3f};

use crate::math::{self, Matrix};

/// A corner in Direct3D's clip space (y up, depth 0 to 1) and its linear colour.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub place: [f32; 4],
    pub color: [f32; 4],
}

/// A box, or a floor with lines.
pub struct Object {
    pub place: Posef,
    pub half_size: [f32; 3],
    pub color: [f32; 3],
    /// Half the size of the floor in metres; 0 for a box without lines.
    pub grid: f32,
}

/// 20 x 20 m with a line at every metre.
pub const FLOOR: Object = Object {
    place: Posef::IDENTITY,
    half_size: [10.0, 0.0, 10.0],
    color: [0.3, 0.5, 0.7],
    grid: 10.0,
};

/// Half the width of a line of the floor in metres.
const HALF_LINE: f32 = 0.01;

/// Two triangles for each face of the objects that the eye can see.
pub fn vertices(projection: Matrix, eye: Posef, objects: &[Object]) -> Vec<Vertex> {
    let mut vertices = Vec::new();
    let mut face = |corners: [[f32; 4]; 4], [r, g, b]: [f32; 3]| {
        let color = [r, g, b, 1.0];
        vertices.extend([0, 1, 2, 2, 1, 3].map(|i| Vertex {
            place: corners[i],
            color,
        }));
    };
    let eye_from_room = math::invert(eye);
    for object in objects {
        let [x, y, z] = object.half_size;
        let place = math::compose(eye_from_room, object.place);
        let from_object = math::product(projection, math::matrix(place, Vector3f { x, y, z }));
        // From -1 to 1 along each axis of the object.
        let corner =
            |[x, y, z]: [f32; 3]| from_object.map(|[a, b, c, d]| a * x + b * y + c * z + d);
        // The eye in the axes of the object, in metres.
        let eye = math::invert(place).position;

        if object.grid > 0.0 {
            if eye.y > 0.0 {
                floor(object, corner, &mut face);
            }
            continue;
        }
        for (axis, eye) in [eye.x, eye.y, eye.z].into_iter().enumerate() {
            for side in [-1.0, 1.0] {
                if side * eye <= object.half_size[axis] {
                    continue;
                }
                let corners = [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]].map(|[u, v]| {
                    let mut place = [side; 3];
                    place[(axis + 1) % 3] = u;
                    place[(axis + 2) % 3] = v;
                    corner(place)
                });
                let light = 0.5 + 0.25 * axis as f32;
                face(corners, object.color.map(|c| c * light));
            }
        }
    }
    vertices
}

/// Lines and dark cells side by side. They share their corners, so no gap opens between them.
fn floor(
    object: &Object,
    corner: impl Fn([f32; 3]) -> [f32; 4],
    face: &mut impl FnMut([[f32; 4]; 4], [f32; 3]),
) {
    let last = object.grid as i32;
    let edges: Vec<f32> = (-last..=last)
        .flat_map(|line| [-HALF_LINE, HALF_LINE].map(|half| (line as f32 + half) / object.grid))
        .collect();
    let rows: Vec<Vec<_>> = edges
        .iter()
        .map(|&z| edges.iter().map(|&x| corner([x, 0.0, z])).collect())
        .collect();
    let dark = object.color.map(|c| c * 0.1);
    for (z, rows) in rows.windows(2).enumerate() {
        for x in 0..edges.len() - 1 {
            // Every second strip is a line.
            let is_cell = x % 2 == 1 && z % 2 == 1;
            let corners = [rows[0][x], rows[0][x + 1], rows[1][x], rows[1][x + 1]];
            face(corners, if is_cell { dark } else { object.color });
        }
    }
}

/// The same corners for an API whose clip space has row 0 at y = -1; `gl_depth`: depth -1 to 1.
pub fn turned(vertices: &[Vertex], gl_depth: bool) -> Vec<Vertex> {
    let turn = |vertex: &Vertex| {
        let [x, y, z, w] = vertex.place;
        Vertex {
            place: [x, -y, if gl_depth { 2.0 * z - w } else { z }, w],
            ..*vertex
        }
    };
    vertices.iter().map(turn).collect()
}

#[cfg(test)]
mod tests {
    use oxivr_core::abi::FovPort;

    use super::*;

    const ROOM: Matrix = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    fn block(place: Posef) -> Object {
        Object {
            place,
            half_size: [0.5, 0.5, 0.25],
            color: [0.8, 0.4, 0.2],
            grid: 0.0,
        }
    }

    #[test]
    fn a_box_shows_the_faces_before_the_eye() {
        let faces = |place, eye| vertices(ROOM, eye, &[block(place)]).len() / 6;
        let ahead = math::at(0.0, 0.0, -2.0);
        assert_eq!(faces(ahead, Posef::IDENTITY), 1);
        assert_eq!(faces(ahead, math::at(1.0, 0.0, 0.0)), 2);
        assert_eq!(faces(ahead, math::at(1.0, 1.0, 0.0)), 3);
        // Turned by 45 degrees it shows an edge.
        let turned = math::compose(ahead, math::yaw(45.0));
        assert_eq!(faces(turned, Posef::IDENTITY), 2);
        assert_eq!(faces(ahead, ahead), 0);

        let front = vertices(ROOM, Posef::IDENTITY, &[block(ahead)]);
        assert!(front.iter().all(|v| v.place[2] == -1.75));
        assert!(front.iter().all(|v| v.color == [0.8, 0.4, 0.2, 1.0]));
        let side = vertices(ROOM, math::at(-1.0, 0.0, -2.0), &[block(ahead)]);
        assert!(side.iter().all(|v| v.color == [0.4, 0.2, 0.1, 1.0]));
    }

    #[test]
    fn the_floor_has_lines_and_cells() {
        assert!(vertices(ROOM, math::at(0.0, -0.1, 0.0), &[FLOOR]).is_empty());

        let floor = vertices(ROOM, math::at(0.0, 1.5, 0.0), &[FLOOR]);
        assert!(floor.iter().all(|v| v.place[1] == -1.5));
        let (mut lines, mut cells) = (0.0, 0.0);
        for &[a, b, c] in floor.as_chunks::<3>().0 {
            let side = |p: Vertex, i: usize| f64::from(p.place[i] - a.place[i]);
            let area = (side(b, 0) * side(c, 2) - side(b, 2) * side(c, 0)).abs() / 2.0;
            if a.color == [0.3, 0.5, 0.7, 1.0] {
                lines += area;
            } else {
                cells += area;
            }
        }
        // 400 cells, and together no more than the floor, so nothing overlaps.
        assert!((cells - 400.0 * 0.98 * 0.98).abs() < 0.01, "{cells}");
        assert!((lines + cells - 20.02 * 20.02).abs() < 0.01, "{lines}");
    }

    #[test]
    fn corners_land_where_the_projection_puts_them() {
        let fov = FovPort {
            up: 1.0,
            down: 1.0,
            left: 1.0,
            right: 1.0,
        };
        let projection = math::projection(fov, 1.0, 3.0);
        let front = vertices(
            projection,
            math::at(0.0, 0.0, 1.0),
            &[block(math::at(0.0, 0.0, -1.25))],
        );
        // 2 m ahead: the tangent is 0.25, the depth 3 / 2 * (1 - 1 / 2).
        let near = |v: &Vertex| {
            let [x, y, z, w] = v.place;
            [x / w - 0.25, y / w - 0.25, z / w - 0.75, w - 2.0]
                .iter()
                .all(|d| d.abs() < 1e-5)
        };
        assert!(front.iter().any(near), "{front:?}");
    }

    #[test]
    fn turned_corners() {
        let vertex = Vertex {
            place: [1.0, 2.0, 3.0, 4.0],
            color: [0.5; 4],
        };
        let once = turned(&[vertex], false);
        assert_eq!(once[0].place, [1.0, -2.0, 3.0, 4.0]);
        assert_eq!(turned(&once, false), [vertex]);
        assert_eq!(turned(&[vertex], true)[0].place, [1.0, -2.0, 2.0, 4.0]);
    }
}
