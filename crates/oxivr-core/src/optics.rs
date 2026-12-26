//! Rules for the field of view, the pixel density and the texture size.

use crate::abi::{FovPort, Quatf, Recti, Sizei, Vector2f, Vector2i, Vector3f};
use crate::tracking::rotate;

/// OpenXR gives angles in radians, left and down negative; LibOVR wants positive tangents.
pub fn from_xr_angles(left: f32, right: f32, up: f32, down: f32) -> FovPort {
    FovPort {
        up: up.tan(),
        down: -down.tan(),
        left: -left.tan(),
        right: right.tan(),
    }
}

/// The smallest pair that contains both eyes and is its own mirror image.
pub fn mirrored([left, right]: [FovPort; 2]) -> [FovPort; 2] {
    let up = left.up.max(right.up);
    let down = left.down.max(right.down);
    let outer = left.left.max(right.right);
    let inner = left.right.max(right.left);
    [
        FovPort {
            up,
            down,
            left: outer,
            right: inner,
        },
        FovPort {
            up,
            down,
            left: inner,
            right: outer,
        },
    ]
}

/// The smallest upright view without rotation that contains the turned view of an eye.
pub fn parallel(fov: FovPort, rotation: Quatf) -> FovPort {
    let corners = [
        (-fov.left, fov.up),
        (-fov.left, -fov.down),
        (fov.right, fov.up),
        (fov.right, -fov.down),
    ]
    .map(|(x, y)| {
        let ray = rotate(rotation, Vector3f { x, y, z: -1.0 });
        // A corner behind the view plane has no tangent; the limit keeps the result finite.
        let depth = (-ray.z).max(0.01);
        (ray.x / depth, ray.y / depth)
    });
    let largest =
        |side: fn((f32, f32)) -> f32| corners.map(side).into_iter().fold(f32::MIN, f32::max);
    FovPort {
        up: largest(|(_, y)| y),
        down: largest(|(_, y)| -y),
        left: largest(|(x, _)| -x),
        right: largest(|(x, _)| x),
    }
}

/// `HmdDesc::default_eye_fov`. SDKs before 1.17 know no eye rotation, so their view is upright.
pub fn default_eye_fov(raw: [FovPort; 2], rotations: [Quatf; 2], minor: u32) -> [FovPort; 2] {
    if minor < 17 {
        mirrored([
            parallel(raw[0], rotations[0]),
            parallel(raw[1], rotations[1]),
        ])
    } else {
        mirrored(raw)
    }
}

/// The view in the result of the old `ovr_GetRenderDesc`, which cannot carry an eye rotation.
/// Before SDK 1.17 the game passes a `default_eye_fov` that is already upright.
pub fn old_render_desc_fov(given: FovPort, rotation: Quatf, minor: u32) -> FovPort {
    if minor < 17 {
        given
    } else {
        parallel(given, rotation)
    }
}

/// One pair for both eyes, like the original. The larger value wins, so no eye loses sharpness.
pub fn pixels_per_tan(recommended: [Sizei; 2], raw_fov: [FovPort; 2]) -> Vector2f {
    let [left, right] = [0, 1].map(|eye| {
        let (size, fov) = (recommended[eye], raw_fov[eye]);
        Vector2f {
            x: size.w as f32 / (fov.left + fov.right),
            y: size.h as f32 / (fov.up + fov.down),
        }
    });
    Vector2f {
        x: left.x.max(right.x),
        y: left.y.max(right.y),
    }
}

pub fn texture_size(pixels_per_tan: Vector2f, fov: FovPort, scale: f32) -> Sizei {
    // Without the small margin, a rounding error in `f32` would add a whole pixel.
    let pixels = |density: f32, tangents: f32| (density * tangents * scale - 0.001).ceil() as i32;
    Sizei {
        w: pixels(pixels_per_tan.x, fov.left + fov.right),
        h: pixels(pixels_per_tan.y, fov.up + fov.down),
    }
}

