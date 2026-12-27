//! FOV stencil meshes: from the runtime's visibility mask to the shapes LibOVR returns.

use crate::abi::*;
use crate::compose::conjugate;
use crate::tracking::rotate;

/// A visibility mask of the runtime: tangents, x to the right, y up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mask {
    pub vertices: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// A stencil mesh for the game: 0..1 over its field of view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vector2f>,
    pub indices: Vec<u16>,
}

/// Indices are 16 bits wide.
const MAX_VERTICES: usize = u16::MAX as usize;

/// A hidden point this close to the edge of the runtime's view, as a part of it, is on the edge.
const EDGE: f32 = 0.001;

/// Horizontal lines on which the visible rectangle may start and end.
const LEVELS: usize = 64;

/// Which mask of `XrVisibilityMaskTypeKHR` a LibOVR type needs: 1 hidden triangles, 2 visible
/// triangles, 3 line loop.
pub fn source(stencil_type: i32) -> Result<i32, OvrResult> {
    match stencil_type {
        STENCIL_HIDDEN_AREA => Ok(1),
        STENCIL_VISIBLE_AREA => Ok(2),
        STENCIL_BORDER_LINE | STENCIL_VISIBLE_RECTANGLE => Ok(3),
        _ => Err(ERROR_INVALID_PARAMETER),
    }
}

/// The mesh of a type that [`source`] accepts. `runtime_fov` is the view that the mask belongs
/// to, `port` the one that the game asks about; `rotations` are those of the two views in the head.
/// A missing or broken mask gives the shapes of a headset that hides nothing.
pub fn mesh(
    stencil_type: i32,
    mask: Option<&Mask>,
    runtime_fov: FovPort,
    port: FovPort,
    rotations: [Quatf; 2],
    bottom_left: bool,
) -> Mesh {
    let mut vertices = mask
        .and_then(points)
        .and_then(|points| shape(stencil_type, &points, runtime_fov, port, rotations))
        .filter(|vertices| !vertices.is_empty() && vertices.len() <= MAX_VERTICES)
        .unwrap_or_else(|| full_view(stencil_type));
    if bottom_left {
        for vertex in &mut vertices {
            vertex.y = 1.0 - vertex.y;
        }
    }

    let count = vertices.len() as u16;
    let indices = match stencil_type {
        STENCIL_BORDER_LINE => (0..count).flat_map(|i| [i, (i + 1) % count]).collect(),
        STENCIL_VISIBLE_RECTANGLE => vec![0, 1, 2, 0, 2, 3],
        _ => (0..count).collect(),
    };
    Mesh { vertices, indices }
}

/// The points of a mask in the order of its indices; `None` when an index is out of range.
fn points(mask: &Mask) -> Option<Vec<[f32; 2]>> {
    mask.indices
        .iter()
        .map(|&i| mask.vertices.get(i as usize).copied())
        .collect()
}

fn shape(
    stencil_type: i32,
    points: &[[f32; 2]],
    runtime_fov: FovPort,
    port: FovPort,
    rotations: [Quatf; 2],
) -> Option<Vec<Vector2f>> {
    let asked = |point| place(turn(point, rotations), port);
    let clamped = |point: Vector2f| Vector2f {
        x: point.x.clamp(0.0, 1.0),
        y: point.y.clamp(0.0, 1.0),
    };
    match stencil_type {
        STENCIL_HIDDEN_AREA => Some(triangles(points, |point| {
            // The rim of the mask stays on the rim of a wider view, so no gap opens behind it.
            let own = place(point, runtime_fov);
            let asked = asked(point);
            clamped(Vector2f {
                x: to_edge(own.x, asked.x),
                y: to_edge(own.y, asked.y),
            })
        })),
        STENCIL_VISIBLE_AREA => Some(triangles(points, |point| clamped(asked(point)))),
        STENCIL_BORDER_LINE => Some(points.iter().map(|&p| clamped(asked(p))).collect()),
        // Not clamped point by point: that would bend the sides of the loop.
        _ => rectangle(&points.iter().map(|&p| asked(p)).collect::<Vec<_>>()),
    }
}

/// The same direction seen from a view with another rotation.
fn turn([x, y]: [f32; 2], [from, to]: [Quatf; 2]) -> [f32; 2] {
    let ray = rotate(conjugate(to), rotate(from, Vector3f { x, y, z: -1.0 }));
    // Like in `optics::parallel`, a point behind the view plane stays finite.
    let depth = (-ray.z).max(0.01);
    [ray.x / depth, ray.y / depth]
}

/// Where a tangent lies in a view: 0..1 inside it, y down.
fn place([x, y]: [f32; 2], fov: FovPort) -> Vector2f {
    Vector2f {
        x: (x + fov.left) / (fov.left + fov.right),
        y: (fov.up - y) / (fov.up + fov.down),
    }
}

