//! Reading a game's layer list, and cleaning the poses in it.

use crate::abi::*;
use std::f32::consts::TAU;

/// `ovrMaxLayerCount`
const MAX_LAYERS: usize = 16;

/// One layer of a frame. Its numbers are the game's own, except for the poses, which went through
/// [`layer_pose`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub layer_type: i32,
    pub high_quality: bool,
    pub bottom_left: bool,
    pub head_locked: bool,
    /// Never NULL, but not known to be living chains. The right one is the left one when the game
    /// gave none or the type has only one.
    pub color: [SwapChain; 2],
    /// Only EyeFovDepth has it; same rule as `color`.
    pub depth: Option<[SwapChain; 2]>,
    pub shape: Shape,
    /// A pose was unusable, so a part of it was replaced or the layer shows nothing.
    pub pose_replaced: bool,
}

impl Layer {
    /// For a text that changes only with the setup of the game, because a pose changes in every
    /// frame.
    pub fn without_poses(mut self) -> Self {
        match &mut self.shape {
            Shape::Eye { pose, .. } | Shape::Matrix { pose, .. } => *pose = [Posef::IDENTITY; 2],
            Shape::Quad { pose, .. } | Shape::Cylinder { pose, .. } => *pose = Posef::IDENTITY,
            Shape::Cube { orientation } => *orientation = Quatf::IDENTITY,
            Shape::Direct { .. } => {}
        }
        self
    }
}

/// Where a layer is and which part of its texture it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// EyeFov, EyeFovDepth and EyeFovMultires
    Eye {
        viewport: [Recti; 2],
        fov: [FovPort; 2],
        pose: [Posef; 2],
        /// All zero without a depth texture.
        projection: TimewarpProjectionDesc,
        /// Only for a multires layer with the octilinear layout.
        octilinear: Option<[Octilinear; 2]>,
    },
    Matrix {
        viewport: [Recti; 2],
        pose: [Posef; 2],
        matrix: [Matrix4f; 2],
    },
    Direct {
        viewport: [Recti; 2],
    },
    Quad {
        viewport: Recti,
        pose: Posef,
        size: Vector2f,
    },
    Cylinder {
        viewport: Recti,
        pose: Posef,
        radius: f32,
        angle: f32,
        aspect: f32,
    },
    Cube {
        orientation: Quatf,
    },
}

/// The layers of one frame; `None` is an entry that shows nothing. They come one at a time, so
/// the caller can check the chains of a layer before the next one is read: the first error wins.
///
/// # Safety
///
/// `ptrs` is NULL or points to `count` pointers. Each of the first 16 is NULL or points to a
/// layer of the size that LibOVR defines for its type and for SDK version `minor`. All of them
/// stay valid while the iterator is in use.
pub unsafe fn read_list(
    ptrs: *const *const LayerHeader,
    count: u32,
    minor: u32,
) -> Result<impl Iterator<Item = Result<Option<Layer>, OvrResult>>, OvrResult> {
    if count != 0 && ptrs.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    Ok((0..MAX_LAYERS.min(count as usize))
        // SAFETY: the index is below `count`; the caller vouches for the list and its layers.
        .map(move |i| unsafe { read_entry(ptrs.add(i).read_unaligned().cast(), minor) }))
}