/// The eyes lie side by side. Like in the original, 0 is the left eye and every other number
/// the right one.
pub fn viewport(eye: i32, recommended: [Sizei; 2]) -> Recti {
    let [left, right] = recommended;
    let (x, size) = if eye == 0 { (0, left) } else { (left.w, right) };
    Recti {
        pos: Vector2i { x, y: 0 },
        size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_LEFT: FovPort = fov(1.10, 1.15, 1.20, 0.95);
    const BASE_RIGHT: FovPort = fov(1.10, 1.15, 0.95, 1.20);
    /// The right eye of the "uneven eyes" device file of the end-to-end tests.
    const UNEVEN_RIGHT: FovPort = fov(1.08, 1.16, 0.97, 1.22);
    const EYE_SIZE: Sizei = Sizei { w: 512, h: 512 };

    const fn fov(up: f32, down: f32, left: f32, right: f32) -> FovPort {
        FovPort {
            up,
            down,
            left,
            right,
        }
    }

    fn tangents(fov: FovPort) -> [f32; 4] {
        [fov.up, fov.down, fov.left, fov.right]
    }

    #[track_caller]
    fn assert_fov(actual: FovPort, expected: FovPort) {
        for (a, e) in tangents(actual).into_iter().zip(tangents(expected)) {
            assert!((a - e).abs() < 0.001, "{actual:?} is not {expected:?}");
        }
    }

    fn contains(outer: FovPort, inner: FovPort) -> bool {
        tangents(outer)
            .into_iter()
            .zip(tangents(inner))
            .all(|(o, i)| o >= i)
    }

    /// A turn about the vertical axis, positive to the left.
    fn yaw(degrees: f32) -> Quatf {
        let (y, w) = (degrees.to_radians() / 2.0).sin_cos();
        Quatf {
            x: 0.0,
            y,
            z: 0.0,
            w,
        }
    }

    #[test]
    fn angles_become_positive_tangents() {
        let [left, right, up, down] =
            [-50.1944_f32, 43.5312, 47.7263, -48.9909].map(f32::to_radians);
        assert_fov(from_xr_angles(left, right, up, down), BASE_LEFT);
    }

    #[test]
    fn mirrored_keeps_a_symmetric_pair() {
        assert_eq!(mirrored([BASE_LEFT, BASE_RIGHT]), [BASE_LEFT, BASE_RIGHT]);
    }

    #[test]
    fn mirrored_contains_both_uneven_eyes() {
        let [left, right] = mirrored([BASE_LEFT, UNEVEN_RIGHT]);
        assert_eq!(left, fov(1.10, 1.16, 1.22, 0.97));
        assert_eq!(right, fov(1.10, 1.16, 0.97, 1.22));
        assert!(contains(left, BASE_LEFT));
        assert!(contains(right, UNEVEN_RIGHT));
    }

    #[test]
    fn parallel_without_rotation_changes_nothing() {
        assert_fov(parallel(BASE_LEFT, Quatf::IDENTITY), BASE_LEFT);
    }

    #[test]
    fn parallel_of_an_eye_turned_outward() {
        let turned = parallel(BASE_LEFT, yaw(5.0));
        // Horizontal edges turn with the eye: tan(atan(1.20) + 5) and tan(atan(0.95) - 5).
        // The outer corners are nearer to the view plane, which makes them higher and lower.
        let depth = 5_f32.to_radians().cos() - 1.20 * 5_f32.to_radians().sin();
        assert_fov(
            turned,
            fov(
                1.10 / depth,
                1.15 / depth,
                (1.20_f32.atan() + 5_f32.to_radians()).tan(),
                (0.95_f32.atan() - 5_f32.to_radians()).tan(),
            ),
        );
    }

    #[test]
    fn parallel_stays_finite_when_a_corner_is_behind_the_view_plane() {
        let turned = parallel(fov(1.0, 1.0, 6.0, 1.0), yaw(20.0));
        assert!(tangents(turned).into_iter().all(f32::is_finite));
        assert!(turned.left > 6.0);
    }

    #[test]
    fn default_fov_of_canted_eyes() {
        let raw = [BASE_LEFT, UNEVEN_RIGHT];
        let rotations = [yaw(5.0), yaw(-5.0)];

        assert_eq!(default_eye_fov(raw, rotations, 17), mirrored(raw));

        let old = default_eye_fov(raw, rotations, 16);
        assert_eq!(old[0].left, old[1].right);
        assert_eq!(old[0].right, old[1].left);
        for eye in 0..2 {
            assert!(contains(old[eye], parallel(raw[eye], rotations[eye])));
        }
    }

    #[test]
    fn old_render_description_applies_the_rotation_only_once() {
        let rotations = [yaw(5.0), yaw(-5.0)];
        let raw = [BASE_LEFT, BASE_RIGHT];
        for eye in 0..2 {
            let given = default_eye_fov(raw, rotations, 16)[eye];
            assert_eq!(old_render_desc_fov(given, rotations[eye], 16), given);

            let given = default_eye_fov(raw, rotations, 17)[eye];
            assert_eq!(
                old_render_desc_fov(given, rotations[eye], 17),
                parallel(given, rotations[eye])
            );
        }
    }

    #[test]
    fn pixel_density_takes_the_sharper_eye() {
        for (right, x, y) in [(BASE_RIGHT, 238.14, 227.56), (UNEVEN_RIGHT, 238.14, 228.57)] {
            let density = pixels_per_tan([EYE_SIZE; 2], [BASE_LEFT, right]);
            assert!((density.x - x).abs() < 0.01, "{density:?}");
            assert!((density.y - y).abs() < 0.01, "{density:?}");
        }
    }

    #[test]
    fn texture_size_follows_the_scale_and_rounds_up() {
        let density = Vector2f { x: 100.0, y: 200.0 };
        let fov = fov(1.0, 1.0, 1.0, 0.5);
        assert_eq!(texture_size(density, fov, 1.0), Sizei { w: 150, h: 400 });
        assert_eq!(texture_size(density, fov, 2.0), Sizei { w: 300, h: 800 });
        assert_eq!(texture_size(density, fov, 0.333), Sizei { w: 50, h: 134 });
        assert_eq!(texture_size(density, fov, f32::NAN), Sizei { w: 0, h: 0 });
    }

    #[test]
    fn texture_size_gives_back_the_recommended_size() {
        for w in 500..5000 {
            let size = Sizei { w, h: w + 7 };
            let density = pixels_per_tan([size; 2], [BASE_LEFT, BASE_RIGHT]);
            assert_eq!(texture_size(density, BASE_LEFT, 1.0), size);
        }
    }

    #[test]
    fn viewports_lie_side_by_side() {
        let sizes = [Sizei { w: 500, h: 600 }, Sizei { w: 520, h: 580 }];
        let rect = |x, size| Recti {
            pos: Vector2i { x, y: 0 },
            size,
        };
        assert_eq!(viewport(0, sizes), rect(0, sizes[0]));
        for right in [1, 2, -1, i32::MAX] {
            assert_eq!(viewport(right, sizes), rect(500, sizes[1]));
        }
    }
}