/// `value`, or the edge that `own`, the place in the runtime's view, lies on.
fn to_edge(own: f32, value: f32) -> f32 {
    if own <= EDGE {
        0.0
    } else if own >= 1.0 - EDGE {
        1.0
    } else {
        value
    }
}

/// Three vertices for each triangle, clockwise on the screen.
fn triangles(points: &[[f32; 2]], place: impl Fn([f32; 2]) -> Vector2f) -> Vec<Vector2f> {
    points
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|&corners| {
            let [a, b, c] = corners.map(&place);
            if cross(a, b, c) < 0.0 {
                [a, c, b]
            } else {
                [a, b, c]
            }
        })
        .collect()
}

/// Above 0 for a triangle that is clockwise on the screen, where y goes down.
fn cross(a: Vector2f, b: Vector2f, c: Vector2f) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// The largest upright rectangle inside a closed line and inside the view.
fn rectangle(line: &[Vector2f]) -> Option<Vec<Vector2f>> {
    let top = line.iter().fold(f32::MAX, |y, p| y.min(p.y)).max(0.0);
    let bottom = line.iter().fold(f32::MIN, |y, p| y.max(p.y)).min(1.0);
    let levels: Vec<(f32, f32, f32)> = (0..LEVELS)
        .map(|i| {
            let part = i as f32 / (LEVELS - 1) as f32;
            let y = (top + (bottom - top) * part).min(bottom);
            let (left, right) = crossings(line, y);
            (y, left.max(0.0), right.min(1.0))
        })
        .collect();

    let mut largest = 0.0;
    let mut best = None;
    for (i, &(top, mut left, mut right)) in levels.iter().enumerate() {
        for &(bottom, next_left, next_right) in &levels[i + 1..] {
            left = left.max(next_left);
            right = right.min(next_right);
            if right <= left {
                break;
            }
            let area = (right - left) * (bottom - top);
            if area > largest {
                largest = area;
                best = Some((left, top, right, bottom));
            }
        }
    }
    best.map(|(left, top, right, bottom)| corners(left, top, right, bottom).to_vec())
}

/// The first and the last x at which a closed line meets the height `y`.
fn crossings(line: &[Vector2f], y: f32) -> (f32, f32) {
    let ends = line.iter().zip(line.iter().cycle().skip(1));
    ends.filter(|(a, b)| a.y.min(b.y) <= y && y <= a.y.max(b.y))
        .flat_map(|(a, b)| {
            if a.y == b.y {
                [a.x, b.x]
            } else {
                [a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y)); 2]
            }
        })
        .fold((f32::MAX, f32::MIN), |(left, right), x| {
            (left.min(x), right.max(x))
        })
}

/// Top left, top right, bottom right, bottom left.
fn corners(left: f32, top: f32, right: f32, bottom: f32) -> [Vector2f; 4] {
    [(left, top), (right, top), (right, bottom), (left, bottom)].map(|(x, y)| Vector2f { x, y })
}

