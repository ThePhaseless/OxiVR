//! The matrix and pose helpers of the public utility sources.

use crate::abi::*;
use crate::compose::transform;

/// `ovrMatrix4f_Projection`
pub fn projection(fov: FovPort, near: f32, far: f32, flags: u32) -> Matrix4f {
    let has = |flag| flags & flag != 0;
    let h = if has(PROJECTION_LEFT_HANDED) {
        1.0
    } else {
        -1.0
    };
    let opengl = has(PROJECTION_CLIP_RANGE_OPENGL);
    let reversed = has(PROJECTION_FAR_LESS_THAN_NEAR);
    let range = near - far;
    let (m22, m23) = if reversed && has(PROJECTION_FAR_CLIP_AT_INFINITY) {
        if opengl {
            (-h, 2.0 * near)
        } else {
            (0.0, near)
        }
    } else {
        let sign = if reversed { -1.0 } else { 1.0 };
        let (scale, offset) = if opengl {
            (near + far, 2.0 * far * near)
        } else {
            (if reversed { near } else { far }, far * near)
        };
        (-h * sign * scale / range, sign * offset / range)
    };
    let (width, height) = (fov.left + fov.right, fov.up + fov.down);
    Matrix4f {
        m: [
            [2.0 / width, 0.0, h * (fov.left - fov.right) / width, 0.0],
            [0.0, 2.0 / height, h * (fov.down - fov.up) / height, 0.0],
            [0.0, 0.0, m22, m23],
            [0.0, 0.0, h, 0.0],
        ],
    }
}

/// `ovrTimewarpProjectionDesc_FromProjection`. The result is always for the clip range of Direct3D.
pub fn timewarp(projection: &Matrix4f, flags: u32) -> TimewarpProjectionDesc {
    let m = &projection.m;
    let (projection22, projection23) = if flags & PROJECTION_CLIP_RANGE_OPENGL != 0 {
        ((m[2][2] + m[3][2]) / 2.0, m[2][3] / 2.0)
    } else {
        (m[2][2], m[2][3])
    };
    TimewarpProjectionDesc {
        projection22,
        projection23,
        projection32: m[3][2],
    }
}

/// `ovrMatrix4f_OrthoSubProjection`
pub fn ortho_sub_projection(
    projection: &Matrix4f,
    scale: Vector2f,
    distance: f32,
    eye_x: f32,
) -> Matrix4f {
    let m = &projection.m;
    let shift = -m[0][2] - eye_x / distance * m[0][0];
    Matrix4f {
        m: [
            [m[0][0] * scale.x, 0.0, 0.0, shift],
            [0.0, -m[1][1] * scale.y, 0.0, -m[1][2]],
            [0.0; 4],
            [0.0, 0.0, 0.0, 1.0],
        ],
    }
}

/// `ovrPosef_FlipHandedness`
pub fn flip_handedness(pose: Posef) -> Posef {
    let (q, p) = (pose.orientation, pose.position);
    Posef {
        orientation: Quatf {
            x: -q.x,
            w: -q.w,
            ..q
        },
        position: Vector3f { x: -p.x, ..p },
    }
}

