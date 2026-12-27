//! Geometry of the composed picture: the view of the output and the numbers of each draw.
//!
//! `compose.hlsl` in the DLL does the rest for each pixel. `shade` in the tests follows it line by
//! line, so a change in one of them belongs in the other too.

use crate::abi::*;
use crate::layers::{Layer, Shape};
use crate::optics::texture_size;
use crate::tracking::rotate;

/// The output keeps the density of the game's picture down to this part of the recommended one.
const SHARP_ENOUGH: f32 = 0.95;

/// Beside other layers, up to this many times the recommended density. A scene with a narrow view
/// would otherwise make the whole output as dense as itself.
const TOO_DENSE: f32 = 2.5;

/// Output textures grow in steps of this many pixels.
const STEP: i32 = 256;

// `Constants::kind`
pub const KIND_EYE: u32 = 0;
pub const KIND_OCTILINEAR: u32 = 1;
pub const KIND_MATRIX: u32 = 2;
pub const KIND_QUAD: u32 = 3;
pub const KIND_CYLINDER: u32 = 4;
pub const KIND_CUBE: u32 = 5;

// `Constants::distance_from`
/// The place where the ray meets the panel.
pub const DISTANCE_RAY: u32 = 0;
pub const DISTANCE_DEPTH: u32 = 1;
/// A multisampled depth texture. Only the DLL knows the texture, so it sets this one.
pub const DISTANCE_DEPTH_MS: u32 = 2;
/// In front of everything.
pub const DISTANCE_NEAREST: u32 = 3;
/// 100 m away.
pub const DISTANCE_FARTHEST: u32 = 4;
/// A depth texture with 24 raw bits. Only the DLL knows the texture, so it sets this one.
pub const DISTANCE_DEPTH_24: u32 = 5;

/// A layer with the sizes of its textures, which are never empty.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub layer: Layer,
    pub color: [Sizei; 2],
    /// Unused without a depth texture.
    pub depth: [Sizei; 2],
}

/// What one eye of a picture sees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub pose: Posef,
    pub fov: FovPort,
    pub size: Sizei,
}

/// The viewer in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eyes {
    /// In the space of the output: the identity when every layer is head-locked.
    pub head: Posef,
    /// `HmdToEyePose` of this frame. Like in the original, the game decides only the position; the
    /// rotation is the one that it got from us.
    pub offsets: [Posef; 2],
    /// `HmdSpaceToWorldScaleInMeters`. A number that is not positive and finite counts as 1.
    pub world_scale: f32,
    /// `HmdDesc::default_eye_fov`
    pub fov: [FovPort; 2],
    /// Recommended pixels per tangent.
    pub density: Vector2f,
    pub max_size: [Sizei; 2],
}

/// `cbuffer Layer` of the shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Constants {
    /// Columns 0 to 2 turn a direction of the view into the layer's axes. Column 3 is the
    /// position of the eye there.
    pub ray: [[f32; 4]; 3],
    /// Its meaning depends on `kind`.
    pub map: [[f32; 4]; 3],
    /// The viewport as x, y, width and height in fractions of the texture.
    pub rect: [f32; 4],
    /// The same rectangle in fractions of the depth texture.
    pub depth_rect: [f32; 4],
    /// P22, P23, P32 and the world scale.
    pub projection: [f32; 4],
    pub kind: u32,
    pub bottom_left: u32,
    pub distance_from: u32,
    /// 1 leaves out the pixels that are too transparent to hide what is behind them.
    pub solid: u32,
}

const _: () = assert!(size_of::<Constants>() == 160);

/// One layer in the picture of one eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Draw {
    /// Index in the list of layers.
    pub layer: usize,
    pub constants: Constants,
    pub high_quality: bool,
    /// Takes part in the depth test.
    pub depth: bool,
}

pub fn all_head_locked(layers: &[Placed]) -> bool {
    !layers.is_empty() && layers.iter().all(|placed| placed.layer.head_locked)
}

/// Layers hide each other by distance in frames with EyeFovDepth and in frames without EyeFov.
pub fn depth_test(layers: &[Placed]) -> bool {
    let has = |layer_type| {
        layers
            .iter()
            .any(|placed| placed.layer.layer_type == layer_type)
    };
    has(LAYER_EYE_FOV_DEPTH) || !has(LAYER_EYE_FOV)
}

/// The view of the output. It follows the first eye layer, so that layer goes through without
/// being resampled, unless its density is no good for the layers beside it.
pub fn output_view(layers: &[Placed], eye: usize, eyes: &Eyes) -> View {
    let (wanted, density, max) = (eyes.fov[eye], eyes.density, eyes.max_size[eye]);
    let limited = |size: Sizei| Sizei {
        w: size.w.min(max.w).max(1),
        h: size.h.min(max.h).max(1),
    };

    let base = layers.iter().find_map(|placed| match placed.layer.shape {
        Shape::Eye {
            viewport,
            fov,
            pose,
            octilinear,
            ..
        } => {
            let (size, fov) = (viewport[eye].size, fov[eye]);
            let usable = is_visible(viewport[eye])
                && is_rotation(pose[eye].orientation)
                && finite(&[fov.left, fov.right, fov.up, fov.down])
                && fov.left + fov.right > 0.0
                && fov.up + fov.down > 0.0;
            let pose = in_space(&placed.layer, pose[eye], eyes);
            usable.then_some((pose, fov, size, octilinear.is_some()))
        }
        _ => None,
    });
    let Some((pose, mut fov, own_size, octilinear)) = base else {
        return View {
            pose: transform(eyes.head, eyes.offsets[eye]),
            fov: wanted,
            size: limited(texture_size(density, wanted, 1.0)),
        };
    };

    // The pixels of an octilinear picture have no common density.
    let alone = layers.len() == 1;
    let own = Vector2f {
        x: own_size.w as f32 / (fov.left + fov.right),
        y: own_size.h as f32 / (fov.up + fov.down),
    };
    let fits =
        |own: f32, density: f32| (SHARP_ENOUGH * density..=TOO_DENSE * density).contains(&own);
    let keep = alone || (fits(own.x, density.x) && fits(own.y, density.y));
    let (density, mut size) = if !octilinear && keep {
        (own, own_size)
    } else {
        (density, texture_size(density, fov, 1.0))
    };

    // Panels reach beyond a scene with a narrow view. Whole pixels keep the scene on its grid.
    if !alone {
        let grow = |side: &mut f32, wanted: f32, density: f32, pixels: &mut i32| {
            let more = ((wanted - *side) * density - 0.001).ceil();
            if more > 0.0 {
                *side += more / density;
                *pixels = pixels.saturating_add(more as i32);
            }
        };
        grow(&mut fov.left, wanted.left, density.x, &mut size.w);
        grow(&mut fov.right, wanted.right, density.x, &mut size.w);
        grow(&mut fov.up, wanted.up, density.y, &mut size.h);
        grow(&mut fov.down, wanted.down, density.y, &mut size.h);
    }
    View {
        pose,
        fov,
        size: limited(size),
    }
}

/// The draws of one eye, bottom first. A layer that cannot be seen has none.
pub fn draws(layers: &[Placed], eye: usize, view: &View, eyes: &Eyes) -> Vec<Draw> {
    let tested = depth_test(layers);
    layers
        .iter()
        .enumerate()
        .filter_map(|(index, placed)| {
            let layer = &placed.layer;
            let constants = constants(placed, eye, view, eyes)?;
            Some(Draw {
                layer: index,
                constants,
                high_quality: layer.high_quality,
                depth: tested
                    && (layer.depth.is_some()
                        || matches!(constants.kind, KIND_QUAD | KIND_CYLINDER)),
            })
        })
        .collect()
}

