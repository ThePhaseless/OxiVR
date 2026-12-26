//! Reading a game's layer list, and cleaning the poses in it for OpenXR.

use crate::abi::*;

/// `ovrMaxLayerCount`
const MAX_LAYERS: usize = 16;

/// An EyeFov or EyeFovDepth layer. The numbers are the game's own and still unchecked: the
/// viewport goes through [`crate::textures::clip_viewport`], the poses through [`clean_pose`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EyeLayer {
    /// Never NULL, but not known to be living chains.
    pub textures: [SwapChain; 2],
    pub viewport: [Recti; 2],
    pub fov: [FovPort; 2],
    pub render_pose: [Posef; 2],
    pub head_locked: bool,
}

/// Reads the layers of one frame; `None` is an entry that shows nothing.
///
/// # Safety
///
/// `ptrs` is NULL or points to `count` pointers. Each of the first 16 is NULL or points to a
/// layer of the size that LibOVR defines for its type and for SDK version `minor`.
pub unsafe fn read(
    ptrs: *const *const LayerHeader,
    count: u32,
    minor: u32,
) -> Result<Vec<Option<EyeLayer>>, OvrResult> {
    if count == 0 {
        return Ok(Vec::new());
    }
    if ptrs.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    (0..MAX_LAYERS.min(count as usize))
        // SAFETY: the index is below `count`; the caller vouches for the list and its layers.
        .map(|i| unsafe { read_layer(ptrs.add(i).read_unaligned().cast(), minor) })
        .collect()
}

/// # Safety
///
/// `layer` is NULL or points to a layer as described at [`read`].
unsafe fn read_layer(layer: *const u8, minor: u32) -> Result<Option<EyeLayer>, OvrResult> {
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
    let body_offset = if minor < 25 {
        8
    } else {
        size_of::<LayerHeader>()
    };
    let body = match layer_type {
        LAYER_EYE_FOV => {
            // SAFETY: an EyeFov layer has this body behind its header.
            unsafe { layer.add(body_offset).cast::<EyeFovBody>().read_unaligned() }
        }
        LAYER_EYE_FOV_DEPTH => {
            // SAFETY: an EyeFovDepth layer has this body behind its header.
            let body = unsafe {
                layer
                    .add(body_offset)
                    .cast::<EyeFovDepthBody>()
                    .read_unaligned()
            };
            if body.depth[0].is_null() {
                return Err(ERROR_INVALID_PARAMETER);
            }
            body.eye_fov
        }
        LAYER_QUAD | LAYER_EYE_MATRIX | LAYER_EYE_FOV_MULTIRES | LAYER_CYLINDER | LAYER_CUBE => {
            return Err(ERROR_UNSUPPORTED);
        }
        4 | 6 | 9 | 11..=13 => return Err(ERROR_INVALID_PARAMETER),
        _ => return Ok(None),
    };

    let [left, right] = body.color;
    if left.is_null() {
        return Err(ERROR_INVALID_PARAMETER);
    }
    if flags & LAYER_FLAG_BOTTOM_LEFT != 0 {
        return Err(ERROR_UNSUPPORTED);
    }
    Ok(Some(EyeLayer {
        textures: [left, if right.is_null() { left } else { right }],
        viewport: body.viewport,
        fov: body.fov,
        render_pose: body.render_pose,
        head_locked: flags & LAYER_FLAG_HEAD_LOCKED != 0,
    }))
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

    fn read_all(layers: &[Vec<u8>], minor: u32) -> Result<Vec<Option<EyeLayer>>, i32> {
        let ptrs: Vec<*const LayerHeader> = layers
            .iter()
            .map(|bytes| match bytes.len() {
                0 => null(),
                _ => bytes.as_ptr().cast(),
            })
            .collect();
        // SAFETY: the list and its layers live until the end of this function.
        unsafe { read(ptrs.as_ptr(), ptrs.len() as u32, minor) }
    }

    fn read_one(bytes: Vec<u8>, minor: u32) -> Result<Option<EyeLayer>, i32> {
        read_all(&[bytes], minor).map(|layers| layers[0])
    }

    /// What [`eye_fov`] reads as.
    fn expected() -> EyeLayer {
        let body = eye_fov();
        EyeLayer {
            textures: body.color,
            viewport: body.viewport,
            fov: body.fov,
            render_pose: body.render_pose,
            head_locked: false,
        }
    }

    #[test]
    fn eye_layers_of_both_header_sizes() {
        for minor in [24, 25, 64] {
            assert_eq!(
                read_one(layer(1, LAYER_FLAG_HIGH_QUALITY, eye_fov(), minor), minor),
                Ok(Some(expected()))
            );
            assert_eq!(
                read_one(layer(2, 0, eye_fov_depth(handle(0x30)), minor), minor),
                Ok(Some(expected()))
            );
            assert_eq!(
                read_one(layer(2, 0, eye_fov_depth(null_mut()), minor), minor),
                Err(-1005)
            );
        }
    }

    #[test]
    fn missing_textures() {
        for minor in [24, 64] {
            let mut body = eye_fov();
            body.color[1] = null_mut();
            let read = read_one(layer(1, 0, body, minor), minor).unwrap().unwrap();
            assert_eq!(read.textures, [handle(0x10); 2]);
            body.color = [null_mut(), handle(0x20)];
            assert_eq!(read_one(layer(1, 0, body, minor), minor), Err(-1005));
        }
    }

    #[test]
    fn flags() {
        assert_eq!(
            read_one(layer(1, LAYER_FLAG_BOTTOM_LEFT, eye_fov(), 64), 64),
            Err(-1009)
        );
        let read = read_one(layer(1, LAYER_FLAG_HEAD_LOCKED, eye_fov(), 64), 64);
        assert!(read.unwrap().unwrap().head_locked);
    }

    #[test]
    fn other_types() {
        // Only the 8 bytes that every layer has, so nothing behind them may be read.
        let read = |layer_type| read_one(layer(layer_type, 0, (), 24), 24);
        for layer_type in [i32::MIN, -1, 0, 14, i32::MAX] {
            assert_eq!(read(layer_type), Ok(None));
        }
        for layer_type in [3, 5, 7, 8, 10] {
            assert_eq!(read(layer_type), Err(-1009));
        }
        for layer_type in [4, 6, 9, 11, 12, 13] {
            assert_eq!(read(layer_type), Err(-1005));
        }
    }

    #[test]
    fn null_list() {
        // SAFETY: NULL is allowed for every count.
        let read = |count| unsafe { read(null(), count, 64) };
        assert_eq!(read(0), Ok(vec![]));
        assert_eq!(read(1), Err(-1005));
        assert_eq!(read(17), Err(-1005));
    }

    #[test]
    fn at_most_16_entries() {
        let mut layers = vec![Vec::new(); 17];
        layers[15] = layer(1, 0, eye_fov(), 64);
        layers[16] = layer(4, 0, (), 64);
        let read = read_all(&layers, 64).unwrap();
        assert_eq!(read.len(), 16);
        assert_eq!(read[14], None);
        assert_eq!(read[15], Some(expected()));
        assert_eq!(read_all(&layers[1..], 64), Err(-1005));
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