/// `ovr_CalcEyePoses`
pub fn eye_poses(head: Posef, offsets: [Vector3f; 2]) -> [Posef; 2] {
    offsets.map(|position| {
        let eye = Posef {
            position,
            ..Posef::IDENTITY
        };
        transform(head, eye)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEAR: f32 = 0.1;
    const FAR: f32 = 100.0;
    const FOV: FovPort = FovPort {
        up: 1.0,
        down: 1.5,
        left: 1.2,
        right: 0.8,
    };

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// The point after the division by w.
    fn project(matrix: &Matrix4f, point: [f32; 3]) -> [f32; 3] {
        let [x, y, z, w] = matrix
            .m
            .map(|row| row[0] * point[0] + row[1] * point[1] + row[2] * point[2] + row[3]);
        [x / w, y / w, z / w]
    }

    #[test]
    fn depth_of_the_near_and_the_far_plane() {
        use {
            PROJECTION_CLIP_RANGE_OPENGL as GL, PROJECTION_FAR_CLIP_AT_INFINITY as INFINITE,
            PROJECTION_FAR_LESS_THAN_NEAR as REVERSED,
        };
        for (flags, far, near_depth, far_depth) in [
            (0, FAR, 0.0, 1.0),
            (REVERSED, FAR, 1.0, 0.0),
            (REVERSED | INFINITE, 1e9, 1.0, 0.0),
            (GL, FAR, -1.0, 1.0),
            (GL | REVERSED, FAR, 1.0, -1.0),
            (GL | REVERSED | INFINITE, 1e9, 1.0, -1.0),
            // The infinite flag alone means nothing.
            (INFINITE, FAR, 0.0, 1.0),
            (GL | INFINITE, FAR, -1.0, 1.0),
        ] {
            for (hand, forward) in [(0, -1.0), (PROJECTION_LEFT_HANDED, 1.0)] {
                let matrix = projection(FOV, NEAR, FAR, flags | hand);
                let near = project(&matrix, [0.0, 0.0, forward * NEAR])[2];
                let far = project(&matrix, [0.0, 0.0, forward * far])[2];
                assert!(close(near, near_depth), "{flags} {hand}: near {near}");
                assert!(close(far, far_depth), "{flags} {hand}: far {far}");
            }
        }
    }

    #[test]
    fn edges_of_the_view() {
        for (hand, forward) in [(0, -1.0), (PROJECTION_LEFT_HANDED, 1.0)] {
            let matrix = projection(FOV, NEAR, FAR, hand);
            let low = project(&matrix, [-1.2 * 2.0, -1.5 * 2.0, forward * 2.0]);
            let high = project(&matrix, [0.8 * 2.0, 1.0 * 2.0, forward * 2.0]);
            assert!(close(low[0], -1.0) && close(low[1], -1.0), "{low:?}");
            assert!(close(high[0], 1.0) && close(high[1], 1.0), "{high:?}");
        }
    }

    #[test]
    fn projection_of_a_square_view() {
        let fov = FovPort {
            up: 1.0,
            down: 1.0,
            left: 1.0,
            right: 1.0,
        };
        let m = projection(fov, NEAR, FAR, 0).m;
        assert_eq!(m[0], [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(m[1], [0.0, 1.0, 0.0, 0.0]);
        assert!(close(m[2][2], -1.001_001) && close(m[2][3], -0.100_100_1));
        assert_eq!(m[3], [0.0, 0.0, -1.0, 0.0]);
    }

    #[test]
    fn timewarp_is_the_same_for_both_clip_ranges() {
        for flags in [
            0,
            PROJECTION_FAR_LESS_THAN_NEAR,
            PROJECTION_FAR_LESS_THAN_NEAR | PROJECTION_FAR_CLIP_AT_INFINITY,
        ] {
            let d3d = projection(FOV, NEAR, FAR, flags);
            let desc = timewarp(&d3d, flags);
            assert_eq!(desc.projection22, d3d.m[2][2]);
            assert_eq!(desc.projection23, d3d.m[2][3]);
            assert_eq!(desc.projection32, -1.0);

            let gl_flags = flags | PROJECTION_CLIP_RANGE_OPENGL;
            let gl = timewarp(&projection(FOV, NEAR, FAR, gl_flags), gl_flags);
            assert!(close(gl.projection22, desc.projection22), "{flags}");
            assert!(close(gl.projection23, desc.projection23), "{flags}");
            assert_eq!(gl.projection32, -1.0);
        }
    }

    #[test]
    fn ortho_puts_a_pixel_where_the_projection_does() {
        let full = projection(FOV, NEAR, FAR, 0);
        let scale = Vector2f { x: 0.01, y: 0.02 };
        let (distance, eye_x) = (2.0, 0.032);
        let ortho = ortho_sub_projection(&full, scale, distance, eye_x);
        // The pixel (30, 10) counts to the right and down, and its scale is in tangents.
        let flat = project(&ortho, [30.0, 10.0, 0.0]);
        let world = [0.3 * distance - eye_x, -0.2 * distance, -distance];
        let expected = project(&full, world);
        assert!(close(flat[0], expected[0]), "{flat:?} {expected:?}");
        assert!(close(flat[1], expected[1]), "{flat:?} {expected:?}");
        assert_eq!(ortho.m[2], [0.0; 4]);
        assert_eq!(ortho.m[3], [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn flip_mirrors_x() {
        let pose = Posef {
            orientation: Quatf {
                x: 0.1,
                y: 0.2,
                z: 0.3,
                w: 0.9,
            },
            position: Vector3f {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
        };
        let flipped = flip_handedness(pose);
        assert_eq!(
            flipped,
            Posef {
                orientation: Quatf {
                    x: -0.1,
                    y: 0.2,
                    z: 0.3,
                    w: -0.9,
                },
                position: Vector3f {
                    x: -1.0,
                    y: 2.0,
                    z: 3.0,
                },
            }
        );
        assert_eq!(flip_handedness(flipped), pose);
    }

    #[test]
    fn eyes_turn_with_the_head() {
        let half = std::f32::consts::FRAC_1_SQRT_2;
        // A quarter turn to the left: the right side of the head points to -Z.
        let head = Posef {
            orientation: Quatf {
                x: 0.0,
                y: half,
                z: 0.0,
                w: half,
            },
            position: Vector3f {
                x: 1.0,
                y: 1.5,
                z: 2.0,
            },
        };
        let offsets = [-0.032, 0.032].map(|x| Vector3f { x, y: 0.0, z: 0.0 });
        let eyes = eye_poses(head, offsets);
        for (eye, z) in eyes.iter().zip([2.032, 1.968]) {
            assert_eq!(eye.orientation, head.orientation);
            assert!(close(eye.position.x, 1.0) && close(eye.position.z, z));
            assert_eq!(eye.position.y, 1.5);
        }
    }
}