/// `None` when the layer shows nothing to this eye. All bad numbers end here, not in the shader.
fn constants(placed: &Placed, eye: usize, view: &View, eyes: &Eyes) -> Option<Constants> {
    let layer = &placed.layer;
    let color = placed.color[eye];
    let mut projection = TimewarpProjectionDesc::default();

    let (kind, viewport, pose, map) = match layer.shape {
        Shape::Eye {
            viewport,
            fov,
            pose,
            projection: of_depth,
            octilinear,
        } => {
            projection = of_depth;
            let (kind, warp, sizes) = match octilinear.map(|both| both[eye]) {
                None => (KIND_EYE, [0.0; 4], [0.0; 4]),
                Some(o) => (
                    KIND_OCTILINEAR,
                    [o.warp_left, o.warp_right, o.warp_up, o.warp_down],
                    [
                        o.size_left / color.w as f32,
                        o.size_right / color.w as f32,
                        o.size_up / color.h as f32,
                        o.size_down / color.h as f32,
                    ],
                ),
            };
            let map = [eye_map(fov[eye])?, warp, sizes];
            (kind, Some(viewport[eye]), pose[eye], map)
        }
        Shape::Direct { viewport } => {
            let map = [eye_map(eyes.fov[eye])?, [0.0; 4], [0.0; 4]];
            (KIND_EYE, Some(viewport[eye]), eyes.offsets[eye], map)
        }
        Shape::Matrix {
            viewport,
            pose,
            matrix,
        } => {
            let [x, mut y, z, _] = matrix[eye].m;
            if layer.bottom_left {
                // The shader mirrors the row for the viewport. The matrix already gives the row in
                // memory, so it is mirrored once more here.
                y = std::array::from_fn(|i| z[i] - y[i]);
            }
            (KIND_MATRIX, Some(viewport[eye]), pose[eye], [x, y, z])
        }
        Shape::Quad {
            viewport,
            pose,
            size,
        } => {
            // A negative size mirrors the picture; NaN fails both comparisons.
            if !(size.x.abs() > 0.0 && size.y.abs() > 0.0) {
                return None;
            }
            let map = [[size.x, size.y, 0.0, 0.0], [0.0; 4], [0.0; 4]];
            (KIND_QUAD, Some(viewport), pose, map)
        }
        Shape::Cylinder {
            viewport,
            pose,
            radius,
            angle,
            aspect,
        } => {
            let height = radius * angle / aspect;
            if height == 0.0 {
                return None;
            }
            let map = [[radius, angle, height, 0.0], [0.0; 4], [0.0; 4]];
            (KIND_CYLINDER, Some(viewport), pose, map)
        }
        Shape::Cube { orientation } => {
            let pose = Posef {
                orientation,
                ..Posef::IDENTITY
            };
            (KIND_CUBE, None, pose, [[0.0; 4]; 3])
        }
    };
    if !viewport.is_none_or(is_visible) || (kind != KIND_QUAD && !finite(map.as_flattened())) {
        return None;
    }
    let Vector3f { x, y, z } = pose.position;
    if !is_rotation(pose.orientation)
        || (matches!(kind, KIND_QUAD | KIND_CYLINDER) && !finite(&[x, y, z]))
    {
        return None;
    }

    let viewport = viewport.unwrap_or_default();
    let TimewarpProjectionDesc {
        projection22,
        projection23,
        projection32,
    } = projection;
    let elements = [projection22, projection23, projection32];
    let distance_from = match kind {
        KIND_QUAD | KIND_CYLINDER if layer.head_locked => DISTANCE_NEAREST,
        KIND_QUAD | KIND_CYLINDER => DISTANCE_RAY,
        // The original divides 0 by 0 here, and its `min(NaN, 1)` is 1.
        _ if layer.depth.is_some() && finite(&elements) && elements != [0.0; 3] => DISTANCE_DEPTH,
        _ => DISTANCE_FARTHEST,
    };
    let world_scale = if eyes.world_scale.is_finite() && eyes.world_scale > 0.0 {
        eyes.world_scale
    } else {
        1.0
    };
    Some(Constants {
        ray: ray(in_space(layer, pose, eyes), eye, view, eyes),
        map,
        rect: fractions(viewport, color),
        depth_rect: if layer.depth.is_some() {
            fractions(viewport, placed.depth[eye])
        } else {
            [0.0; 4]
        },
        projection: [projection22, projection23, projection32, world_scale],
        kind,
        bottom_left: layer.bottom_left.into(),
        distance_from,
        solid: 0,
    })
}

fn is_visible(viewport: Recti) -> bool {
    viewport.size.w > 0 && viewport.size.h > 0
}

fn finite(numbers: &[f32]) -> bool {
    numbers.iter().all(|v| v.is_finite())
}

fn is_rotation(q: Quatf) -> bool {
    finite(&[q.x, q.y, q.z, q.w])
}

/// The first row of `Constants::map` for a picture with this view.
fn eye_map(fov: FovPort) -> Option<[f32; 4]> {
    let (width, height) = (fov.left + fov.right, fov.up + fov.down);
    (width != 0.0 && height != 0.0).then_some([fov.left, width, fov.up, height])
}

fn fractions(rect: Recti, of: Sizei) -> [f32; 4] {
    let (w, h) = (of.w as f32, of.h as f32);
    [
        rect.pos.x as f32 / w,
        rect.pos.y as f32 / h,
        rect.size.w as f32 / w,
        rect.size.h as f32 / h,
    ]
}

/// `Constants::ray` for a layer with this pose.
fn ray(layer: Posef, eye: usize, view: &View, eyes: &Eyes) -> [[f32; 4]; 3] {
    let into_layer = conjugate(layer.orientation);
    let axis = |x, y, z| {
        let turned = rotate(view.pose.orientation, Vector3f { x, y, z });
        rotate(into_layer, turned)
    };
    let columns = [
        axis(1.0, 0.0, 0.0),
        axis(0.0, 1.0, 0.0),
        axis(0.0, 0.0, 1.0),
        // The view may have the older pose of the scene; panels are seen from where the eye is now.
        rotate(
            into_layer,
            minus(
                transform(eyes.head, eyes.offsets[eye]).position,
                layer.position,
            ),
        ),
    ];
    [
        columns.map(|v| v.x),
        columns.map(|v| v.y),
        columns.map(|v| v.z),
    ]
}

/// The pose of a layer in the space of the output.
fn in_space(layer: &Layer, pose: Posef, eyes: &Eyes) -> Posef {
    if layer.head_locked {
        transform(eyes.head, pose)
    } else {
        pose
    }
}

/// `child` is relative to `parent`; the result is not.
pub fn transform(parent: Posef, child: Posef) -> Posef {
    let (a, b) = (parent.orientation, child.orientation);
    let moved = rotate(a, child.position);
    Posef {
        orientation: Quatf {
            x: a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
            y: a.w * b.y - a.x * b.z + a.y * b.w + a.z * b.x,
            z: a.w * b.z + a.x * b.y - a.y * b.x + a.z * b.w,
            w: a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
        },
        position: Vector3f {
            x: parent.position.x + moved.x,
            y: parent.position.y + moved.y,
            z: parent.position.z + moved.z,
        },
    }
}

pub(crate) fn conjugate(q: Quatf) -> Quatf {
    Quatf {
        x: -q.x,
        y: -q.y,
        z: -q.z,
        w: q.w,
    }
}

fn minus(a: Vector3f, b: Vector3f) -> Vector3f {
    Vector3f {
        x: a.x - b.x,
        y: a.y - b.y,
        z: a.z - b.z,
    }
}

/// The parts of a mirror texture: the eye, its rectangle and what it shows there. Each picture
/// fills its part; what does not fit is cut.
pub fn mirror_views(size: Sizei, options: u32, eyes: &Eyes) -> Vec<(usize, Recti, View)> {
    let part = |eye: usize, x: i32, w: i32| {
        let mut fov = eyes.fov[eye];
        if options & (MIRROR_FORCE_SYMMETRIC_FOV | MIRROR_POST_DISTORTION)
            == MIRROR_FORCE_SYMMETRIC_FOV
        {
            fov.up = fov.up.min(fov.down);
            fov.down = fov.up;
            fov.left = fov.left.min(fov.right);
            fov.right = fov.left;
        }
        let wanted = w as f32 / size.h as f32;
        let own = (fov.left + fov.right) / (fov.up + fov.down);
        if own > wanted {
            fov.left *= wanted / own;
            fov.right *= wanted / own;
        } else {
            fov.up *= own / wanted;
            fov.down *= own / wanted;
        }
        let size = Sizei { w, h: size.h };
        let rect = Recti {
            pos: Vector2i { x, y: 0 },
            size,
        };
        let pose = transform(eyes.head, eyes.offsets[eye]);
        (eye, rect, View { pose, fov, size })
    };

    let only = |flag| options & flag != 0;
    match (only(MIRROR_LEFT_EYE_ONLY), only(MIRROR_RIGHT_EYE_ONLY)) {
        (true, true) => Vec::new(),
        (true, false) => vec![part(0, 0, size.w)],
        (false, true) => vec![part(1, 0, size.w)],
        (false, false) => {
            let half = size.w / 2;
            vec![part(0, 0, half), part(1, half, size.w - half)]
        }
    }
}