/// # Safety
///
/// `layer` is NULL or points to a layer as described at [`read_list`].
unsafe fn read_entry(layer: *const u8, minor: u32) -> Result<Option<Layer>, OvrResult> {
    if layer.is_null() {
        return Ok(None);
    }
    // SAFETY: every layer starts with its type and flags, 4 bytes each.
    let (layer_type, flags) = unsafe {
        (
            layer.cast::<i32>().read_unaligned(),
            layer.add(4).cast::<u32>().read_unaligned(),
        )
    };
    let bottom_left = flags & LAYER_FLAG_BOTTOM_LEFT != 0;
    let mut pose_replaced = false;
    let mut clean = |pose, panel| {
        let (pose, replaced) = layer_pose(pose, panel);
        pose_replaced |= replaced;
        pose
    };
    let mut depth = None;
    let mut eye = |body: EyeFovBody, projection, octilinear| {
        let shape = Shape::Eye {
            viewport: body.viewport,
            fov: body.fov,
            pose: body.render_pose.map(|pose| clean(pose, false)),
            projection,
            octilinear,
        };
        (body.color, shape)
    };

    let (color, shape) = match layer_type {
        LAYER_EYE_FOV => {
            // SAFETY: the body belongs to the type.
            let body = unsafe { read_body::<EyeFovBody>(layer, minor) };
            eye(body, Default::default(), None)
        }
        LAYER_EYE_FOV_DEPTH => {
            // SAFETY: the body belongs to the type.
            let body = unsafe { read_body::<EyeFovDepthBody>(layer, minor) };
            depth = Some(both_eyes(body.depth)?);
            eye(body.eye_fov, body.projection, None)
        }
        LAYER_EYE_FOV_MULTIRES => {
            // SAFETY: the body belongs to the type.
            let body = unsafe { read_body::<MultiresBody>(layer, minor) };
            let octilinear = body.layout == TEXTURE_LAYOUT_OCTILINEAR;
            eye(
                body.eye_fov,
                Default::default(),
                octilinear.then_some(body.octilinear),
            )
        }
        LAYER_EYE_MATRIX => {
            // SAFETY: the body belongs to the type.
            let body = unsafe { read_body::<EyeMatrixBody>(layer, minor) };
            let shape = Shape::Matrix {
                viewport: body.viewport,
                pose: body.render_pose.map(|pose| clean(pose, false)),
                matrix: body.matrix,
            };
            (body.color, shape)
        }
        LAYER_DIRECT => {
            // SAFETY: the body belongs to the type.
            let body = unsafe { read_body::<DirectBody>(layer, minor) };
            let viewport = body.viewport;
            (body.color, Shape::Direct { viewport })
        }
        LAYER_QUAD => {
            // SAFETY: the body belongs to the type.
            let body = unsafe { read_body::<QuadBody>(layer, minor) };
            let shape = Shape::Quad {
                viewport: body.viewport,
                pose: clean(body.pose, true),
                size: body.size,
            };
            ([body.color; 2], shape)
        }
        // The original runtime does not know this layer with the short header.
        LAYER_CYLINDER if minor >= 25 => {
            // SAFETY: the body belongs to the type.
            let body = unsafe { read_body::<CylinderBody>(layer, minor) };
            // Written so that NaN is refused too.
            let usable =
                body.aspect > 0.0 && body.radius > 0.0 && body.angle > 0.0 && body.angle < TAU;
            if !usable {
                return Err(ERROR_INVALID_PARAMETER);
            }
            let shape = Shape::Cylinder {
                viewport: body.viewport,
                pose: clean(body.pose, true),
                radius: body.radius,
                angle: body.angle,
                aspect: body.aspect,
            };
            ([body.color; 2], shape)
        }
        LAYER_CUBE if !bottom_left => {
            // SAFETY: the body belongs to the type.
            let body = unsafe { read_body::<CubeBody>(layer, minor) };
            let Posef { orientation, .. } = clean(
                Posef {
                    orientation: body.orientation,
                    ..Posef::IDENTITY
                },
                false,
            );
            ([body.color; 2], Shape::Cube { orientation })
        }
        // The original runtime takes 9 and 12 too, but nobody knows what is in them.
        4 | 9 | 11..=13 | LAYER_CYLINDER | LAYER_CUBE => return Err(ERROR_INVALID_PARAMETER),
        _ => return Ok(None),
    };

    Ok(Some(Layer {
        layer_type,
        high_quality: flags & LAYER_FLAG_HIGH_QUALITY != 0,
        bottom_left,
        head_locked: flags & LAYER_FLAG_HEAD_LOCKED != 0 || layer_type == LAYER_DIRECT,
        color: both_eyes(color)?,
        depth,
        shape,
        pose_replaced,
    }))
}

/// # Safety
///
/// `layer` points to a layer for SDK version `minor` whose type has the body `B`.
unsafe fn read_body<B>(layer: *const u8, minor: u32) -> B {
    let offset = if minor < 25 {
        8
    } else {
        size_of::<LayerHeader>()
    };
    // SAFETY: the body lies behind the header.
    unsafe { layer.add(offset).cast::<B>().read_unaligned() }
}