/// The shape of a headset that hides nothing.
fn full_view(stencil_type: i32) -> Vec<Vector2f> {
    let [a, b, c, d] = corners(0.0, 0.0, 1.0, 1.0);
    match stencil_type {
        STENCIL_HIDDEN_AREA => vec![a; 3],
        STENCIL_VISIBLE_AREA => vec![a, b, c, a, c, d],
        STENCIL_BORDER_LINE => vec![a, b, c, d, a],
        _ => vec![a, b, c, d],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOV: FovPort = FovPort {
        up: 1.0,
        down: 1.0,
        left: 1.0,
        right: 1.0,
    };
    /// Twice as wide to the left and to the right.
    const WIDE: FovPort = FovPort {
        left: 2.0,
        right: 2.0,
        ..FOV
    };
    const TYPES: [i32; 4] = [
        STENCIL_HIDDEN_AREA,
        STENCIL_VISIBLE_AREA,
        STENCIL_BORDER_LINE,
        STENCIL_VISIBLE_RECTANGLE,
    ];

    /// Both views with the same rotation.
    fn mesh(
        stencil_type: i32,
        mask: Option<&Mask>,
        runtime_fov: FovPort,
        port: FovPort,
        bottom_left: bool,
    ) -> Mesh {
        let rotations = [Quatf::IDENTITY; 2];
        super::mesh(
            stencil_type,
            mask,
            runtime_fov,
            port,
            rotations,
            bottom_left,
        )
    }

    fn mask(vertices: &[[f32; 2]]) -> Mask {
        Mask {
            vertices: vertices.to_vec(),
            indices: (0..vertices.len() as u32).collect(),
        }
    }

    #[track_caller]
    fn assert_vertices(mesh: &Mesh, expected: &[[f32; 2]]) {
        let near =
            |(v, e): (&Vector2f, &[f32; 2])| (v.x - e[0]).abs() < 1e-5 && (v.y - e[1]).abs() < 1e-5;
        assert!(
            mesh.vertices.len() == expected.len() && mesh.vertices.iter().zip(expected).all(near),
            "{:?} is not {expected:?}",
            mesh.vertices
        );
    }

    fn circle(radius: f32) -> Mask {
        let points: Vec<[f32; 2]> = (0..256)
            .map(|i| {
                let angle = i as f32 / 256.0 * std::f32::consts::TAU;
                [radius * angle.cos(), radius * angle.sin()]
            })
            .collect();
        mask(&points)
    }

    #[test]
    fn sources() {
        assert_eq!(TYPES.map(source), [Ok(1), Ok(2), Ok(3), Ok(3)]);
        assert_eq!(source(-1), Err(ERROR_INVALID_PARAMETER));
        assert_eq!(source(4), Err(ERROR_INVALID_PARAMETER));
    }

    #[test]
    fn without_a_usable_mask_the_whole_view_is_visible() {
        let outside = Mask {
            vertices: vec![[0.0, 0.0]; 3],
            indices: vec![0, 1, 3],
        };
        let too_many = Mask {
            vertices: vec![[0.0, 0.0], [0.5, 0.0], [0.0, 0.5]],
            indices: [0, 1, 2].repeat(21846),
        };
        for broken in [None, Some(&Mask::default()), Some(&outside)] {
            let full = |stencil_type| mesh(stencil_type, broken, FOV, WIDE, false);

            let hidden = full(STENCIL_HIDDEN_AREA);
            assert_vertices(&hidden, &[[0.0, 0.0]; 3]);
            assert_eq!(hidden.indices, [0, 1, 2]);

            let visible = full(STENCIL_VISIBLE_AREA);
            let [a, b, c, d] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            assert_vertices(&visible, &[a, b, c, a, c, d]);
            assert_eq!(visible.indices, [0, 1, 2, 3, 4, 5]);

            let border = full(STENCIL_BORDER_LINE);
            assert_vertices(&border, &[a, b, c, d, a]);
            assert_eq!(border.indices, [0, 1, 1, 2, 2, 3, 3, 4, 4, 0]);

            let rectangle = full(STENCIL_VISIBLE_RECTANGLE);
            assert_vertices(&rectangle, &[a, b, c, d]);
            assert_eq!(rectangle.indices, [0, 1, 2, 0, 2, 3]);
        }
        for stencil_type in [STENCIL_HIDDEN_AREA, STENCIL_VISIBLE_AREA] {
            assert_eq!(
                mesh(stencil_type, Some(&too_many), FOV, FOV, false),
                mesh(stencil_type, None, FOV, FOV, false)
            );
        }
    }

    #[test]
    fn triangles_are_clockwise_and_share_no_vertex() {
        // The same corner of the view, once in each direction.
        let mask = Mask {
            vertices: vec![[-1.0, 1.0], [0.0, 1.0], [-1.0, 0.0]],
            indices: vec![0, 1, 2, 0, 2, 1],
        };
        let corner = [[0.0, 0.0], [0.5, 0.0], [0.0, 0.5]];
        for stencil_type in [STENCIL_HIDDEN_AREA, STENCIL_VISIBLE_AREA] {
            let mesh = mesh(stencil_type, Some(&mask), FOV, FOV, false);
            assert_vertices(&mesh, &[corner, corner].concat());
            assert_eq!(mesh.indices, [0, 1, 2, 3, 4, 5]);
        }
    }

    #[test]
    fn only_the_hidden_rim_grows_with_the_view() {
        let mask = mask(&[[-0.999, 0.999], [0.0, 1.0], [-0.5, 0.0]]);
        assert_vertices(
            &mesh(STENCIL_HIDDEN_AREA, Some(&mask), FOV, WIDE, false),
            &[[0.0, 0.0], [0.5, 0.0], [0.375, 0.5]],
        );
        assert_vertices(
            &mesh(STENCIL_VISIBLE_AREA, Some(&mask), FOV, WIDE, false),
            &[[0.25025, 0.0005], [0.5, 0.0], [0.375, 0.5]],
        );
        // In a narrower view the points outside go to its edge.
        assert_vertices(
            &mesh(STENCIL_HIDDEN_AREA, Some(&mask), WIDE, FOV, false),
            &[[0.0005, 0.0], [0.5, 0.0], [0.25, 0.5]],
        );
        let narrow = FovPort { left: 0.25, ..FOV };
        assert_vertices(
            &mesh(STENCIL_VISIBLE_AREA, Some(&mask), FOV, narrow, false),
            &[[0.0, 0.0005], [0.2, 0.0], [0.0, 0.5]],
        );
    }

    #[test]
    fn an_upright_view_of_a_turned_eye() {
        let (y, w) = (5f32.to_radians() / 2.0).sin_cos();
        let left = Quatf {
            y,
            w,
            ..Quatf::default()
        };
        let mask = mask(&[[-1.0, 1.0], [0.0, 0.0], [-1.0, 0.0]]);
        let of = |stencil_type, rotations| {
            super::mesh(stencil_type, Some(&mask), FOV, WIDE, rotations, false)
        };
        // The eye looks 5 degrees to the left, so its middle is there in the upright view.
        let middle = (2.0 - 5f32.to_radians().tan()) / 4.0;
        let edge = (2.0 - 50f32.to_radians().tan()) / 4.0;
        let turned = [left, Quatf::IDENTITY];
        let visible = of(STENCIL_VISIBLE_AREA, turned).vertices;
        assert!((visible[1].x - middle).abs() < 1e-5, "{visible:?}");
        assert!((visible[2].x - edge).abs() < 1e-5, "{visible:?}");
        // The rim of the mask still reaches the edge.
        let hidden = of(STENCIL_HIDDEN_AREA, turned).vertices;
        assert_eq!((hidden[0].x, hidden[0].y, hidden[2].x), (0.0, 0.0, 0.0));
        assert!((hidden[1].x - middle).abs() < 1e-5, "{hidden:?}");

        // A game that draws with the rotation of the eye gets the mask as it is.
        let same = of(STENCIL_VISIBLE_AREA, [left; 2]);
        assert_vertices(&same, &[[0.25, 0.0], [0.5, 0.5], [0.25, 0.5]]);
    }

    #[test]
    fn the_border_follows_the_indices_and_is_closed() {
        let mask = Mask {
            vertices: vec![[0.5, 0.0], [0.0, 0.5], [-0.5, 0.0]],
            indices: vec![2, 1, 0],
        };
        let mesh = mesh(STENCIL_BORDER_LINE, Some(&mask), FOV, FOV, false);
        assert_vertices(&mesh, &[[0.25, 0.5], [0.5, 0.25], [0.75, 0.5]]);
        assert_eq!(mesh.indices, [0, 1, 1, 2, 2, 0]);
    }

    #[test]
    fn bottom_left_turns_every_shape_over() {
        let mask = mask(&[[-1.0, 1.0], [0.5, 1.0], [-1.0, 0.0]]);
        for stencil_type in TYPES {
            for mask in [None, Some(&mask)] {
                let mut expected = mesh(stencil_type, mask, FOV, FOV, false);
                for vertex in &mut expected.vertices {
                    vertex.y = 1.0 - vertex.y;
                }
                assert_eq!(mesh(stencil_type, mask, FOV, FOV, true), expected);
            }
        }
    }

    #[test]
    fn rectangle_inside_a_circle() {
        let mesh = mesh(
            STENCIL_VISIBLE_RECTANGLE,
            Some(&circle(1.0)),
            FOV,
            FOV,
            false,
        );
        for corner in &mesh.vertices {
            let from_center = (corner.x - 0.5).hypot(corner.y - 0.5);
            assert!((0.499..0.50001).contains(&from_center), "{corner:?}");
        }
        // The best one is the square, half of the view.
        let [a, _, c, _] = mesh.vertices[..] else {
            panic!("{mesh:?}")
        };
        assert!(((c.x - a.x) * (c.y - a.y) - 0.5).abs() < 0.001, "{mesh:?}");
        assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3]);
    }

    #[test]
    fn rectangle_beside_a_cut_corner() {
        // The lower right corner is missing, from a quarter of the height up.
        let cut = mask(&[
            [-1.0, 1.0],
            [-1.0, -1.0],
            [0.0, -1.0],
            [1.0, -0.5],
            [1.0, 1.0],
        ]);
        let of = |port| mesh(STENCIL_VISIBLE_RECTANGLE, Some(&cut), FOV, port, false);
        let [a, b, c, d] = of(FOV).vertices[..] else {
            panic!("not four corners")
        };
        assert_eq!((a.x, a.y, b.x, b.y), (0.0, 0.0, 1.0, 0.0));
        assert_eq!((c.x, d.x, d.y), (1.0, 0.0, c.y));
        assert!((0.73..=0.75).contains(&c.y), "{c:?}");

        // A view without the cut part is full; in a wider one the rectangle keeps its place.
        assert_vertices(
            &of(FovPort { down: 0.5, ..FOV }),
            &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        );
        let wide = of(WIDE);
        assert_vertices(&wide, &[[0.25, 0.0], [0.75, 0.0], [0.75, c.y], [0.25, c.y]]);
    }

    #[test]
    fn a_view_of_zeros_does_not_panic() {
        for stencil_type in TYPES {
            let mask = circle(1.0);
            let none = FovPort::default();
            mesh(stencil_type, Some(&mask), none, none, false);
        }
    }
}