/// The size of the output textures. A game that changes its viewport step by step gets a new
/// swapchain only now and then.
pub fn capacity(old: Sizei, wanted: Sizei, max: Sizei) -> Sizei {
    if old.w >= wanted.w && old.h >= wanted.h {
        return old;
    }
    if old == Sizei::default() {
        return wanted;
    }
    let grow =
        |old: i32, wanted: i32, max: i32| old.max((wanted + STEP - 1) / STEP * STEP).min(max);
    Sizei {
        w: grow(old.w, wanted.w, max.w),
        h: grow(old.h, wanted.h, max.h),
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, PI};
    use std::ptr::null_mut;

    use super::*;

    /// The depth buffer ends here, in metres.
    const FARTHEST: f32 = 100.0;

    const TEXTURE: Sizei = Sizei { w: 1000, h: 800 };
    const FULL: Recti = rect(0, 0, 1000, 800);
    const SQUARE: FovPort = fov(1.0, 1.0, 1.0, 1.0);
    const LEFT: FovPort = fov(1.1, 1.2, 1.3, 0.9);
    const RIGHT: FovPort = fov(1.1, 1.2, 0.9, 1.3);

    const fn vec3(x: f32, y: f32, z: f32) -> Vector3f {
        Vector3f { x, y, z }
    }

    const fn rect(x: i32, y: i32, w: i32, h: i32) -> Recti {
        Recti {
            pos: Vector2i { x, y },
            size: Sizei { w, h },
        }
    }

    const fn fov(up: f32, down: f32, left: f32, right: f32) -> FovPort {
        FovPort {
            up,
            down,
            left,
            right,
        }
    }

    const fn at(x: f32, y: f32, z: f32) -> Posef {
        Posef {
            orientation: Quatf::IDENTITY,
            position: vec3(x, y, z),
        }
    }

    /// A turn about the vertical axis in degrees, positive to the left.
    fn yaw(degrees: f32) -> Quatf {
        let (y, w) = (degrees.to_radians() / 2.0).sin_cos();
        Quatf {
            y,
            w,
            ..Default::default()
        }
    }

    /// A turn about the X axis in degrees, positive upwards.
    fn pitch(degrees: f32) -> Quatf {
        let (x, w) = (degrees.to_radians() / 2.0).sin_cos();
        Quatf {
            x,
            w,
            ..Default::default()
        }
    }

    fn turned(orientation: Quatf) -> Posef {
        Posef {
            orientation,
            ..Posef::IDENTITY
        }
    }

    fn eyes() -> Eyes {
        Eyes {
            head: Posef::IDENTITY,
            offsets: [at(-0.03, 0.0, 0.0), at(0.03, 0.0, 0.0)],
            world_scale: 1.0,
            fov: [LEFT, RIGHT],
            density: Vector2f { x: 400.0, y: 400.0 },
            max_size: [Sizei { w: 4096, h: 4096 }; 2],
        }
    }

    fn placed(layer_type: i32, shape: Shape) -> Placed {
        Placed {
            layer: Layer {
                layer_type,
                high_quality: false,
                bottom_left: false,
                head_locked: false,
                color: [null_mut(); 2],
                depth: None,
                shape,
                pose_replaced: false,
            },
            color: [TEXTURE; 2],
            depth: [TEXTURE; 2],
        }
    }

    fn eye_layer(viewport: Recti, fov: FovPort, pose: Posef) -> Placed {
        let shape = Shape::Eye {
            viewport: [viewport; 2],
            fov: [fov; 2],
            pose: [pose; 2],
            projection: Default::default(),
            octilinear: None,
        };
        Placed {
            color: [viewport.size; 2],
            ..placed(LAYER_EYE_FOV, shape)
        }
    }

    fn depth_layer(projection22: f32, projection23: f32, projection32: f32) -> Placed {
        let shape = Shape::Eye {
            viewport: [FULL; 2],
            fov: [SQUARE; 2],
            pose: [Posef::IDENTITY; 2],
            projection: TimewarpProjectionDesc {
                projection22,
                projection23,
                projection32,
            },
            octilinear: None,
        };
        let mut layer = placed(LAYER_EYE_FOV_DEPTH, shape);
        layer.layer.depth = Some([null_mut(); 2]);
        layer
    }

    fn octilinear(viewport: Recti, octilinear: Octilinear) -> Placed {
        let shape = Shape::Eye {
            viewport: [viewport; 2],
            fov: [SQUARE; 2],
            pose: [Posef::IDENTITY; 2],
            projection: Default::default(),
            octilinear: Some([octilinear; 2]),
        };
        placed(LAYER_EYE_FOV_MULTIRES, shape)
    }

    fn quad(pose: Posef, x: f32, y: f32) -> Placed {
        let shape = Shape::Quad {
            viewport: FULL,
            pose,
            size: Vector2f { x, y },
        };
        placed(LAYER_QUAD, shape)
    }

    fn cylinder(pose: Posef, radius: f32, angle: f32, aspect: f32) -> Placed {
        let shape = Shape::Cylinder {
            viewport: FULL,
            pose,
            radius,
            angle,
            aspect,
        };
        placed(LAYER_CYLINDER, shape)
    }

    fn matrix(viewport: Recti, m: [[f32; 4]; 4]) -> Placed {
        let shape = Shape::Matrix {
            viewport: [viewport; 2],
            pose: [Posef::IDENTITY; 2],
            matrix: [Matrix4f { m }; 2],
        };
        placed(LAYER_EYE_MATRIX, shape)
    }

    fn cube(orientation: Quatf) -> Placed {
        placed(LAYER_CUBE, Shape::Cube { orientation })
    }

    fn head_locked(mut placed: Placed) -> Placed {
        placed.layer.head_locked = true;
        placed
    }

    fn bottom_left(mut placed: Placed) -> Placed {
        placed.layer.bottom_left = true;
        placed
    }

    fn with_viewport(mut placed: Placed, new: Recti) -> Placed {
        match &mut placed.layer.shape {
            Shape::Eye { viewport, .. }
            | Shape::Matrix { viewport, .. }
            | Shape::Direct { viewport } => *viewport = [new; 2],
            Shape::Quad { viewport, .. } | Shape::Cylinder { viewport, .. } => *viewport = new,
            Shape::Cube { .. } => {}
        }
        placed
    }

    fn view(pose: Posef) -> View {
        View {
            pose,
            fov: SQUARE,
            size: TEXTURE,
        }
    }

    /// The only draw of one layer for an eye that stands at the origin and looks along -Z.
    fn draw_of(layer: Placed) -> Option<Draw> {
        let eyes = Eyes {
            offsets: [Posef::IDENTITY; 2],
            ..eyes()
        };
        let mut list = draws(&[layer], 0, &view(Posef::IDENTITY), &eyes);
        assert!(list.len() < 2);
        list.pop()
    }

    fn turn(ray: &[[f32; 4]; 3], v: [f32; 3]) -> [f32; 3] {
        ray.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
    }

    /// The pixel shader without its textures: where it samples, and the depth it writes. `None`
    /// is a pixel that is not drawn. There is no `clamp` here, because it keeps NaN while HLSL's
    /// `saturate` turns it into 0.
    fn shade(draw: &Draw, tangent: [f32; 2], depth: f32) -> Option<([f32; 2], f32)> {
        let c = &draw.constants;
        let map = &c.map;
        let d = turn(&c.ray, [tangent[0], tangent[1], -1.0]);
        let eye = c.ray.map(|row| row[3]);
        let tangent = [d[0] / -d[2], d[1] / -d[2]];
        let (mut place, mut uv) = ([0.5; 2], [0.0; 2]);
        let mut t = 0.0;
        let mut hit = true;
        let in_rect = |place: [f32; 2]| {
            [
                c.rect[0] + place[0] * c.rect[2],
                c.rect[1] + place[1] * c.rect[3],
            ]
        };
        let from_rect = |uv: [f32; 2]| {
            [
                (uv[0] - c.rect[0]) / c.rect[2],
                (uv[1] - c.rect[1]) / c.rect[3],
            ]
        };
        match c.kind {
            KIND_EYE | KIND_OCTILINEAR => {
                place = [
                    (tangent[0] + map[0][0]) / map[0][1],
                    (map[0][2] - tangent[1]) / map[0][3],
                ];
                hit = -d[2] > 0.01;
                uv = in_rect(place);
                if c.kind == KIND_OCTILINEAR {
                    let clip = [2.0 * place[0] - 1.0, 1.0 - 2.0 * place[1]];
                    let side = |row: [f32; 4]| {
                        [
                            if clip[0] < 0.0 { row[0] } else { row[1] },
                            if clip[1] < 0.0 { row[3] } else { row[2] },
                        ]
                    };
                    let (warp, size) = (side(map[1]), side(map[2]));
                    let w = 1.0 + (clip[0].abs() * warp[0] + clip[1].abs() * warp[1]);
                    uv = [
                        c.rect[0] + map[2][0] + clip[0] / w * (1.0 + warp[0]) * size[0],
                        c.rect[1] + map[2][2] - clip[1] / w * (1.0 + warp[1]) * size[1],
                    ];
                    place = from_rect(uv);
                }
            }
            KIND_MATRIX => {
                let q = map.map(|row| row[0] * d[0] - row[1] * d[1] - row[2] * d[2] + row[3]);
                hit = -d[2] > 0.01;
                uv = [q[0] / q[2], q[1] / q[2]];
                place = from_rect(uv);
            }
            KIND_QUAD => {
                t = -eye[2] / d[2];
                hit = t > 0.0;
                place = [
                    (eye[0] + t * d[0]) / map[0][0] + 0.5,
                    0.5 - (eye[1] + t * d[1]) / map[0][1],
                ];
                uv = in_rect(place);
            }
            KIND_CYLINDER => {
                let a = d[0] * d[0] + d[2] * d[2];
                let b = eye[0] * d[0] + eye[2] * d[2];
                let c = eye[0] * eye[0] + eye[2] * eye[2] - map[0][0] * map[0][0];
                let root = b * b - a * c;
                t = (root.max(0.0).sqrt() - b) / a;
                let at = [0, 1, 2].map(|i| eye[i] + t * d[i]);
                hit = root >= 0.0 && t > 0.0;
                place = [
                    at[0].atan2(-at[2]) / map[0][1] + 0.5,
                    0.5 - at[1] / map[0][2],
                ];
                uv = in_rect(place);
            }
            _ => {}
        }
        if c.bottom_left != 0 {
            uv[1] = 1.0 - uv[1];
        }
        let inside = hit && place[0] > 0.0 && place[0] < 1.0 && place[1] > 0.0 && place[1] < 1.0;
        if !inside {
            return None;
        }
        if matches!(
            c.distance_from,
            DISTANCE_DEPTH | DISTANCE_DEPTH_MS | DISTANCE_DEPTH_24
        ) {
            let [p22, p23, p32, scale] = c.projection;
            t = p23 / (p22 - p32 * depth) * scale / -d[2];
        }
        let out_depth = if c.distance_from == DISTANCE_NEAREST {
            0.0
        } else if c.distance_from != DISTANCE_FARTHEST && t < FARTHEST {
            t.max(0.0) / FARTHEST
        } else {
            1.0
        };
        Some((uv, out_depth))
    }

    /// Where a layer is sampled, in fractions of its texture.
    fn uv(layer: Placed, x: f32, y: f32) -> Option<[f32; 2]> {
        shade(&draw_of(layer)?, [x, y], 0.0).map(|(uv, _)| uv)
    }

    fn written(layer: Placed, tangent: [f32; 2], depth: f32) -> f32 {
        let draw = draw_of(layer).expect("a draw");
        shade(&draw, tangent, depth).expect("a pixel").1
    }

    #[track_caller]
    fn assert_uv(actual: Option<[f32; 2]>, x: f32, y: f32) {
        let [ax, ay] = actual.expect("a pixel");
        assert!(
            (ax - x).abs() < 0.0002 && (ay - y).abs() < 0.0002,
            "{ax} {ay} is not {x} {y}"
        );
    }

    #[track_caller]
    fn assert_near(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.0001,
            "{actual} is not {expected}"
        );
    }

    /// Every pixel of the output must hit the centre of a texel, `left` and `top` pixels further.
    #[track_caller]
    fn assert_on_grid(draw: &Draw, view: &View, texture: Sizei, left: i32, top: i32) {
        for i in (0..texture.w.min(texture.h)).step_by(7) {
            let part = |first: i32, size: i32| ((i + first) as f32 + 0.5) / size as f32;
            let (x, y) = (part(left, view.size.w), part(top, view.size.h));
            let tangent = [
                x * (view.fov.left + view.fov.right) - view.fov.left,
                view.fov.up - y * (view.fov.up + view.fov.down),
            ];
            let ([u, v], _) = shade(draw, tangent, 0.0).expect("a pixel");
            for (actual, size) in [(u, texture.w), (v, texture.h)] {
                let texel = actual * size as f32 - 0.5;
                assert!((texel - i as f32).abs() < 0.01, "{texel} is not {i}");
            }
        }
    }

    #[test]
    fn a_lone_scene_goes_through_pixel_by_pixel() {
        let eyes = eyes();
        let pose = Posef {
            orientation: yaw(33.0),
            position: vec3(1.0, 2.0, 3.0),
        };
        let scene = eye_layer(rect(0, 0, 3728, 3728), LEFT, pose);
        let view = output_view(&[scene], 0, &eyes);
        let size = Sizei { w: 3728, h: 3728 };
        assert_eq!(
            view,
            View {
                pose,
                fov: LEFT,
                size
            }
        );
        assert_on_grid(&draws(&[scene], 0, &view, &eyes)[0], &view, size, 0, 0);

        // Alone it keeps even a low density and a narrow view.
        let small = eye_layer(rect(0, 0, 100, 50), SQUARE, pose);
        let view = output_view(&[small], 0, &eyes);
        assert_eq!((view.fov, view.size), (SQUARE, Sizei { w: 100, h: 50 }));
    }

    #[test]
    fn a_narrow_scene_beside_a_panel_grows_by_whole_pixels() {
        let eyes = Eyes {
            density: Vector2f {
                x: 1700.0,
                y: 1700.0,
            },
            ..eyes()
        };
        let size = Sizei { w: 3728, h: 3728 };
        let scene = eye_layer(rect(0, 0, 3728, 3728), SQUARE, Posef::IDENTITY);
        let layers = [quad(at(0.0, 0.0, -2.0), 1.0, 1.0), scene];
        let view = output_view(&layers, 0, &eyes);

        // 1864 pixels per tangent: up 186.4, down 372.8, left 559.2 and right nothing.
        assert_eq!(view.size, Sizei { w: 4096, h: 4096 });
        let roomy = Eyes {
            max_size: [Sizei { w: 9999, h: 9999 }; 2],
            ..eyes
        };
        let view = output_view(&layers, 0, &roomy);
        let grown = Sizei {
            w: 3728 + 560,
            h: 3728 + 187 + 373,
        };
        assert_eq!(view.size, grown);
        assert!(view.fov.left >= LEFT.left && view.fov.up >= LEFT.up);
        assert_eq!(view.fov.right, SQUARE.right);
        let draw = draws(&layers, 0, &view, &roomy)[1];
        assert_eq!(draw.layer, 1);
        assert_on_grid(&draw, &view, size, 560, 187);
    }

    #[test]
    fn a_blurry_scene_does_not_blur_the_panels() {
        let eyes = eyes();
        let panel = quad(at(0.0, 0.0, -2.0), 1.0, 1.0);
        let size_with = |w, h| {
            let scene = eye_layer(rect(0, 0, w, h), LEFT, Posef::IDENTITY);
            output_view(&[scene, panel], 0, &eyes).size
        };
        let recommended = Sizei { w: 880, h: 920 };
        assert_eq!(size_with(440, 460), recommended);
        assert_eq!(size_with(880, 460), recommended);
        assert_eq!(size_with(840, 880), Sizei { w: 840, h: 880 });
        assert_eq!(size_with(1760, 1840), Sizei { w: 1760, h: 1840 });
    }

    #[test]
    fn a_very_dense_scene_does_not_inflate_the_output() {
        let eyes = Eyes {
            max_size: [Sizei { w: 16384, h: 16384 }; 2],
            ..eyes()
        };
        // 5120 pixels per tangent.
        let scope = eye_layer(
            rect(0, 0, 1024, 1024),
            fov(0.1, 0.1, 0.1, 0.1),
            Posef::IDENTITY,
        );
        let panel = quad(at(0.0, 0.0, -2.0), 1.0, 1.0);
        let view = output_view(&[scope, panel], 0, &eyes);
        assert_eq!(view.size, Sizei { w: 880, h: 920 });
        // Alone it stays as it is.
        let view = output_view(&[scope], 0, &eyes);
        assert_eq!(view.size, Sizei { w: 1024, h: 1024 });
    }

    #[test]
    fn view_without_a_usable_scene() {
        let head = Posef {
            orientation: yaw(90.0),
            position: vec3(0.0, 1.0, 0.0),
        };
        let eyes = Eyes { head, ..eyes() };
        let nan = fov(1.0, 1.0, f32::NAN, 1.0);
        let endless = fov(1.0, 1.0, f32::INFINITY, 1.0);
        for layers in [
            vec![],
            vec![quad(at(0.0, 0.0, -2.0), 1.0, 1.0)],
            vec![eye_layer(rect(0, 0, 0, 10), LEFT, Posef::IDENTITY)],
            vec![eye_layer(rect(0, 0, 10, -1), LEFT, Posef::IDENTITY)],
            vec![eye_layer(FULL, nan, Posef::IDENTITY)],
            vec![eye_layer(FULL, endless, Posef::IDENTITY)],
            vec![eye_layer(FULL, FovPort::default(), Posef::IDENTITY)],
        ] {
            let view = output_view(&layers, 1, &eyes);
            assert_eq!(view.fov, RIGHT);
            assert_eq!(view.size, Sizei { w: 880, h: 920 });
            assert_eq!(view.pose.orientation, yaw(90.0));
            // The right eye of a head that looks to the left is behind its centre.
            assert_near(view.pose.position.z, -0.03);
            assert_near(view.pose.position.y, 1.0);
        }

        // The second scene is the base when the first one is empty.
        let layers = [
            eye_layer(rect(0, 0, 0, 0), LEFT, Posef::IDENTITY),
            eye_layer(rect(0, 0, 2000, 2000), RIGHT, turned(yaw(5.0))),
        ];
        assert_eq!(output_view(&layers, 1, &eyes).pose, turned(yaw(5.0)));
    }

    #[test]
    fn a_layer_with_a_pose_that_is_no_number_is_not_drawn() {
        let eyes = eyes();
        for bad in [f32::NAN, f32::INFINITY] {
            let rotation = turned(Quatf {
                y: bad,
                ..Quatf::IDENTITY
            });
            let position = at(0.0, bad, -2.0);
            for pose in [rotation, position] {
                assert_eq!(draw_of(quad(pose, 1.0, 1.0)), None);
                assert_eq!(draw_of(cylinder(pose, 2.0, 2.0, 1.0)), None);
                assert_eq!(draw_of(head_locked(quad(pose, 1.0, 1.0))), None);
            }
            assert_eq!(draw_of(cube(rotation.orientation)), None);
            let mut of_matrix = matrix(FULL, [[1.0; 4]; 4]);
            if let Shape::Matrix { pose, .. } = &mut of_matrix.layer.shape {
                *pose = [rotation; 2];
            }
            assert_eq!(draw_of(of_matrix), None);

            // Both eyes are bad: nobody sees the scene, and it does not turn the output.
            let scene = eye_layer(FULL, SQUARE, rotation);
            for eye in 0..2 {
                let view = output_view(&[scene], eye, &eyes);
                assert_eq!(view.pose, eyes.offsets[eye]);
                assert_eq!(draws(&[scene], eye, &view, &eyes), []);
            }

            // Only the right eye is bad: the left one goes on, and the panel shows in both.
            let mut scene = eye_layer(FULL, SQUARE, turned(yaw(10.0)));
            if let Shape::Eye { pose, .. } = &mut scene.layer.shape {
                pose[1] = rotation;
            }
            let layers = [scene, quad(at(0.0, 0.0, -2.0), 1.0, 1.0)];
            for (eye, pose, shown) in [
                (0, turned(yaw(10.0)), &[0, 1][..]),
                (1, eyes.offsets[1], &[1]),
            ] {
                let view = output_view(&layers, eye, &eyes);
                assert_eq!(view.pose, pose);
                let draws = draws(&layers, eye, &view, &eyes);
                assert_eq!(draws.iter().map(|d| d.layer).collect::<Vec<_>>(), shown);
            }
        }
    }

    #[test]
    fn output_size_has_limits() {
        let eyes = Eyes {
            max_size: [Sizei { w: 500, h: 600 }; 2],
            ..eyes()
        };
        let scene = eye_layer(FULL, LEFT, Posef::IDENTITY);
        assert_eq!(
            output_view(&[scene], 0, &eyes).size,
            Sizei { w: 500, h: 600 }
        );
        let huge = eye_layer(FULL, fov(1e30, 1e30, 1e30, 1e30), Posef::IDENTITY);
        for layers in [&[huge][..], &[huge, scene]] {
            assert_eq!(output_view(layers, 0, &eyes).size, Sizei { w: 500, h: 600 });
        }
        let blind = Eyes {
            density: Vector2f::default(),
            ..eyes
        };
        assert_eq!(output_view(&[], 0, &blind).size, Sizei { w: 1, h: 1 });
    }

    #[test]
    fn size_of_an_octilinear_scene_comes_from_the_headset() {
        let scene = octilinear(FULL, Octilinear::default());
        let view = output_view(&[scene], 0, &eyes());
        assert_eq!((view.fov, view.size), (SQUARE, Sizei { w: 800, h: 800 }));
    }

    #[test]
    fn second_scene_with_its_own_view_and_rotation() {
        let eyes = eyes();
        let base = eye_layer(rect(0, 0, 2000, 2000), SQUARE, turned(yaw(10.0)));
        let second = eye_layer(rect(0, 0, 640, 480), LEFT, turned(yaw(30.0)));
        let layers = [base, second];
        let view = output_view(&layers, 0, &eyes);
        assert_eq!(view.pose, turned(yaw(10.0)));
        let draws = draws(&layers, 0, &view, &eyes);

        // 15 degrees left of the base's centre is 5 degrees right of the second one's.
        let tangent = [-15_f32.to_radians().tan(), 0.0];
        let there = shade(&draws[1], tangent, 0.0).map(|(uv, _)| uv);
        assert_uv(there, (5_f32.to_radians().tan() + 1.3) / 2.2, 1.1 / 2.3);

        // The position of a scene does not move its picture.
        let mut moved = second;
        if let Shape::Eye { pose, .. } = &mut moved.layer.shape {
            pose[0].position = vec3(5.0, -5.0, 5.0);
        }
        let draw = super::draws(&[base, moved], 0, &view, &eyes)[1];
        assert_eq!(shade(&draw, tangent, 0.0).map(|(uv, _)| uv), there);

        // What is behind the view is not drawn.
        let behind = eye_layer(FULL, LEFT, turned(yaw(180.0)));
        assert_eq!(uv(behind, 0.1, 0.1), None);
    }

    #[test]
    fn quad_places() {
        let quad = |x, y| quad(at(0.5, 0.0, -2.0), x, y);
        let upright = quad(1.0, 0.8);
        assert_uv(uv(upright, 0.25, 0.0), 0.5, 0.5);
        // The top right corner, 0.01 m inside: u grows to the right and v downwards.
        assert_uv(uv(upright, 0.99 / 2.0, 0.39 / 2.0), 0.99, 0.0125);
        assert_uv(uv(upright, 0.01 / 2.0, -0.39 / 2.0), 0.01, 0.9875);
        assert_eq!(uv(upright, 1.01 / 2.0, 0.0), None);
        assert_eq!(uv(upright, 0.25, 0.41 / 2.0), None);

        // A negative size mirrors its axis.
        assert_uv(uv(quad(-1.0, 0.8), 0.99 / 2.0, 0.39 / 2.0), 0.01, 0.0125);
        assert_uv(uv(quad(1.0, -0.8), 0.99 / 2.0, 0.39 / 2.0), 0.99, 0.9875);

        let half = with_viewport(upright, rect(500, 200, 500, 400));
        assert_uv(uv(half, 0.99 / 2.0, 0.0), 0.995, 0.5);
    }

    #[test]
    fn quad_from_behind_is_mirrored() {
        let pose = Posef {
            orientation: yaw(180.0),
            position: vec3(0.0, 0.0, -2.0),
        };
        assert_uv(uv(quad(pose, 1.0, 1.0), 0.2, 0.0), 0.1, 0.5);
        // The one that is behind the viewer is not seen.
        assert_eq!(uv(quad(at(0.0, 0.0, 2.0), 1.0, 1.0), 0.0, 0.0), None);
    }

    #[test]
    fn quad_without_a_size_is_not_drawn() {
        for bad in [0.0, -0.0, f32::NAN] {
            assert_eq!(draw_of(quad(at(0.0, 0.0, -2.0), bad, 1.0)), None);
            assert_eq!(draw_of(quad(at(0.0, 0.0, -2.0), 1.0, bad)), None);
        }
    }

    #[test]
    fn eye_offsets_make_the_stereo_of_a_panel() {
        let panel = quad(at(0.0, 0.0, -2.0), 1.0, 1.0);
        let seen = |eyes: &Eyes, eye| {
            let draw = draws(&[panel], eye, &view(Posef::IDENTITY), eyes)[0];
            shade(&draw, [0.0, 0.0], 0.0).map(|(uv, _)| uv)
        };
        assert_uv(seen(&eyes(), 0), 0.47, 0.5);
        assert_uv(seen(&eyes(), 1), 0.53, 0.5);
        let mono = Eyes {
            offsets: [at(0.0, 0.1, 0.0); 2],
            ..eyes()
        };
        assert_eq!(seen(&mono, 0), seen(&mono, 1));
        assert_uv(seen(&mono, 0), 0.5, 0.4);
    }

    #[test]
    fn panels_are_seen_from_the_current_head() {
        let head = Posef {
            orientation: yaw(90.0),
            position: vec3(1.0, 1.5, 2.0),
        };
        let eyes = Eyes {
            head,
            offsets: [Posef::IDENTITY; 2],
            ..eyes()
        };
        // The view still has the pose for which the game drew the scene.
        let view = view(Posef {
            orientation: yaw(90.0),
            position: vec3(0.0, 0.0, 0.0),
        });
        let seen = |layer: Placed| {
            let draw = draws(&[layer], 0, &view, &eyes)[0];
            shade(&draw, [0.1, 0.0], 0.0).map(|(uv, _)| uv)
        };
        let world = Posef {
            orientation: yaw(90.0),
            position: vec3(-1.0, 1.5, 2.0),
        };
        assert_uv(seen(quad(world, 1.0, 1.0)), 0.7, 0.5);
        // Head-locked: 2 m in front of the turned head, without knowing where it is.
        let locked = head_locked(quad(at(0.0, 0.0, -2.0), 1.0, 1.0));
        assert_uv(seen(locked), 0.7, 0.5);
        let locked = head_locked(eye_layer(FULL, SQUARE, Posef::IDENTITY));
        assert_uv(seen(locked), 0.55, 0.5);
        let view = output_view(&[locked, quad(world, 1.0, 1.0)], 0, &eyes);
        assert_eq!(view.pose, head);
    }

    #[test]
    fn head_locked_frames() {
        let quad = quad(at(0.0, 0.0, -2.0), 1.0, 1.0);
        assert!(!all_head_locked(&[]));
        assert!(!all_head_locked(&[quad]));
        assert!(!all_head_locked(&[head_locked(quad), quad]));
        assert!(all_head_locked(&[head_locked(quad); 2]));

        let scene = head_locked(eye_layer(FULL, SQUARE, turned(yaw(20.0))));
        assert_eq!(output_view(&[scene], 0, &eyes()).pose, turned(yaw(20.0)));
    }

    #[test]
    fn cylinder_places() {
        // Radius 2, a quarter of a circle, 1 m high.
        let curved = cylinder(Posef::IDENTITY, 2.0, FRAC_PI_2, PI);
        assert_uv(uv(curved, 0.0, 0.0), 0.5, 0.5);
        assert_uv(uv(curved, 0.0, 0.2), 0.5, 0.1);
        for degrees in [-44.0_f32, 44.0] {
            let x = degrees.to_radians().tan();
            assert_uv(uv(curved, x, 0.0), 0.5 + degrees / 90.0, 0.5);
        }
        for degrees in [-46.0_f32, 46.0] {
            assert_eq!(uv(curved, degrees.to_radians().tan(), 0.0), None);
        }
        // The distance is the one along the view axis: 2 m * cos(44 degrees).
        let depth = written(curved, [44_f32.to_radians().tan(), 0.0], 0.0);
        assert_near(depth, 0.02 * 44_f32.to_radians().cos());
    }

    #[test]
    fn cylinder_shows_only_its_inside() {
        let pose = |z| at(0.0, 0.0, z);
        // From behind its centre the picture is still in front, seen from inside.
        assert_uv(uv(cylinder(pose(-3.0), 1.0, 1.0, 1.0), 0.0, 0.0), 0.5, 0.5);
        // Its outside is in front of the eye, and the wall behind that has no picture.
        assert_eq!(
            uv(
                cylinder(
                    Posef {
                        orientation: yaw(180.0),
                        ..pose(-3.0)
                    },
                    1.0,
                    1.0,
                    1.0
                ),
                0.0,
                0.0
            ),
            None
        );
        // Beside it, and behind the viewer.
        assert_eq!(uv(cylinder(pose(-3.0), 1.0, 1.0, 1.0), 0.9, 0.0), None);
        assert_eq!(uv(cylinder(pose(5.0), 1.0, 1.0, 1.0), 0.0, 0.0), None);
    }

    #[test]
    fn looking_along_the_axis_of_a_cylinder() {
        let mut draw = draw_of(cylinder(Posef::IDENTITY, 1.0, 1.0, 1.0)).expect("a draw");
        // Exactly straight up, which a rotation in `f32` does not reach: 0 / 0 for the distance.
        draw.constants.ray = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
        ];
        assert_eq!(shade(&draw, [0.0, 0.0], 0.0), None);
        let tilted = cylinder(turned(pitch(90.0)), 1.0, 1.0, 1.0);
        assert_eq!(uv(tilted, 0.0, 0.0), None);
    }

    #[test]
    fn cylinder_with_impossible_numbers_is_not_drawn() {
        for (radius, aspect) in [
            (f32::INFINITY, 1.0),
            (1.0, f32::MIN_POSITIVE / 4.0),
            (1.0, f32::INFINITY),
        ] {
            assert_eq!(
                draw_of(cylinder(Posef::IDENTITY, radius, 1.0, aspect)),
                None
            );
        }
    }

    #[test]
    fn matrix_equal_to_a_scene() {
        // u = (x + 1.3) / 2.2 and v = (1.1 + y) / 2.3, where y grows downwards.
        let m = [
            [1.0 / 2.2, 0.0, 1.3 / 2.2, 0.0],
            [0.0, 1.0 / 2.3, 1.1 / 2.3, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0; 4],
        ];
        let scene = eye_layer(FULL, LEFT, Posef::IDENTITY);
        for (x, y) in [(0.0, 0.0), (-1.2, 1.0), (0.8, -1.1)] {
            let [u, v] = uv(scene, x, y).expect("a pixel");
            assert_uv(uv(matrix(FULL, m), x, y), u, v);
            // The flag does not touch what the matrix gives.
            assert_uv(uv(bottom_left(matrix(FULL, m)), x, y), u, v);
        }

        // The viewport only cuts. With the flag its rows count from the other end of the memory.
        let top = matrix(rect(0, 0, 1000, 200), m);
        assert!(uv(top, 0.0, 1.0).is_some());
        assert_eq!(uv(top, 0.0, -1.0), None);
        assert_eq!(uv(bottom_left(top), 0.0, 1.0), None);
        assert!(uv(bottom_left(top), 0.0, -1.0).is_some());
    }

    #[test]
    fn matrix_with_impossible_numbers_shows_nothing() {
        assert_eq!(uv(matrix(FULL, [[0.0; 4]; 4]), 0.1, 0.1), None);
        for bad in [f32::NAN, f32::INFINITY] {
            for row in 0..3 {
                let mut m = [[1.0; 4]; 4];
                m[row][2] = bad;
                assert_eq!(draw_of(matrix(FULL, m)), None);
            }
        }
    }

    #[test]
    fn octilinear_places() {
        let flat = Octilinear {
            size_left: 500.0,
            size_right: 500.0,
            size_up: 400.0,
            size_down: 400.0,
            ..Default::default()
        };
        let scene = eye_layer(FULL, SQUARE, Posef::IDENTITY);
        for (x, y) in [(0.0, 0.0), (-0.9, 0.7), (0.3, -0.99)] {
            let [u, v] = uv(scene, x, y).expect("a pixel");
            assert_uv(uv(octilinear(FULL, flat), x, y), u, v);
        }

        let warped = Octilinear {
            warp_left: 0.5,
            warp_right: 1.0,
            warp_up: 1.5,
            warp_down: 2.0,
            size_left: 200.0,
            size_right: 300.0,
            size_up: 160.0,
            size_down: 240.0,
        };
        let scene = octilinear(rect(100, 80, 500, 400), warped);
        assert_uv(uv(scene, 0.0, 0.0), 0.3, 0.3);
        // The edges of the view are the edges of the rectangle, whatever the warp is.
        assert_uv(uv(scene, -0.9999, 0.0), 0.1, 0.3);
        assert_uv(uv(scene, 0.9999, 0.0), 0.6, 0.3);
        assert_uv(uv(scene, 0.0, 0.9999), 0.3, 0.1);
        assert_uv(uv(scene, 0.0, -0.9999), 0.3, 0.6);
        assert_eq!(uv(scene, -1.01, 0.0), None);
        // Half way: 0.5 / (1 + 0.5 * warp) * (1 + warp) of the size on that side.
        assert_uv(uv(scene, -0.5, 0.0), 0.3 - 0.2 * 0.6, 0.3);
        assert_uv(uv(scene, 0.5, 0.0), 0.3 + 0.3 * 2.0 / 3.0, 0.3);
        assert_uv(uv(scene, 0.0, 0.5), 0.3, 0.3 - 0.2 * 0.5 / 1.75 * 2.5);
        assert_uv(uv(scene, 0.0, -0.5), 0.3, 0.3 + 0.3 * 0.75);
        // Both axes share the divisor: 1 + 0.5 * 0.5 + 0.5 * 1.5 = 2.
        assert_uv(
            uv(scene, -0.5, 0.5),
            0.3 - 0.2 * 0.25 * 1.5,
            0.3 - 0.2 * 0.25 * 2.5,
        );

        let broken = Octilinear {
            warp_up: f32::NAN,
            ..warped
        };
        assert_eq!(draw_of(octilinear(FULL, broken)), None);
    }

    #[test]
    fn bottom_left_mirrors_the_rows_of_the_whole_texture() {
        // The rectangle at y 100, height 200 of 800 is read from the rows 700 up to 500.
        let part = rect(0, 100, 1000, 200);
        for layer in [quad(at(0.0, 0.0, -1.0), 2.0, 2.0), placed_scene()] {
            let layer = bottom_left(with_viewport(layer, part));
            assert_uv(uv(layer, 0.0, 0.9), 0.5, (700.0 - 10.0) / 800.0);
            assert_uv(uv(layer, 0.0, -0.9), 0.5, (500.0 + 10.0) / 800.0);
        }
    }

    fn placed_scene() -> Placed {
        eye_layer(FULL, SQUARE, Posef::IDENTITY)
    }

    #[test]
    fn viewports() {
        let quad = quad(at(0.0, 0.0, -1.0), 2.0, 2.0);
        let curved = cylinder(Posef::IDENTITY, 1.0, 1.0, 1.0);
        let direct = head_locked(placed(
            LAYER_DIRECT,
            Shape::Direct {
                viewport: [FULL; 2],
            },
        ));
        let matrix = matrix(FULL, [[1.0; 4]; 4]);
        for layer in [placed_scene(), quad, curved, direct, matrix] {
            assert!(draw_of(layer).is_some());
            for (w, h) in [(0, 0), (0, 10), (10, 0), (-10, 10), (10, i32::MIN)] {
                assert_eq!(draw_of(with_viewport(layer, rect(0, 0, w, h))), None);
            }
        }

        // The geometry follows the whole rectangle, also where it is outside of the texture.
        let outside = with_viewport(quad, rect(-500, 0, 1000, 800));
        assert_uv(uv(outside, 0.5, 0.0), 0.25, 0.5);
        assert_uv(uv(outside, -0.5, 0.0), -0.25, 0.5);

        // Empty on one eye only.
        let mut scene = placed_scene();
        if let Shape::Eye { viewport, .. } = &mut scene.layer.shape {
            viewport[0] = Recti::default();
        }
        let count = |eye| draws(&[scene], eye, &view(Posef::IDENTITY), &eyes()).len();
        assert_eq!((count(0), count(1)), (0, 1));
    }

    #[test]
    fn scene_with_an_impossible_view_is_not_drawn() {
        for bad in [
            fov(f32::NAN, 1.0, 1.0, 1.0),
            fov(1.0, 1.0, 1.0, f32::NAN),
            fov(1.0, f32::INFINITY, 1.0, 1.0),
            fov(1.0, 1.0, 0.0, 0.0),
            fov(1.0, -1.0, 1.0, 1.0),
        ] {
            assert_eq!(draw_of(eye_layer(FULL, bad, Posef::IDENTITY)), None);
        }
    }

    #[test]
    fn direct_fills_the_view() {
        let direct = head_locked(placed(
            LAYER_DIRECT,
            Shape::Direct {
                viewport: [FULL; 2],
            },
        ));
        let eyes = Eyes {
            head: turned(yaw(70.0)),
            offsets: [turned(yaw(5.0)), turned(yaw(-5.0))],
            ..eyes()
        };
        for eye in 0..2 {
            let view = output_view(&[direct], eye, &eyes);
            let draw = draws(&[direct], eye, &view, &eyes)[0];
            let FovPort { up, left, .. } = view.fov;
            let seen = shade(&draw, [0.001 - left, up - 0.001], 0.0).map(|(uv, _)| uv);
            assert_uv(seen, 0.001 / 2.2, 0.001 / 2.3);
        }
    }

    #[test]
    fn cube_axes() {
        let direction = |layer: Placed, tangent: [f32; 2]| {
            let draw = draw_of(layer).expect("a draw");
            assert!(shade(&draw, tangent, 0.0).is_some());
            turn(&draw.constants.ray, [tangent[0], tangent[1], -1.0])
        };
        let near = |actual: [f32; 3], expected: [f32; 3]| {
            for (a, e) in actual.into_iter().zip(expected) {
                assert_near(a, e);
            }
        };
        near(direction(cube(yaw(0.0)), [0.2, 0.3]), [0.2, 0.3, -1.0]);
        // A cube that is turned to the left shows its right side in front.
        near(direction(cube(yaw(90.0)), [0.0, 0.0]), [1.0, 0.0, 0.0]);
        near(direction(cube(pitch(90.0)), [0.0, 0.0]), [0.0, -1.0, 0.0]);
    }

    #[test]
    fn frames_with_a_depth_test() {
        let scene = placed_scene();
        let deep = depth_layer(0.0, 0.1, -1.0);
        let quad = quad(at(0.0, 0.0, -2.0), 1.0, 1.0);
        let curved = cylinder(Posef::IDENTITY, 1.0, 1.0, 1.0);
        let tested = |layers: &[Placed]| {
            draws(layers, 0, &view(Posef::IDENTITY), &eyes())
                .iter()
                .map(|draw| draw.depth)
                .collect::<Vec<_>>()
        };
        assert_eq!(tested(&[scene, quad, curved]), [false; 3]);
        assert_eq!(
            tested(&[scene, deep, quad, curved, cube(yaw(0.0))]),
            [false, true, true, true, false]
        );
        let matrix = matrix(FULL, [[1.0; 4]; 4]);
        assert_eq!(tested(&[matrix, quad, curved]), [false, true, true]);
    }

    #[test]
    fn distance_of_panels() {
        let quad = |z| quad(at(0.0, 0.0, z), 1.0, 1.0);
        assert_near(written(quad(-2.0), [0.1, 0.0], 0.0), 0.02);
        let mut wide = quad(-500.0);
        assert_eq!(written(wide, [0.0, 0.0], 0.0), 1.0);
        wide = head_locked(wide);
        assert_eq!(written(wide, [0.0, 0.0], 0.0), 0.0);
        let locked = head_locked(cylinder(Posef::IDENTITY, 1.0, 1.0, 1.0));
        assert_eq!(written(locked, [0.0, 0.0], 0.0), 0.0);
    }

    #[test]
    fn distance_of_a_scene() {
        // Near 0.1 and far 1000, right-handed: P22 = f / (n - f), P23 = n * P22.
        let p22 = 1000.0 / (0.1 - 1000.0);
        let normal = depth_layer(p22, 0.1 * p22, -1.0);
        for metres in [0.5, 2.0, 50.0] {
            let depth = (p22 * -metres + 0.1 * p22) / metres;
            let written = written(normal, [0.3, 0.3], depth);
            assert!((written * 100.0 - metres).abs() < 0.02, "{written}");
        }
        assert_eq!(written(normal, [0.0, 0.0], 1.0), 1.0);

        // Reversed and without an end: the depth is near / distance.
        let reversed = depth_layer(0.0, 0.1, -1.0);
        assert_near(written(reversed, [0.0, 0.0], 0.05), 0.02);
        assert_eq!(written(reversed, [0.0, 0.0], 0.0), 1.0);
    }

    #[test]
    fn world_scale_multiplies_the_distance_of_a_scene() {
        for (world_scale, expected) in [
            (0.5, 0.01),
            (0.0, 0.02),
            (-1.0, 0.02),
            (f32::NAN, 0.02),
            (f32::INFINITY, 0.02),
        ] {
            let eyes = Eyes {
                world_scale,
                ..eyes()
            };
            let layers = [depth_layer(0.0, 0.1, -1.0)];
            let draw = draws(&layers, 0, &view(Posef::IDENTITY), &eyes)[0];
            let (_, written) = shade(&draw, [0.0, 0.0], 0.05).expect("a pixel");
            assert_near(written, expected);
        }
    }

    #[test]
    fn scene_without_a_projection_is_far_away() {
        for (p22, p23, p32) in [
            (0.0, 0.0, 0.0),
            (f32::NAN, 0.1, -1.0),
            (0.0, f32::NAN, -1.0),
            (0.0, 0.1, f32::INFINITY),
        ] {
            let layer = depth_layer(p22, p23, p32);
            assert_eq!(written(layer, [0.0, 0.0], 0.5), 1.0);
        }
        // Also when these zeros reach the shader.
        let mut draw = draw_of(depth_layer(0.0, 0.0, 0.0)).expect("a draw");
        for distance_from in [DISTANCE_DEPTH, DISTANCE_DEPTH_MS, DISTANCE_DEPTH_24] {
            draw.constants.distance_from = distance_from;
            let (_, written_depth) = shade(&draw, [0.0, 0.0], 0.5).expect("a pixel");
            assert_eq!(written_depth, 1.0);
        }

        // Only P23 is 0: a real distance of 0.
        assert_eq!(written(depth_layer(-1.0, 0.0, -1.0), [0.0; 2], 0.5), 0.0);
    }

    #[test]
    fn depth_uses_the_viewport_in_fractions_of_its_own_texture() {
        let mut layer = with_viewport(depth_layer(0.0, 0.1, -1.0), rect(100, 80, 500, 400));
        layer.depth = [Sizei { w: 500, h: 400 }; 2];
        let draw = draw_of(layer).expect("a draw");
        assert_eq!(draw.constants.rect, [0.1, 0.1, 0.5, 0.5]);
        assert_eq!(draw.constants.depth_rect, [0.2, 0.2, 1.0, 1.0]);
    }

    #[test]
    fn mirror_parts() {
        let head = turned(yaw(40.0));
        let eyes = Eyes { head, ..eyes() };
        let size = Sizei { w: 1001, h: 500 };
        let parts = |options| {
            mirror_views(size, options, &eyes)
                .into_iter()
                .map(|(eye, rect, view)| {
                    assert_eq!(view.size, rect.size);
                    assert_eq!(view.pose, transform(head, eyes.offsets[eye]));
                    (eye, rect)
                })
                .collect::<Vec<_>>()
        };
        let halves = [(0, rect(0, 0, 500, 500)), (1, rect(500, 0, 501, 500))];
        for options in [0, MIRROR_POST_DISTORTION, 0x38, 0x8000_0000] {
            assert_eq!(parts(options), halves);
        }
        let whole = rect(0, 0, 1001, 500);
        assert_eq!(parts(MIRROR_LEFT_EYE_ONLY), [(0, whole)]);
        assert_eq!(parts(MIRROR_RIGHT_EYE_ONLY), [(1, whole)]);
        assert_eq!(parts(MIRROR_LEFT_EYE_ONLY | MIRROR_RIGHT_EYE_ONLY), []);
    }

    #[test]
    fn mirror_is_filled_and_cut_on_one_axis() {
        let shown = |w, h, options| {
            let size = Sizei { w, h };
            let options = options | MIRROR_LEFT_EYE_ONLY;
            mirror_views(size, options, &eyes())[0].2.fov
        };
        let same = |actual: FovPort, expected: FovPort| {
            assert_near(actual.up, expected.up);
            assert_near(actual.down, expected.down);
            assert_near(actual.left, expected.left);
            assert_near(actual.right, expected.right);
        };
        // The view is 2.2 wide and 2.3 high.
        same(shown(220, 230, 0), LEFT);
        same(shown(440, 230, 0), fov(0.55, 0.6, 1.3, 0.9));
        same(shown(110, 230, 0), fov(1.1, 1.2, 0.65, 0.45));

        let symmetric = MIRROR_FORCE_SYMMETRIC_FOV;
        same(shown(180, 220, symmetric), fov(1.1, 1.1, 0.9, 0.9));
        same(shown(90, 220, symmetric), fov(1.1, 1.1, 0.45, 0.45));
        same(shown(220, 230, symmetric | MIRROR_POST_DISTORTION), LEFT);
    }

    #[test]
    fn output_grows_in_steps() {
        let size = |w, h| Sizei { w, h };
        let max = size(2000, 4096);
        assert_eq!(capacity(size(0, 0), size(900, 901), max), size(900, 901));
        assert_eq!(capacity(size(900, 901), size(900, 1), max), size(900, 901));
        assert_eq!(
            capacity(size(900, 901), size(901, 901), max),
            size(1024, 1024)
        );
        assert_eq!(
            capacity(size(900, 3000), size(1024, 10), max),
            size(1024, 3000)
        );
        assert_eq!(
            capacity(size(1024, 1024), size(1900, 1024), max),
            size(2000, 1024)
        );
    }
}