/// The left texture is required; without a right one both eyes use it.
fn both_eyes([left, right]: [SwapChain; 2]) -> Result<[SwapChain; 2], OvrResult> {
    if left.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    Ok([left, if right.is_null() { left } else { right }])
}

/// Like [`clean_pose`], but numbers that are none stay where the picture needs them: like in the
/// original, such a layer shows nothing. A `panel` needs its position too.
fn layer_pose(pose: Posef, panel: bool) -> (Posef, bool) {
    let (mut clean, replaced) = clean_pose(pose);
    let Quatf { x, y, z, w } = pose.orientation;
    if ![x, y, z, w].iter().all(|v| v.is_finite()) {
        clean.orientation = pose.orientation;
    }
    if panel {
        clean.position = pose.position;
    }
    (clean, replaced)
}

/// Makes a game's pose valid for OpenXR, which may refuse a rotation whose length is not 1. The
/// bool is true when a part was unusable and had to be replaced.
pub fn clean_pose(pose: Posef) -> (Posef, bool) {
    let Quatf { x, y, z, w } = pose.orientation;
    // In `f64` the squares of all finite `f32` values fit, large and small.
    let length = [x, y, z, w]
        .iter()
        .map(|&v| f64::from(v) * f64::from(v))
        .sum::<f64>()
        .sqrt();
    let rotation_ok = length.is_finite() && length > 0.0;
    let orientation = if rotation_ok {
        let unit = |v: f32| (f64::from(v) / length) as f32;
        Quatf {
            x: unit(x),
            y: unit(y),
            z: unit(z),
            w: unit(w),
        }
    } else {
        Quatf::IDENTITY
    };

    let p = pose.position;
    let position_ok = [p.x, p.y, p.z].iter().all(|v| v.is_finite());
    let position = if position_ok { p } else { Vector3f::default() };
    (
        Posef {
            orientation,
            position,
        },
        !(rotation_ok && position_ok),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::{null, null_mut, without_provenance_mut};

    fn handle(n: usize) -> SwapChain {
        without_provenance_mut(n)
    }

    fn eye_fov() -> EyeFovBody {
        let rect = |x| Recti {
            pos: Vector2i { x, y: 2 },
            size: Sizei { w: 30, h: 40 },
        };
        let fov = |left| FovPort {
            up: 1.0,
            down: 1.1,
            left,
            right: 1.3,
        };
        let pose = |x| Posef {
            position: Vector3f { x, y: 5.0, z: 6.0 },
            ..Posef::IDENTITY
        };
        EyeFovBody {
            color: [handle(0x10), handle(0x20)],
            viewport: [rect(1), rect(31)],
            fov: [fov(1.2), fov(0.9)],
            render_pose: [pose(-0.03), pose(0.03)],
            sample_time: 7.0,
        }
    }

    fn eye_fov_depth(depth: SwapChain) -> EyeFovDepthBody {
        EyeFovDepthBody {
            eye_fov: eye_fov(),
            depth: [depth, null_mut()],
            projection: TimewarpProjectionDesc::default(),
        }
    }

    /// A layer in memory of exactly its size, as a game of SDK version `minor` lays it out.
    fn layer<B: Copy>(layer_type: i32, flags: u32, body: B, minor: u32) -> Vec<u8> {
        let start = if minor < 25 { 8 } else { 136 };
        let mut bytes = vec![0xAA; start + size_of::<B>()];
        bytes[..4].copy_from_slice(&layer_type.to_ne_bytes());
        bytes[4..8].copy_from_slice(&flags.to_ne_bytes());
        // SAFETY: the buffer has room for a `B` behind `start`.
        unsafe {
            bytes
                .as_mut_ptr()
                .add(start)
                .cast::<B>()
                .write_unaligned(body)
        };
        bytes
    }

    /// Reads one layer with [`read_list`].
    fn item(bytes: &[u8], minor: u32) -> Result<Option<Layer>, OvrResult> {
        let ptr = bytes.as_ptr().cast::<LayerHeader>();
        // SAFETY: the list and its layer live until the end of this function.
        unsafe { read_list(&ptr, 1, minor) }?.next().unwrap()
    }

    fn shape(bytes: &[u8], minor: u32) -> Shape {
        item(bytes, minor).unwrap().unwrap().shape
    }

    /// The parts of a layer that do not depend on its shape.
    fn plain(layer_type: i32, color: [SwapChain; 2], shape: Shape) -> Layer {
        Layer {
            layer_type,
            high_quality: false,
            bottom_left: false,
            head_locked: false,
            color,
            depth: None,
            shape,
            pose_replaced: false,
        }
    }

    fn eye_shape() -> Shape {
        let body = eye_fov();
        Shape::Eye {
            viewport: body.viewport,
            fov: body.fov,
            pose: body.render_pose,
            projection: TimewarpProjectionDesc::default(),
            octilinear: None,
        }
    }

    #[test]
    fn a_layer_without_its_poses() {
        let of = |body: EyeFovBody| {
            let bytes = layer(LAYER_EYE_FOV, 0, body, 64);
            item(&bytes, 64).unwrap().unwrap()
        };
        let first = of(eye_fov());
        let mut body = eye_fov();
        body.render_pose[1].position.x = 9.0;
        let moved = of(body);
        assert_ne!(first, moved);
        assert_eq!(first.without_poses(), moved.without_poses());

        body.viewport[1].size.w = 31;
        assert_ne!(first.without_poses(), of(body).without_poses());
    }

    fn multires(layout: i32) -> MultiresBody {
        let part = |warp_left| Octilinear {
            warp_left,
            size_down: 9.0,
            ..Default::default()
        };
        MultiresBody {
            eye_fov: eye_fov(),
            layout,
            octilinear: [part(0.3), part(0.4)],
        }
    }

    fn matrix() -> EyeMatrixBody {
        let EyeFovBody {
            color,
            viewport,
            render_pose,
            sample_time,
            ..
        } = eye_fov();
        let matrix = |v| Matrix4f { m: [[v; 4]; 4] };
        EyeMatrixBody {
            color,
            viewport,
            render_pose,
            matrix: [matrix(2.0), matrix(3.0)],
            sample_time,
        }
    }

    fn direct() -> DirectBody {
        DirectBody {
            color: eye_fov().color,
            viewport: eye_fov().viewport,
        }
    }

    fn quad() -> QuadBody {
        QuadBody {
            color: handle(0x10),
            viewport: eye_fov().viewport[0],
            pose: eye_fov().render_pose[0],
            size: Vector2f { x: 1.5, y: -2.5 },
        }
    }

    fn cylinder() -> CylinderBody {
        CylinderBody {
            color: handle(0x10),
            viewport: eye_fov().viewport[0],
            pose: eye_fov().render_pose[0],
            radius: 2.0,
            angle: 3.0,
            aspect: 1.5,
        }
    }

    fn cube() -> CubeBody {
        CubeBody {
            orientation: Quatf {
                x: 1.0,
                w: 0.0,
                ..Quatf::IDENTITY
            },
            color: handle(0x10),
        }
    }

    #[test]
    fn every_type() {
        let two = eye_fov().color;
        let one = [handle(0x10); 2];
        for minor in [24, 25, 64] {
            assert_eq!(
                item(&layer(1, 0, eye_fov(), minor), minor),
                Ok(Some(plain(1, two, eye_shape())))
            );

            let projection = TimewarpProjectionDesc {
                projection22: 1.0,
                projection23: 2.0,
                projection32: 3.0,
            };
            let mut body = eye_fov_depth(handle(0x30));
            body.projection = projection;
            let mut expected = plain(2, two, eye_shape());
            expected.depth = Some([handle(0x30); 2]);
            let Shape::Eye { projection: p, .. } = &mut expected.shape else {
                unreachable!()
            };
            *p = projection;
            assert_eq!(item(&layer(2, 0, body, minor), minor), Ok(Some(expected)));
            body.depth[1] = handle(0x40);
            expected.depth = Some(body.depth);
            assert_eq!(item(&layer(2, 0, body, minor), minor), Ok(Some(expected)));

            let QuadBody {
                viewport,
                pose,
                size,
                ..
            } = quad();
            assert_eq!(
                item(&layer(3, 0, quad(), minor), minor),
                Ok(Some(plain(
                    3,
                    one,
                    Shape::Quad {
                        viewport,
                        pose,
                        size
                    }
                )))
            );

            let body = matrix();
            assert_eq!(
                item(&layer(5, 0, body, minor), minor),
                Ok(Some(plain(
                    5,
                    two,
                    Shape::Matrix {
                        viewport: body.viewport,
                        pose: body.render_pose,
                        matrix: body.matrix,
                    }
                )))
            );

            let DirectBody { viewport, .. } = direct();
            let mut expected = plain(6, two, Shape::Direct { viewport });
            expected.head_locked = true;
            assert_eq!(
                item(&layer(6, 0, direct(), minor), minor),
                Ok(Some(expected))
            );

            let mut expected = plain(7, two, eye_shape());
            for layout in [0, 2] {
                assert_eq!(
                    item(&layer(7, 0, multires(layout), minor), minor),
                    Ok(Some(expected))
                );
            }
            let Shape::Eye { octilinear, .. } = &mut expected.shape else {
                unreachable!()
            };
            *octilinear = Some(multires(1).octilinear);
            assert_eq!(
                item(&layer(7, 0, multires(1), minor), minor),
                Ok(Some(expected))
            );

            let orientation = cube().orientation;
            assert_eq!(
                item(&layer(10, 0, cube(), minor), minor),
                Ok(Some(plain(10, one, Shape::Cube { orientation })))
            );
        }

        for minor in [25, 64] {
            let CylinderBody {
                viewport,
                pose,
                radius,
                angle,
                aspect,
                ..
            } = cylinder();
            assert_eq!(
                item(&layer(8, 0, cylinder(), minor), minor),
                Ok(Some(plain(
                    8,
                    one,
                    Shape::Cylinder {
                        viewport,
                        pose,
                        radius,
                        angle,
                        aspect,
                    }
                )))
            );
        }
        assert_eq!(item(&layer(8, 0, cylinder(), 24), 24), Err(-1005));
    }

    #[test]
    fn empty_and_refused_types() {
        // Only the 8 bytes that every layer has, so nothing behind them may be read.
        let read = |layer_type| item(&layer(layer_type, 0, (), 24), 24);
        for layer_type in [i32::MIN, -1, 0, 14, i32::MAX] {
            assert_eq!(read(layer_type), Ok(None));
        }
        for layer_type in [4, 9, 11, 12, 13] {
            assert_eq!(read(layer_type), Err(-1005));
        }
    }

    #[test]
    fn null_textures() {
        for minor in [24, 64] {
            // The colour is the first field of every body but the cube's.
            let without = |bytes: Vec<u8>, eye: usize| {
                let mut bytes = bytes;
                let at = if minor < 25 { 8 } else { 136 } + eye * 8;
                bytes[at..at + 8].fill(0);
                bytes
            };
            for (bytes, two_eyes) in [
                (layer(1, 0, eye_fov(), minor), true),
                (layer(2, 0, eye_fov_depth(handle(0x30)), minor), true),
                (layer(3, 0, quad(), minor), false),
                (layer(5, 0, matrix(), minor), true),
                (layer(6, 0, direct(), minor), true),
                (layer(7, 0, multires(1), minor), true),
                (layer(8, 0, cylinder(), minor), false),
            ] {
                assert_eq!(item(&without(bytes.clone(), 0), minor), Err(-1005));
                if two_eyes {
                    let read = item(&without(bytes, 1), minor).unwrap().unwrap();
                    assert_eq!(read.color, [handle(0x10); 2]);
                }
            }
            let mut body = cube();
            body.color = null_mut();
            assert_eq!(item(&layer(10, 0, body, minor), minor), Err(-1005));
            let body = eye_fov_depth(null_mut());
            assert_eq!(item(&layer(2, 0, body, minor), minor), Err(-1005));
        }
    }

    #[test]
    fn layer_flags() {
        let read = |flags| {
            let layer = item(&layer(3, flags, quad(), 64), 64).unwrap().unwrap();
            (layer.high_quality, layer.bottom_left, layer.head_locked)
        };
        assert_eq!(read(LAYER_FLAG_HIGH_QUALITY), (true, false, false));
        assert_eq!(read(LAYER_FLAG_BOTTOM_LEFT), (false, true, false));
        assert_eq!(read(LAYER_FLAG_HEAD_LOCKED), (false, false, true));
        assert_eq!(read(!7), (false, false, false));

        let cube = |flags| item(&layer(10, flags, cube(), 64), 64);
        assert_eq!(cube(LAYER_FLAG_BOTTOM_LEFT), Err(-1005));
        assert!(cube(LAYER_FLAG_HEAD_LOCKED).unwrap().unwrap().head_locked);
    }

    #[test]
    fn cylinder_numbers() {
        let read = |radius, angle, aspect| {
            let body = CylinderBody {
                radius,
                angle,
                aspect,
                ..cylinder()
            };
            item(&layer(8, 0, body, 64), 64).map(|_| ())
        };
        assert_eq!(read(0.1, 6.2, 0.1), Ok(()));
        for bad in [f32::NAN, 0.0, -1.0] {
            assert_eq!(read(bad, 3.0, 1.5), Err(-1005));
            assert_eq!(read(2.0, bad, 1.5), Err(-1005));
            assert_eq!(read(2.0, 3.0, bad), Err(-1005));
        }
        assert_eq!(read(2.0, TAU, 1.5), Err(-1005));
    }

    #[test]
    fn poses_are_cleaned() {
        let zero = Posef::default();
        let replaced = |bytes: &[u8]| item(bytes, 64).unwrap().unwrap().pose_replaced;

        let mut body = eye_fov();
        body.render_pose[1] = zero;
        let bytes = layer(1, 0, body, 64);
        assert!(replaced(&bytes));
        let Shape::Eye { pose, .. } = shape(&bytes, 64) else {
            panic!()
        };
        assert_eq!(pose, [eye_fov().render_pose[0], Posef::IDENTITY]);

        let mut body = matrix();
        body.render_pose[0] = zero;
        assert!(replaced(&layer(5, 0, body, 64)));
        assert!(replaced(&layer(
            3,
            0,
            QuadBody {
                pose: zero,
                ..quad()
            },
            64
        )));
        assert!(replaced(&layer(
            8,
            0,
            CylinderBody {
                pose: zero,
                ..cylinder()
            },
            64
        )));

        let mut body = cube();
        body.orientation = Quatf::default();
        let bytes = layer(10, 0, body, 64);
        assert!(replaced(&bytes));
        let orientation = Quatf::IDENTITY;
        assert_eq!(shape(&bytes, 64), Shape::Cube { orientation });
        // A rotation that only has the wrong length is no replacement.
        body.orientation.w = 2.0;
        let bytes = layer(10, 0, body, 64);
        assert!(!replaced(&bytes));
        assert_eq!(shape(&bytes, 64), Shape::Cube { orientation });
    }

    #[test]
    fn a_pose_that_is_no_number_stays() {
        let read = |bytes: &[u8]| {
            let layer = item(bytes, 64).unwrap().unwrap();
            assert!(layer.pose_replaced);
            layer.shape
        };
        let good = eye_fov().render_pose[0];
        for bad in [f32::NAN, f32::INFINITY] {
            let rotation = Posef {
                orientation: Quatf {
                    x: bad,
                    ..Quatf::IDENTITY
                },
                ..good
            };
            let mut position = good;
            position.position.y = bad;

            let mut eye = eye_fov();
            eye.render_pose[1] = rotation;
            let mut of_matrix = matrix();
            of_matrix.render_pose[1] = rotation;
            for shape in [
                read(&layer(1, 0, eye, 64)),
                read(&layer(5, 0, of_matrix, 64)),
            ] {
                let (Shape::Eye { pose, .. } | Shape::Matrix { pose, .. }) = shape else {
                    panic!()
                };
                assert_eq!(pose[0], good);
                assert!(!pose[1].orientation.x.is_finite());
            }
            // The place of an eye is not needed for its picture.
            eye.render_pose[1] = position;
            let Shape::Eye { pose, .. } = read(&layer(1, 0, eye, 64)) else {
                panic!()
            };
            assert_eq!(pose, [good, Posef::IDENTITY]);

            for pose in [rotation, position] {
                for shape in [
                    read(&layer(3, 0, QuadBody { pose, ..quad() }, 64)),
                    read(&layer(8, 0, CylinderBody { pose, ..cylinder() }, 64)),
                ] {
                    let (Shape::Quad { pose: read, .. } | Shape::Cylinder { pose: read, .. }) =
                        shape
                    else {
                        panic!()
                    };
                    assert_eq!(
                        (read.orientation.x.is_finite(), read.position.y.is_finite()),
                        (pose.orientation.x.is_finite(), pose.position.y.is_finite())
                    );
                }
            }

            let mut body = cube();
            body.orientation = rotation.orientation;
            let Shape::Cube { orientation } = read(&layer(10, 0, body, 64)) else {
                panic!()
            };
            assert!(!orientation.x.is_finite());
        }
    }

    #[test]
    fn list_is_read_one_layer_at_a_time() {
        let good = layer(1, 0, eye_fov(), 64);
        let bad = layer(4, 0, (), 64);
        let mut ptrs = vec![good.as_ptr().cast::<LayerHeader>(), bad.as_ptr().cast()];
        // SAFETY: the list and its layers outlive the iterator.
        let mut layers = unsafe { read_list(ptrs.as_ptr(), 2, 64) }.unwrap();
        let first = plain(1, eye_fov().color, eye_shape());
        assert_eq!(layers.next(), Some(Ok(Some(first))));
        assert_eq!(layers.next(), Some(Err(-1005)));
        assert_eq!(layers.next(), None);

        // The 17th layer is never looked at.
        ptrs = vec![null(); 15];
        ptrs.extend([good.as_ptr().cast(), bad.as_ptr().cast()]);
        // SAFETY: as above.
        let layers = unsafe { read_list(ptrs.as_ptr(), 17, 64) }.unwrap();
        let layers = layers.collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(layers.len(), 16);
        assert_eq!((layers[14], layers[15]), (None, Some(first)));
    }

    #[test]
    fn list_without_pointer() {
        // SAFETY: NULL is allowed for every count.
        let count = |count| unsafe { read_list(null(), count, 64) }.map(Iterator::count);
        assert_eq!(count(0), Ok(0));
        assert_eq!(count(1), Err(-1005));
        assert_eq!(count(17), Err(-1005));
    }

    fn pose(q: [f32; 4], p: [f32; 3]) -> Posef {
        let ([x, y, z, w], [px, py, pz]) = (q, p);
        Posef {
            orientation: Quatf { x, y, z, w },
            position: Vector3f {
                x: px,
                y: py,
                z: pz,
            },
        }
    }

    #[test]
    fn usable_poses_are_normalised() {
        let unit = pose([0.0, 0.6, 0.0, 0.8], [1.0, 2.0, 3.0]);
        for scale in [1.0, 1.02, 0.5, 1e-30, 1e38] {
            let (clean, replaced) =
                clean_pose(pose([0.0, 0.6 * scale, 0.0, 0.8 * scale], [1.0, 2.0, 3.0]));
            assert!(!replaced);
            assert_eq!(clean.position, unit.position);
            assert!((clean.orientation.y - 0.6).abs() < 1e-6, "{clean:?}");
            assert!((clean.orientation.w - 0.8).abs() < 1e-6, "{clean:?}");
        }
    }

    #[test]
    fn unusable_parts_are_replaced() {
        assert_eq!(
            clean_pose(pose([0.0; 4], [0.0; 3])),
            (Posef::IDENTITY, true)
        );
        for bad in [f32::NAN, f32::INFINITY] {
            assert_eq!(
                clean_pose(pose([bad, 0.0, 0.0, 1.0], [1.0, 2.0, 3.0])),
                (pose([0.0, 0.0, 0.0, 1.0], [1.0, 2.0, 3.0]), true)
            );
            assert_eq!(
                clean_pose(pose([0.0, 1.0, 0.0, 0.0], [1.0, bad, 3.0])),
                (pose([0.0, 1.0, 0.0, 0.0], [0.0; 3]), true)
            );
        }
    }
}
