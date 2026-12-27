//! Suite `picture`: what the player sees, read from the mirror texture.
//!
//! Every case ends two frames with the same layers and then compares places of the mirror with
//! the colours they must have. [`math`] projects points of the layers forward into the mirror.
//! The headset may lie anywhere, but it must lie still.

use std::ptr::{null, null_mut, without_provenance_mut};

use oxivr_core::abi::*;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_LINESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_CULL_FRONT, D3D11_FILL_SOLID,
    D3D11_RASTERIZER_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT, ID3D11Buffer, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_TYPELESS;
use windows::core::{IUnknown, Interface};

use crate::checks::{Check, Outcome, sleep_ms, start_picture};
use crate::d3d11::{self, at, texture_desc};
use crate::graphics::{GREEN, Gpu, Picture, RED, Texture, WHITE, own};
use crate::libovr::{Api, Chain, Game, Layer, MirrorTexture, color, guid, plain};
use crate::math;
use crate::report::Report;
use crate::stencil;

/// Each group has its own session.
pub const GROUPS: [(&str, Check); 13] = [
    ("eye", |api, minor, r| on_stage(api, minor, r, eye)),
    ("flags", |api, minor, r| on_stage(api, minor, r, flags)),
    ("quad", |api, minor, r| on_stage(api, minor, r, quad)),
    ("cylinder", |api, minor, r| {
        on_stage(api, minor, r, cylinder)
    }),
    ("cube", |api, minor, r| on_stage(api, minor, r, cube)),
    ("matrix", |api, minor, r| on_stage(api, minor, r, matrix)),
    ("order", |api, minor, r| on_stage(api, minor, r, order)),
    ("depth", |api, minor, r| on_stage(api, minor, r, depth)),
    ("textures", |api, minor, r| {
        on_stage(api, minor, r, textures)
    }),
    ("state", |api, minor, r| on_stage(api, minor, r, state)),
    ("mirror", mirror),
    ("mirror errors", mirror_errors),
    ("stencil", stencil::check),
];

/// Linear red, green, blue and alpha.
type Color = [f32; 4];
/// A rectangle as parts of a texture (left, top, right, bottom) and its colour.
type Part = ([f32; 4], Color);
/// A pixel of the mirror and the red, green and blue that belong there.
type Spot = ([i32; 2], [u8; 3]);

const BLUE: Color = [0.0, 0.0, 1.0, 1.0];
const YELLOW: Color = [1.0, 1.0, 0.0, 1.0];
const BLACK: Color = [0.0, 0.0, 0.0, 1.0];
const CLEAR: Color = [0.0; 4];
/// Half the light of white; 188 in an `_SRGB` format.
const GREY: Color = [0.5, 0.5, 0.5, 1.0];

/// Upper left, upper right, lower left, lower right.
const FOUR: [Color; 4] = [RED, GREEN, BLUE, YELLOW];
const OTHER_FOUR: [Color; 4] = [YELLOW, BLUE, GREEN, RED];
/// The middles of the quarters of a picture, in the same order.
const QUARTERS: [[f32; 2]; 4] = [[0.25, 0.25], [0.75, 0.25], [0.25, 0.75], [0.75, 0.75]];

const SIZE: Sizei = Sizei { w: 256, h: 256 };
/// The largest difference of a colour channel.
const TOLERANCE: u8 = 6;

fn shown([r, g, b, _]: Color) -> [u8; 3] {
    [r, g, b].map(math::srgb)
}

/// `layer` over `below`, both with linear light.
fn over(layer: Color, below: Color) -> Color {
    std::array::from_fn(|i| (layer[i] + below[i] * (1.0 - layer[3])).min(1.0))
}

fn quarters([a, b, c, d]: [Color; 4]) -> [Part; 4] {
    [
        ([0.0, 0.0, 0.5, 0.5], a),
        ([0.5, 0.0, 1.0, 0.5], b),
        ([0.0, 0.5, 0.5, 1.0], c),
        ([0.5, 0.5, 1.0, 1.0], d),
    ]
}

fn whole(color: Color) -> [Part; 1] {
    [([0.0, 0.0, 1.0, 1.0], color)]
}

/// The four quarters of a picture and the colours in their middles.
fn in_quarters(colors: [Color; 4]) -> [([f32; 2], Color); 4] {
    std::array::from_fn(|i| (QUARTERS[i], colors[i]))
}

/// The same colours for both eyes. `place` finds the pixel for an eye and a part of the picture.
fn both_eyes(
    parts: &[([f32; 2], Color)],
    place: impl Fn(usize, [f32; 2]) -> [i32; 2],
) -> Vec<Spot> {
    let eyes = (0..2).flat_map(|eye| parts.iter().map(move |part| (eye, part)));
    eyes.map(|(eye, &(uv, color))| (place(eye, uv), shown(color)))
        .collect()
}

fn check_spots(r: &mut Report, name: &str, picture: &Picture, spots: &[Spot]) {
    let actual: Vec<_> = spots.iter().map(|&(at, _)| picture.rgb(at)).collect();
    let ok = spots.iter().zip(&actual).all(|((_, expected), actual)| {
        actual.is_some_and(|actual| {
            expected
                .iter()
                .zip(actual)
                .all(|(e, a)| e.abs_diff(a) <= TOLERANCE)
        })
    });
    let expected = format!("(pixel, colour) within {TOLERANCE}: {spots:?}");
    r.check(name, ok, &expected, actual);
}

/// Where the player looks in a frame.
#[derive(Clone, Copy)]
struct Look {
    head: Posef,
    /// `HmdToEyePose` of the frame
    offsets: [Posef; 2],
}

impl Look {
    fn eyes(&self) -> [Posef; 2] {
        self.offsets.map(|offset| math::compose(self.head, offset))
    }

    /// A pose relative to the head, in the space of the tracking origin.
    fn place(&self, pose: Posef) -> Posef {
        math::compose(self.head, pose)
    }

    /// `metres` in front of the head, facing it.
    fn ahead(&self, metres: f32) -> Posef {
        self.place(math::at(0.0, 0.0, -metres))
    }
}

/// A game with a mirror texture, and which part of which view the mirror shows where.
struct Stage<'a> {
    game: &'a Game,
    mirror: MirrorTexture<'a>,
    parts: [Recti; 2],
    fov: [FovPort; 2],
}

fn on_stage(
    api: &'static Api,
    minor: u32,
    r: &mut Report,
    group: fn(&Stage, &mut Report) -> Outcome,
) -> Outcome {
    let game = Game::start(api, minor)?;
    let stage = Stage::new(&game, true, &flat_mirror(&game))?;
    stage.start()?;
    group(&stage, r)
}

/// Both eyes side by side, each in the shape of its view, so nothing is cut.
fn flat_mirror(game: &Game) -> MirrorTextureDesc {
    let fov = game.hmd.default_eye_fov[0];
    let width = 512.0 * (fov.left + fov.right) / (fov.up + fov.down);
    MirrorTextureDesc {
        format: FORMAT_R8G8B8A8_UNORM_SRGB,
        width: 2 * width.round() as i32,
        height: 512,
        ..Default::default()
    }
}

impl<'a> Stage<'a> {
    fn new(game: &'a Game, with_options: bool, desc: &MirrorTextureDesc) -> Result<Self, String> {
        let one_eye = desc.options & (MIRROR_LEFT_EYE_ONLY | MIRROR_RIGHT_EYE_ONLY) != 0;
        let size = Sizei {
            w: desc.width / if one_eye { 1 } else { 2 },
            h: desc.height,
        };
        let parts = [0, 1].map(|eye| Recti {
            pos: Vector2i {
                x: if one_eye { 0 } else { eye * size.w },
                y: 0,
            },
            size,
        });
        let symmetric = desc.options & (MIRROR_FORCE_SYMMETRIC_FOV | MIRROR_POST_DISTORTION)
            == MIRROR_FORCE_SYMMETRIC_FOV;
        let fov = game.hmd.default_eye_fov.map(|mut fov| {
            if symmetric {
                fov.left = fov.left.min(fov.right);
                fov.right = fov.left;
                fov.up = fov.up.min(fov.down);
                fov.down = fov.up;
            }
            math::crop(fov, size)
        });
        Ok(Self {
            game,
            mirror: game.mirror(desc, with_options)?,
            parts,
            fov,
        })
    }

    /// The library drops frames until the runtime's session runs, and the mirror stays empty.
    fn start(&self) -> Outcome {
        match start_picture(self.game)? {
            true => Ok(()),
            false => Err("the picture does not start".into()),
        }
    }

    fn look(&self, index: i64, scale: Option<&ViewScaleDesc>) -> Look {
        let time = self.game.predicted(index);
        Look {
            head: self.game.tracking(time).head.pose,
            offsets: scale.map_or_else(|| self.offsets(), |scale| scale.poses),
        }
    }

    fn offsets(&self) -> [Posef; 2] {
        [0, 1].map(|eye| self.game.render_desc(eye).hmd_to_eye_pose)
    }

    fn scale(&self, scale: f32) -> ViewScaleDesc {
        ViewScaleDesc {
            poses: self.offsets(),
            scale,
        }
    }

    /// One frame with slots that may be empty.
    fn frame(
        &self,
        scale: Option<&ViewScaleDesc>,
        slots: &impl Fn(&Look) -> Vec<Option<Layer>>,
    ) -> Result<Look, String> {
        let index = self.game.begin_next()?;
        let look = self.look(index, scale);
        let slots = slots(&look);
        let list: Vec<_> = slots
            .iter()
            .map(|slot| slot.as_ref().map_or(null(), Layer::header))
            .collect();
        let result = self.game.end_with(index, &list, scale);
        self.game.api.ok("ovr_EndFrame", result)?;
        Ok(look)
    }

    /// Two frames and the mirror after them.
    fn show_slots(
        &self,
        scale: Option<&ViewScaleDesc>,
        slots: impl Fn(&Look) -> Vec<Option<Layer>>,
    ) -> Result<Shot<'_>, String> {
        self.frame(scale, &slots)?;
        let look = self.frame(scale, &slots)?;
        Ok(Shot {
            stage: self,
            look,
            picture: self.picture()?,
        })
    }

    fn show(&self, layers: impl Fn(&Look) -> Vec<Layer>) -> Result<Shot<'_>, String> {
        self.show_slots(Some(&self.scale(1.0)), |look| {
            layers(look).into_iter().map(Some).collect()
        })
    }

    fn picture(&self) -> Result<Picture, String> {
        self.mirror.picture()
    }

    /// The result of a frame with this layer. The frame then ends with a quad of the texture.
    fn refused(&self, layer: &Layer, chain: &Chain) -> Result<OvrResult, String> {
        let index = self.game.begin_next()?;
        let result = self.game.end(index, &[layer]);
        if result < 0 {
            let quad = self.quad(chain, Posef::IDENTITY, [1.0; 2]);
            let ended = self.game.end(index, &[&quad]);
            self.game.api.ok("ovr_EndFrame", ended)?;
        }
        Ok(result)
    }

    fn layer<B: Copy>(&self, layer_type: i32, body: B) -> Layer {
        Layer::new(self.game.minor, layer_type, body)
    }

    /// The whole textures, drawn from the eyes of this frame.
    fn eye_body(&self, look: &Look, [left, right]: [&Chain; 2]) -> EyeFovBody {
        EyeFovBody {
            color: [left.handle(), right.handle()],
            viewport: [full(left), full(right)],
            render_pose: look.eyes(),
            ..left.body()
        }
    }

    fn eyes(&self, look: &Look, chain: &Chain) -> Layer {
        self.layer(LAYER_EYE_FOV, self.eye_body(look, [chain; 2]))
    }

    fn quad(&self, chain: &Chain, pose: Posef, [x, y]: [f32; 2]) -> Layer {
        self.layer(LAYER_QUAD, quad_body(chain, pose, [x, y]))
    }

    fn chain(&self, parts: &[Part]) -> Result<Chain<'a>, String> {
        painted(self.game, &color(SIZE), parts)
    }
}

/// A frame and what the mirror shows of it.
struct Shot<'a> {
    stage: &'a Stage<'a>,
    look: Look,
    picture: Picture,
}

impl Shot<'_> {
    fn point(&self, eye: usize, point: Vector3f) -> [i32; 2] {
        let tangent = math::tangent(self.look.eyes()[eye], point);
        math::pixel(self.stage.fov[eye], self.stage.parts[eye], tangent)
    }

    /// A direction in the axes of a pose. The place of the pose does not count.
    fn direction(&self, eye: usize, axes: Posef, [x, y, z]: [f32; 3]) -> [i32; 2] {
        let from = Posef {
            position: self.look.eyes()[eye].position,
            ..axes
        };
        self.point(eye, math::compose(from, math::at(x, y, z)).position)
    }

    /// A part of a picture that was drawn with this pose and view.
    fn drawn(&self, eye: usize, pose: Posef, fov: FovPort, uv: [f32; 2]) -> [i32; 2] {
        let [right, up] = math::tangent_at(fov, uv);
        self.direction(eye, pose, [right, up, -1.0])
    }

    /// A part of an eye's picture as [`Stage::eye_body`] describes it.
    fn eye(&self, eye: usize, uv: [f32; 2]) -> [i32; 2] {
        let fov = self.stage.game.hmd.default_eye_fov[eye];
        self.drawn(eye, self.look.eyes()[eye], fov, uv)
    }

    fn check(&self, r: &mut Report, name: &str, spots: &[Spot]) {
        check_spots(r, name, &self.picture, spots);
    }

    fn check_eyes(&self, r: &mut Report, name: &str, parts: &[([f32; 2], Color)]) {
        self.check(r, name, &both_eyes(parts, |eye, uv| self.eye(eye, uv)));
    }

    /// `pose` is that of the quad in the space of the tracking origin.
    fn check_quad(
        &self,
        r: &mut Report,
        name: &str,
        pose: Posef,
        size: [f32; 2],
        parts: &[([f32; 2], Color)],
    ) {
        let spots = both_eyes(parts, |eye, uv| {
            self.point(eye, math::quad_point(pose, size, uv))
        });
        self.check(r, name, &spots);
    }

    /// The colour straight ahead of the head, 2 m away.
    fn check_centre(&self, r: &mut Report, name: &str, color: Color) {
        self.check_quad(
            r,
            name,
            self.look.ahead(2.0),
            [1.0; 2],
            &[([0.5; 2], color)],
        );
    }
}

fn full(chain: &Chain) -> Recti {
    rect(0, 0, chain.size.w, chain.size.h)
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Recti {
    Recti {
        pos: Vector2i { x, y },
        size: Sizei { w, h },
    }
}

fn quad_body(chain: &Chain, pose: Posef, [x, y]: [f32; 2]) -> QuadBody {
    QuadBody {
        color: chain.handle(),
        viewport: full(chain),
        pose,
        size: Vector2f { x, y },
    }
}

/// Draws the rectangles on a transparent ground and commits.
fn paint(game: &Game, chain: &Chain, parts: &[Part]) -> Outcome {
    let Sizei { w, h } = chain.size;
    let mut all = vec![(None, CLEAR)];
    for &([left, top, right, bottom], color) in parts {
        let texel = |part: f32, size: i32| (part * size as f32).round() as i32;
        let part = [
            texel(left, w),
            texel(top, h),
            texel(right, w),
            texel(bottom, h),
        ];
        all.push((Some(part), color));
    }
    game.gpu.fill(&chain.texture(-1)?, &chain.desc, &all)?;
    game.api.ok("ovr_CommitTextureSwapChain", chain.commit())
}

fn painted<'a>(
    game: &'a Game,
    desc: &TextureSwapChainDesc,
    parts: &[Part],
) -> Result<Chain<'a>, String> {
    let chain = game.chain(desc)?;
    paint(game, &chain, parts)?;
    Ok(chain)
}

/// Writes the first subresources of a texture, each with its row pitch, and commits.
fn uploaded<'a>(
    game: &'a Game,
    desc: &TextureSwapChainDesc,
    levels: &[(Vec<u8>, i32)],
) -> Result<Chain<'a>, String> {
    let chain = game.chain(desc)?;
    let texture = chain.texture(-1)?;
    for (i, (bytes, row_pitch)) in levels.iter().enumerate() {
        game.gpu
            .upload(&texture, desc, i as u32, bytes, *row_pitch as u32)?;
    }
    game.api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
    Ok(chain)
}

/// Texels and row pitch of a square `R8G8B8A8_UNORM_SRGB` picture with four quarters.
fn texels(size: i32, colors: [Color; 4]) -> (Vec<u8>, i32) {
    let half = size / 2;
    let texel = |x: i32, y: i32| {
        let color = colors[usize::from(x >= half) + 2 * usize::from(y >= half)];
        let [r, g, b] = shown(color);
        [r, g, b, (color[3] * 255.0).round() as u8]
    };
    let bytes = (0..size).flat_map(|y| (0..size).flat_map(move |x| texel(x, y)));
    (bytes.collect(), size * 4)
}

// Groups

fn eye(stage: &Stage, r: &mut Report) -> Outcome {
    let game = stage.game;
    let left = stage.chain(&quarters(FOUR))?;
    let right = stage.chain(&quarters(OTHER_FOUR))?;
    let red = stage.chain(&whole(RED))?;
    let blue = stage.chain(&whole(BLUE))?;
    let eye_fov = |body| vec![stage.layer(LAYER_EYE_FOV, body)];
    let spots = |shot: &Shot, colors: [[Color; 4]; 2]| -> Vec<Spot> {
        (0..2)
            .flat_map(|eye| in_quarters(colors[eye]).map(|part| (eye, part)))
            .map(|(eye, (uv, color))| (shot.eye(eye, uv), shown(color)))
            .collect()
    };
    const NOTHING: [Color; 4] = [BLACK; 4];

    let shot = stage.show(|look| eye_fov(stage.eye_body(look, [&left, &right])))?;
    shot.check(r, "a texture per eye", &spots(&shot, [FOUR, OTHER_FOUR]));
    let shot = stage.show(|look| {
        let mut body = stage.eye_body(look, [&left; 2]);
        body.color[1] = null_mut();
        eye_fov(body)
    })?;
    shot.check(r, "right texture NULL", &spots(&shot, [FOUR; 2]));

    let desc = color(Sizei { w: 512, h: 256 });
    let wide = game.chain(&desc)?;
    let beside = |[l, t, r, b]: [f32; 4], x: f32| [x + l / 2.0, t, x + r / 2.0, b];
    let parts: Vec<Part> = [(0.0, FOUR), (0.5, OTHER_FOUR)]
        .into_iter()
        .flat_map(|(x, colors)| quarters(colors).map(|(part, color)| (beside(part, x), color)))
        .collect();
    paint(game, &wide, &parts)?;
    let shot = stage.show(|look| {
        eye_fov(EyeFovBody {
            viewport: [rect(0, 0, 256, 256), rect(256, 0, 256, 256)],
            ..stage.eye_body(look, [&wide; 2])
        })
    })?;
    let name = "one texture with two viewports";
    shot.check(r, name, &spots(&shot, [FOUR, OTHER_FOUR]));

    // The right half of the view shows the left half of the texture.
    let inner = [BLACK, RED, BLACK, BLUE];
    for (name, viewport, colors) in [
        ("partly outside", [rect(-128, 0, 256, 256); 2], [inner; 2]),
        (
            "wholly outside",
            [rect(1000, -1000, 256, 256); 2],
            [NOTHING; 2],
        ),
        (
            "zero for the left eye",
            [rect(0, 0, 0, 0), full(&left)],
            [NOTHING, FOUR],
        ),
        (
            "negative for the right eye",
            [full(&left), rect(256, 0, -256, 256)],
            [FOUR, NOTHING],
        ),
    ] {
        let shot = stage.show(|look| {
            eye_fov(EyeFovBody {
                viewport,
                ..stage.eye_body(look, [&left; 2])
            })
        })?;
        shot.check(r, &format!("viewport {name}"), &spots(&shot, colors));
    }

    // Around the middle of the picture, because its rim leaves the view.
    let near = [[0.4, 0.4], [0.6, 0.4], [0.4, 0.6], [0.6, 0.6]];
    let near: [_; 4] = std::array::from_fn(|i| (near[i], FOUR[i]));
    for head_locked in [false, true] {
        let turned = |look: &Look| {
            // One metre aside: only the rotation counts.
            let turn = Posef {
                position: Vector3f {
                    x: 1.0,
                    ..Default::default()
                },
                ..math::yaw(20.0)
            };
            let eyes = if head_locked {
                look.offsets
            } else {
                look.eyes()
            };
            eyes.map(|eye| math::compose(eye, turn))
        };
        let shot = stage.show(|look| {
            let layer = stage.layer(
                LAYER_EYE_FOV,
                EyeFovBody {
                    render_pose: turned(look),
                    ..stage.eye_body(look, [&left; 2])
                },
            );
            vec![layer.with_flags(if head_locked {
                LAYER_FLAG_HEAD_LOCKED
            } else {
                0
            })]
        })?;
        let poses = shot
            .look
            .eyes()
            .map(|eye| math::compose(eye, math::yaw(20.0)));
        let mut spots = both_eyes(&near, |eye, uv| {
            shot.drawn(eye, poses[eye], game.hmd.default_eye_fov[eye], uv)
        });
        // The picture ends before the right edge of the view.
        spots.extend(both_eyes(&[([0.96, 0.5], BLACK)], |eye, uv| {
            shot.eye(eye, uv)
        }));
        let name = if head_locked { ", head-locked" } else { "" };
        shot.check(r, &format!("turned by 20 degrees{name}"), &spots);
    }

    let shot = stage.show(|look| {
        let mut body = stage.eye_body(look, [&left; 2]);
        body.render_pose[0].orientation.x = f32::NAN;
        eye_fov(body)
    })?;
    let name = "NaN rotation for the left eye";
    shot.check(r, name, &spots(&shot, [NOTHING, FOUR]));

    // Of the eyes in the view scale only the position counts. The game draws from where its eyes
    // really are, so a turn that the library believed would move the panel or the picture.
    let turned = ViewScaleDesc {
        poses: stage
            .offsets()
            .map(|eye| math::compose(eye, math::yaw(30.0))),
        scale: 1.0,
    };
    let real = |look: &Look| Look {
        offsets: stage.offsets(),
        ..*look
    };
    for (name, scale) in [
        ("view scale without a turn", stage.scale(1.0)),
        ("view scale turned by 30 degrees", turned),
    ] {
        let shot = stage.show_slots(Some(&scale), |look| {
            let look = real(look);
            let panel = stage.quad(&blue, look.ahead(2.0), [0.3; 2]);
            vec![Some(stage.eyes(&look, &left)), Some(panel)]
        })?;
        let shot = Shot {
            look: real(&shot.look),
            ..shot
        };
        shot.check_eyes(r, name, &in_quarters(FOUR));
        shot.check_centre(r, &format!("{name}, panel"), BLUE);
    }

    // The panel lies where only the headset sees, not the picture of the game.
    let mut narrow = game.hmd.default_eye_fov;
    narrow[1].right *= 0.4;
    let side = game.hmd.default_eye_fov[1].right * 0.75;
    let panel = |look: &Look| math::compose(look.eyes()[1], math::at(side * 2.0, 0.0, -2.0));
    let shot = stage.show(|look| {
        vec![
            stage.layer(
                LAYER_EYE_FOV,
                EyeFovBody {
                    fov: narrow,
                    ..stage.eye_body(look, [&left; 2])
                },
            ),
            stage.quad(&red, panel(look), [0.4; 2]),
        ]
    })?;
    let mut seen: Vec<Spot> = in_quarters(FOUR)
        .into_iter()
        .map(|(uv, color)| {
            let pose = shot.look.eyes()[1];
            (shot.drawn(1, pose, narrow[1], uv), shown(color))
        })
        .collect();
    let centre = panel(&shot.look).position;
    seen.push((shot.point(1, centre), shown(RED)));
    // Between the picture, which ends at 0.4, and the panel.
    let gap = game.hmd.default_eye_fov[1].right * 0.5;
    let gap = shot.direction(1, shot.look.eyes()[1], [gap, 0.3, -1.0]);
    seen.push((gap, shown(BLACK)));
    shot.check(r, "narrow right view with a quad beside it", &seen);

    let half = game.hmd.default_eye_fov.map(|fov| FovPort {
        up: fov.up / 2.0,
        down: fov.down / 2.0,
        left: fov.left / 2.0,
        right: fov.right / 2.0,
    });
    let shot = stage.show(|look| {
        let second = EyeFovBody {
            fov: half,
            ..stage.eye_body(look, [&blue; 2])
        };
        vec![stage.eyes(look, &red), stage.layer(LAYER_EYE_FOV, second)]
    })?;
    let parts = [
        ([0.5, 0.5], BLUE),
        ([0.12, 0.5], RED),
        ([0.88, 0.5], RED),
        ([0.5, 0.12], RED),
        ([0.5, 0.88], RED),
    ];
    shot.check_eyes(r, "second eye layer with another view", &parts);
    Ok(())
}

fn flags(stage: &Stage, r: &mut Report) -> Outcome {
    let game = stage.game;
    let chain = stage.chain(&quarters(FOUR))?;
    // Rows 0..64, 64..128, 128..192 and 192..256 in memory.
    let bands: [Part; 4] = std::array::from_fn(|i| {
        let top = i as f32 / 4.0;
        ([0.0, top, 1.0, top + 0.25], FOUR[i])
    });
    let bands = stage.chain(&bands)?;
    let size = [2.0, 2.0];
    let [a, b, c, d] = FOUR;
    // The upper half of the picture reads the lower half of the memory.
    let upper = rect(0, 0, 256, 128);
    let eighths = |colors: [Color; 4]| -> [([f32; 2], Color); 4] {
        std::array::from_fn(|i| ([0.5, 0.125 + 0.25 * i as f32], colors[i]))
    };
    let both_halves = [([0.5, 0.25], d), ([0.5, 0.75], c)];
    for (name, layer_type) in [
        ("eye", LAYER_EYE_FOV),
        ("quad", LAYER_QUAD),
        ("matrix", LAYER_EYE_MATRIX),
    ] {
        let show = |chain: &Chain, viewport: Recti| {
            stage.show(|look| {
                let body = EyeFovBody {
                    viewport: [viewport; 2],
                    ..stage.eye_body(look, [chain; 2])
                };
                let layer = match layer_type {
                    LAYER_EYE_FOV => stage.layer(layer_type, body),
                    LAYER_QUAD => {
                        let pose = look.ahead(2.0);
                        let quad = quad_body(chain, pose, size);
                        stage.layer(layer_type, QuadBody { viewport, ..quad })
                    }
                    _ => stage.layer(layer_type, matrix_body(body)),
                };
                vec![layer.with_flags(LAYER_FLAG_BOTTOM_LEFT)]
            })
        };
        let check = |shot: Shot, r: &mut Report, viewport: &str, parts: &[([f32; 2], Color)]| {
            let name = format!("bottom-left {name}, {viewport}");
            if layer_type == LAYER_QUAD {
                shot.check_quad(r, &name, shot.look.ahead(2.0), size, parts);
            } else {
                shot.check_eyes(r, &name, parts);
            }
        };
        let turned = in_quarters([c, d, a, b]);
        let same = in_quarters(FOUR);
        // The matrix gives texture coordinates; only the viewport is mirrored for it.
        let is_matrix = layer_type == LAYER_EYE_MATRIX;
        let shot = show(&chain, full(&chain))?;
        let parts = if is_matrix { &same } else { &turned };
        check(shot, r, "whole texture", parts);
        let shot = show(&bands, upper)?;
        if is_matrix {
            check(shot, r, "upper half", &eighths([BLACK, BLACK, c, d]));
        } else {
            check(shot, r, "upper half", &both_halves);
        }
    }

    let green = stage.chain(&whole(GREEN))?;
    let far = depth_chain(game, FORMAT_D32_FLOAT, 1, 50.0, PROJECTION)?;
    let faces = cube_chain(game, [GREEN; 6], 1)?;
    let layers = |look: &Look| -> Vec<(&str, Layer)> {
        let body = stage.eye_body(look, [&green; 2]);
        let multires = MultiresBody {
            eye_fov: body,
            layout: 0,
            octilinear: Default::default(),
        };
        let direct = DirectBody {
            color: body.color,
            viewport: body.viewport,
        };
        let cube = CubeBody {
            orientation: look.head.orientation,
            color: faces.handle(),
        };
        let mut layers = vec![
            ("eye", stage.layer(LAYER_EYE_FOV, body)),
            ("eye with depth", scene(stage, look, &green, &far)),
            ("quad", stage.quad(&green, look.ahead(2.0), [1.0; 2])),
            ("matrix", stage.layer(LAYER_EYE_MATRIX, matrix_body(body))),
            ("multires", stage.layer(LAYER_EYE_FOV_MULTIRES, multires)),
            ("direct", stage.layer(LAYER_DIRECT, direct)),
            ("cube", stage.layer(LAYER_CUBE, cube)),
        ];
        if game.minor >= 25 {
            let around = arc(&green, look.head, 2.0, 1.0, 1.0);
            layers.push(("cylinder", stage.layer(LAYER_CYLINDER, around)));
        }
        layers
    };
    let names: Vec<_> = layers(&stage.look(0, None)).iter().map(|l| l.0).collect();
    for (i, name) in names.into_iter().enumerate() {
        let shot = stage.show(|look| {
            let (_, layer) = layers(look).swap_remove(i);
            vec![layer.with_flags(LAYER_FLAG_HIGH_QUALITY)]
        })?;
        shot.check_centre(r, &format!("high quality {name}"), GREEN);
    }
    Ok(())
}

fn quad(stage: &Stage, r: &mut Report) -> Outcome {
    let game = stage.game;
    let chain = stage.chain(&quarters(FOUR))?;
    let parts = in_quarters(FOUR);
    let outside = [[-0.1, 0.5], [1.1, 0.5], [0.5, -0.15], [0.5, 1.15]].map(|uv| (uv, BLACK));

    // Not in the middle, so a mirrored axis is seen.
    let size = [1.0, 0.7];
    let place = math::at(0.15, 0.1, -2.0);
    let shot = stage.show(|look| vec![stage.quad(&chain, look.place(place), size)])?;
    let pose = shot.look.place(place);
    let all = [&parts[..], &outside].concat();
    shot.check_quad(r, "place and size", pose, size, &all);

    let back = math::compose(place, math::yaw(180.0));
    let shot = stage.show(|look| vec![stage.quad(&chain, look.place(back), size)])?;
    let pose = shot.look.place(back);
    shot.check_quad(r, "from behind", pose, size, &parts);

    for size in [[-1.0, 0.7], [1.0, -0.7]] {
        let shot = stage.show(|look| vec![stage.quad(&chain, look.place(place), size)])?;
        let pose = shot.look.place(place);
        shot.check_quad(r, &format!("size {size:?} is mirrored"), pose, size, &parts);
    }
    for empty in [[0.0, 0.7], [1.0, 0.0], [f32::NAN, 0.7], [1.0, f32::NAN]] {
        let shot = stage.show(|look| vec![stage.quad(&chain, look.place(place), empty)])?;
        let pose = shot.look.place(place);
        let nothing = [&in_quarters([BLACK; 4])[..], &[([0.5; 2], BLACK)]].concat();
        let name = format!("size {empty:?} shows nothing");
        shot.check_quad(r, &name, pose, size, &nothing);
    }

    let aside = math::compose(place, math::yaw(20.0));
    for (name, by, colors) in [
        ("rotation of length 2", 2.0, FOUR),
        ("NaN rotation shows nothing", f32::NAN, [BLACK; 4]),
    ] {
        let shot = stage.show(|look| {
            let mut pose = look.place(aside);
            let Quatf { x, y, z, w } = &mut pose.orientation;
            for part in [x, y, z, w] {
                *part *= by;
            }
            vec![stage.quad(&chain, pose, size)]
        })?;
        let pose = shot.look.place(aside);
        shot.check_quad(r, name, pose, size, &in_quarters(colors));
    }

    let [a, _, c, _] = FOUR;
    for (name, viewport, colors) in [
        ("left half", rect(0, 0, 128, 256), [a, a, c, c]),
        (
            "partly outside",
            rect(-128, 0, 256, 256),
            [BLACK, a, BLACK, c],
        ),
    ] {
        let shot = stage.show(|look| {
            let body = quad_body(&chain, look.place(place), size);
            vec![stage.layer(LAYER_QUAD, QuadBody { viewport, ..body })]
        })?;
        let pose = shot.look.place(place);
        let name = format!("viewport {name}");
        shot.check_quad(r, &name, pose, size, &in_quarters(colors));
    }

    // So near that a mono picture has the wrong colour at one of the two places.
    let (near, size) = (math::at(0.0, 0.0, -0.25), [0.25; 2]);
    let middle = [([0.45, 0.25], RED), ([0.55, 0.25], GREEN)];
    let equal = ViewScaleDesc {
        poses: [Posef::IDENTITY; 2],
        scale: 1.0,
    };
    for (name, scale) in [
        ("equal eye offsets give a mono picture", Some(&equal)),
        ("NULL view scale gives a stereo picture", None),
    ] {
        let layers = |look: &Look| vec![Some(stage.quad(&chain, look.place(near), size))];
        let shot = stage.show_slots(scale, layers)?;
        shot.check_quad(r, name, shot.look.place(near), size, &middle);
    }

    let origin = game.set_origin(TRACKING_ORIGIN_FLOOR_LEVEL);
    game.api.ok("ovr_SetTrackingOriginType", origin)?;
    let size = [1.0, 0.7];
    for head_locked in [false, true] {
        let shot = stage.show(|look| {
            vec![if head_locked {
                let layer = stage.quad(&chain, place, size);
                layer.with_flags(LAYER_FLAG_HEAD_LOCKED)
            } else {
                stage.quad(&chain, look.place(place), size)
            }]
        })?;
        let name = if head_locked { ", head-locked" } else { "" };
        let pose = shot.look.place(place);
        shot.check_quad(r, &format!("floor level{name}"), pose, size, &all);
    }
    Ok(())
}

/// The whole texture on a cylinder around `pose`.
fn arc(chain: &Chain, pose: Posef, radius: f32, angle: f32, aspect: f32) -> CylinderBody {
    CylinderBody {
        color: chain.handle(),
        viewport: full(chain),
        pose,
        radius,
        angle,
        aspect,
    }
}

fn cylinder(stage: &Stage, r: &mut Report) -> Outcome {
    let chain = stage.chain(&quarters(FOUR))?;
    let layer = |body| stage.layer(LAYER_CYLINDER, body);
    let good = arc(&chain, Posef::IDENTITY, 1.0, 1.0, 1.0);
    if stage.game.minor < 25 {
        let result = stage.refused(&layer(good), &chain)?;
        r.equal("with a short header", ERROR_INVALID_PARAMETER, result);
        return Ok(());
    }
    for (name, body) in [
        (
            "radius 0",
            CylinderBody {
                radius: 0.0,
                ..good
            },
        ),
        ("angle 0", CylinderBody { angle: 0.0, ..good }),
        (
            "angle 2 pi",
            CylinderBody {
                angle: std::f32::consts::TAU,
                ..good
            },
        ),
        (
            "aspect NaN",
            CylinderBody {
                aspect: f32::NAN,
                ..good
            },
        ),
    ] {
        let result = stage.refused(&layer(body), &chain)?;
        r.equal(name, ERROR_INVALID_PARAMETER, result);
    }

    let parts = in_quarters(FOUR);
    let edges = [
        ([0.05, 0.25], RED),
        ([0.95, 0.25], GREEN),
        ([0.05, 0.75], BLUE),
        ([0.95, 0.75], YELLOW),
        ([-0.08, 0.5], BLACK),
        ([1.08, 0.5], BLACK),
        ([0.5, -0.1], BLACK),
        ([0.5, 1.1], BLACK),
    ];
    let all = [&parts[..], &edges].concat();
    let facing = |x, z, degrees| math::compose(math::at(x, 0.0, z), math::yaw(degrees));
    let left_half = rect(0, 0, 128, 256);
    let [a, _, c, _] = FOUR;
    let around = (facing(0.1, -0.3, 0.0), 1.0, 1.5);
    // The axis is 3 m ahead and the radius 2 m, so the head is outside.
    let far_side = (facing(0.0, -3.0, 0.0), 2.0, 1.0);
    let near_side = (facing(0.0, -3.0, 180.0), 2.0, 1.0);
    for (name, (place, radius, aspect), viewport, parts) in [
        ("around the head", around, full(&chain), &all[..]),
        (
            "partial viewport",
            around,
            left_half,
            &in_quarters([a, a, c, c]),
        ),
        ("far side from outside", far_side, full(&chain), &parts),
        (
            "near side from outside",
            near_side,
            full(&chain),
            &in_quarters([BLACK; 4]),
        ),
    ] {
        let shot = stage.show(|look| {
            let body = arc(&chain, look.place(place), radius, 1.0, aspect);
            vec![layer(CylinderBody { viewport, ..body })]
        })?;
        let pose = shot.look.place(place);
        let spots = both_eyes(parts, |eye, uv| {
            shot.point(eye, math::cylinder_point(pose, radius, 1.0, aspect, uv))
        });
        shot.check(r, name, &spots);
    }
    Ok(())
}

/// One or more cubes. The first one has these faces, the others are white.
fn cube_chain(game: &Game, faces: [Color; 6], cubes: i32) -> Result<Chain<'_>, String> {
    let desc = TextureSwapChainDesc {
        texture_type: TEXTURE_CUBE,
        array_size: 6 * cubes,
        ..color(Sizei { w: 64, h: 64 })
    };
    let slices: Vec<_> = (0..6 * cubes as usize)
        .map(|slice| texels(64, [faces.get(slice).copied().unwrap_or(WHITE); 4]))
        .collect();
    uploaded(game, &desc, &slices)
}

fn cube(stage: &Stage, r: &mut Report) -> Outcome {
    let game = stage.game;
    let faces = [RED, GREEN, BLUE, YELLOW, [0.0, 1.0, 1.0, 1.0], GREY];
    let one = cube_chain(game, faces, 1)?;
    let two = cube_chain(game, faces, 2)?;
    let show = |chain: &Chain, turn: Posef, flags: u32| {
        stage.show(|look| {
            let pose = if flags & LAYER_FLAG_HEAD_LOCKED != 0 {
                turn
            } else {
                look.place(turn)
            };
            let body = CubeBody {
                orientation: pose.orientation,
                color: chain.handle(),
            };
            vec![stage.layer(LAYER_CUBE, body).with_flags(flags)]
        })
    };
    let ahead = |shot: &Shot| {
        let place = |eye| shot.direction(eye, shot.look.head, [0.0, 0.0, -1.0]);
        [place(0), place(1)]
    };
    // Each turn brings the axis of its face to the front. Straight ahead is -Z, face 5.
    let turns = [
        ("+X", math::yaw(90.0)),
        ("-X", math::yaw(-90.0)),
        ("+Y", math::pitch(-90.0)),
        ("-Y", math::pitch(90.0)),
        ("+Z", math::yaw(180.0)),
        ("-Z", Posef::IDENTITY),
    ];
    for ((axis, turn), color) in turns.into_iter().zip(faces) {
        let shot = show(&one, turn, 0)?;
        let spots = ahead(&shot).map(|at| (at, shown(color)));
        shot.check(r, &format!("face {axis}"), &spots);
    }
    for (name, chain, flags) in [
        ("head-locked", &one, LAYER_FLAG_HEAD_LOCKED),
        ("array shows the first cube", &two, 0),
    ] {
        for ((axis, turn), color) in [turns[0], turns[5]].into_iter().zip([RED, GREY]) {
            let shot = show(chain, turn, flags)?;
            let spots = ahead(&shot).map(|at| (at, shown(color)));
            shot.check(r, &format!("{name}, face {axis}"), &spots);
        }
    }

    let slices: Vec<_> = (0..6)
        .map(|face| texels(64, if face == 5 { FOUR } else { [BLACK; 4] }))
        .collect();
    let desc = TextureSwapChainDesc {
        texture_type: TEXTURE_CUBE,
        array_size: 6,
        ..color(Sizei { w: 64, h: 64 })
    };
    let picture = uploaded(game, &desc, &slices)?;
    let shot = show(&picture, Posef::IDENTITY, 0)?;
    // Direct3D names the faces for an outside with +Z ahead, so from inside this face has its
    // left half on the right.
    let mut spots = Vec::new();
    for eye in 0..2 {
        for (right, up, color) in [
            (0.3, 0.3, RED),
            (-0.3, 0.3, GREEN),
            (0.3, -0.3, BLUE),
            (-0.3, -0.3, YELLOW),
        ] {
            let at = shot.direction(eye, shot.look.head, [right, up, -1.0]);
            spots.push((at, shown(color)));
        }
    }
    shot.check(r, "quarters of the face ahead", &spots);

    // The levels that the game leaves white must not show, and no level may pass for a face.
    let desc = TextureSwapChainDesc {
        mips: 0,
        misc_flags: TEXTURE_MISC_AUTO_GENERATE_MIPS,
        ..desc
    };
    let slices: Vec<_> = faces
        .into_iter()
        .flat_map(|face| {
            (0..7).map(move |level| texels(64 >> level, [if level == 0 { face } else { WHITE }; 4]))
        })
        .collect();
    let auto = uploaded(game, &desc, &slices)?;
    for ((axis, turn), color) in [turns[0], turns[5]].into_iter().zip([RED, GREY]) {
        let shot = show(&auto, turn, 0)?;
        let spots = ahead(&shot).map(|at| (at, shown(color)));
        shot.check(r, &format!("AutoGenerateMips, face {axis}"), &spots);
    }
    Ok(())
}

/// The matrix layer that shows a whole texture like an eye layer.
fn matrix_body(body: EyeFovBody) -> EyeMatrixBody {
    let matrix = body.fov.map(|fov| {
        let (width, height) = (fov.left + fov.right, fov.up + fov.down);
        // From tangents to the right and down to parts of the texture.
        let m = [
            [1.0 / width, 0.0, fov.left / width, 0.0],
            [0.0, 1.0 / height, fov.up / height, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        Matrix4f { m }
    });
    EyeMatrixBody {
        color: body.color,
        viewport: body.viewport,
        render_pose: body.render_pose,
        matrix,
        sample_time: body.sample_time,
    }
}

fn matrix(stage: &Stage, r: &mut Report) -> Outcome {
    let chain = stage.chain(&quarters(FOUR))?;
    let parts = in_quarters(FOUR);
    let [a, _, c, _] = FOUR;
    for (name, viewport, parts) in [
        ("equal to an eye layer", full(&chain), parts),
        (
            "viewport only cuts",
            rect(0, 0, 128, 256),
            in_quarters([a, BLACK, c, BLACK]),
        ),
    ] {
        let shot = stage.show(|look| {
            let body = EyeFovBody {
                viewport: [viewport; 2],
                ..stage.eye_body(look, [&chain; 2])
            };
            vec![stage.layer(LAYER_EYE_MATRIX, matrix_body(body))]
        })?;
        shot.check_eyes(r, &format!("matrix {name}"), &parts);
    }

    let multires = |look: &Look, chain, layout, viewport, octilinear| {
        let eye_fov = EyeFovBody {
            viewport: [viewport; 2],
            ..stage.eye_body(look, [chain; 2])
        };
        let body = MultiresBody {
            eye_fov,
            layout,
            octilinear: [octilinear; 2],
        };
        vec![stage.layer(LAYER_EYE_FOV_MULTIRES, body)]
    };
    let warp = Octilinear {
        warp_left: 2.0,
        warp_right: 1.5,
        warp_up: 1.0,
        warp_down: 3.0,
        size_left: 200.0,
        size_right: 240.0,
        size_up: 220.0,
        size_down: 180.0,
    };
    let shot = stage.show(|look| multires(look, &chain, 0, full(&chain), warp))?;
    shot.check_eyes(r, "multires layout 0 is an eye layer", &parts);

    // Squares of 40 texels at the places that the layout gives for four view directions.
    let viewport = rect(16, 8, 440, 400);
    let clips = [[-0.3, 0.3], [0.3, 0.3], [-0.3, -0.3], [0.3, -0.3]];
    let marks: [Part; 4] = std::array::from_fn(|i| {
        let [x, y] = math::octilinear(&warp, clips[i]);
        let part = |texel: f32| texel / 512.0;
        let (x, y) = (x + 16.0, y + 8.0);
        let square = [x - 20.0, y - 20.0, x + 20.0, y + 20.0].map(part);
        (square, FOUR[i])
    });
    let size = Sizei { w: 512, h: 512 };
    let marked = painted(stage.game, &color(size), &marks)?;
    let layout = TEXTURE_LAYOUT_OCTILINEAR;
    let shot = stage.show(|look| multires(look, &marked, layout, viewport, warp))?;
    let parts: [_; 4] = std::array::from_fn(|i| {
        let [x, y] = clips[i];
        ([(x + 1.0) / 2.0, (1.0 - y) / 2.0], FOUR[i])
    });
    let black = [([0.5, 0.5], BLACK), ([0.1, 0.1], BLACK)];
    let parts = [&parts[..], &black].concat();
    shot.check_eyes(r, "multires with four warps", &parts);

    let direct = |look: &Look| {
        let EyeFovBody {
            color, viewport, ..
        } = stage.eye_body(look, [&chain; 2]);
        vec![stage.layer(LAYER_DIRECT, DirectBody { color, viewport })]
    };
    let shot = stage.show(direct)?;
    let corners = [([0.05, 0.05], RED), ([0.95, 0.95], YELLOW)];
    let parts = [&in_quarters(FOUR)[..], &corners].concat();
    shot.check_eyes(r, "direct fills the view", &parts);
    Ok(())
}

fn order(stage: &Stage, r: &mut Report) -> Outcome {
    let game = stage.game;
    let red = stage.chain(&whole(RED))?;
    let green = stage.chain(&whole(GREEN))?;
    let blue = stage.chain(&whole(BLUE))?;
    let quad = |chain, look: &Look, x: f32, size: f32| {
        let pose = look.place(math::at(x, 0.0, -2.0));
        stage.quad(chain, pose, [size; 2])
    };
    // Along a line through the middle, 2 m wide and 2 m ahead.
    let line = |shot: &Shot, r: &mut Report, name: &str, parts: &[(f32, Color)]| {
        let parts: Vec<_> = parts
            .iter()
            .map(|&(x, c)| ([0.5 + x / 2.0, 0.5], c))
            .collect();
        shot.check_quad(r, name, shot.look.ahead(2.0), [2.0; 2], &parts);
    };

    let steps = [(0.0, BLUE), (0.4, GREEN), (0.8, RED)];
    let shot = stage.show(|look| {
        vec![
            stage.eyes(look, &red),
            quad(&green, look, 0.0, 1.2),
            quad(&blue, look, 0.0, 0.4),
        ]
    })?;
    line(&shot, r, "three layers", &steps);
    let shot = stage.show_slots(Some(&stage.scale(1.0)), |look| {
        vec![
            None,
            Some(stage.eyes(look, &red)),
            None,
            Some(quad(&green, look, 0.0, 1.2)),
            Some(stage.layer(LAYER_DISABLED, quad_body(&red, look.ahead(1.0), [9.0; 2]))),
            Some(quad(&blue, look, 0.0, 0.4)),
        ]
    })?;
    line(&shot, r, "NULL and disabled layers between", &steps);
    let shot = stage.show(|look| {
        let mut layers = vec![stage.eyes(look, &red)];
        layers.extend((0..14).map(|_| quad(&green, look, -0.7, 0.4)));
        layers.push(quad(&blue, look, 0.0, 0.4));
        layers.push(quad(&blue, look, 0.7, 0.4));
        layers
    })?;
    let parts = [(-0.7, GREEN), (0.0, BLUE), (0.7, RED)];
    line(&shot, r, "layer 17 is left out", &parts);

    let half = stage.chain(&[([0.0, 0.0, 0.5, 1.0], RED)])?;
    let white = stage.chain(&whole(WHITE))?;
    let shot = stage.show(|look| vec![quad(&white, look, 0.0, 2.0), stage.eyes(look, &half)])?;
    let parts = [(-0.7, RED), (0.7, WHITE)];
    line(&shot, r, "quad below an eye layer", &parts);
    let shot = stage.show(|look| vec![quad(&green, look, 0.0, 0.4)])?;
    let parts = [(-0.7, BLACK), (0.0, GREEN), (0.7, BLACK)];
    line(&shot, r, "frame without the eye layer before it", &parts);

    let half_blue = [0.0, 0.0, 0.5, 0.5];
    for (name, layer) in [
        ("alpha 0.5", half_blue),
        ("alpha 0 with colour adds", [0.0, 0.5, 0.0, 0.0]),
        ("alpha 1 with half the light", GREY),
    ] {
        let cover = stage.chain(&whole(layer))?;
        let shot = stage.show(|look| vec![stage.eyes(look, &red), stage.eyes(look, &cover)])?;
        shot.check_eyes(r, name, &in_quarters([over(layer, RED); 4]));
    }

    let base = TextureSwapChainDesc {
        static_image: 1,
        ..color(SIZE)
    };
    let base = uploaded(game, &base, &[texels(SIZE.w, FOUR)])?;
    let cover = stage.chain(&whole(half_blue))?;
    let mixed = in_quarters(FOUR.map(|color| over(half_blue, color)));
    for frame in 1..=5 {
        let scale = stage.scale(1.0);
        let look = stage.frame(Some(&scale), &|look| {
            vec![
                Some(stage.eyes(look, &base)),
                Some(stage.eyes(look, &cover)),
            ]
        })?;
        let picture = stage.picture()?;
        let shot = Shot {
            stage,
            look,
            picture,
        };
        shot.check_eyes(
            r,
            &format!("static base below a cover, frame {frame}"),
            &mixed,
        );
    }
    let after = game.gpu.read_back(&base.texture(0)?, &base.desc)?.bytes;
    let changed = after.iter().zip(texels(SIZE.w, FOUR).0);
    let changed = changed.filter(|(after, before)| **after != *before).count();
    r.equal("changed bytes of the static base", 0, changed);
    Ok(())
}

/// The elements of a projection with the near plane at 0.1 m and the far plane at 100 m.
const PROJECTION: TimewarpProjectionDesc = projection(0.1, 100.0);

const fn projection(near: f32, far: f32) -> TimewarpProjectionDesc {
    TimewarpProjectionDesc {
        projection22: -far / (far - near),
        projection23: -near * far / (far - near),
        projection32: -1.0,
    }
}

/// The depth value of a point `metres` ahead.
fn depth_at(projection: TimewarpProjectionDesc, metres: f32) -> f32 {
    let z = -metres;
    (projection.projection22 * z + projection.projection23) / (projection.projection32 * z)
}

fn depth_desc(format: i32, samples: i32) -> TextureSwapChainDesc {
    TextureSwapChainDesc {
        samples,
        ..plain(format, TEXTURE_BIND_DEPTH_STENCIL, SIZE)
    }
}

/// A depth texture in which everything is `metres` away.
fn depth_chain(
    game: &Game,
    format: i32,
    samples: i32,
    metres: f32,
    projection: TimewarpProjectionDesc,
) -> Result<Chain<'_>, String> {
    let chain = game.chain(&depth_desc(format, samples))?;
    let value = depth_at(projection, metres);
    game.gpu
        .fill_depth(&chain.texture(-1)?, &chain.desc, value)?;
    game.api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
    Ok(chain)
}

fn depth_body(stage: &Stage, look: &Look, color: &Chain, depth: &Chain) -> EyeFovDepthBody {
    EyeFovDepthBody {
        eye_fov: stage.eye_body(look, [color; 2]),
        depth: [depth.handle(); 2],
        projection: PROJECTION,
    }
}

/// An eye layer with depth.
fn scene(stage: &Stage, look: &Look, color: &Chain, depth: &Chain) -> Layer {
    let body = depth_body(stage, look, color, depth);
    stage.layer(LAYER_EYE_FOV_DEPTH, body)
}

fn depth(stage: &Stage, r: &mut Report) -> Outcome {
    let game = stage.game;
    let red = stage.chain(&whole(RED))?;
    let green = stage.chain(&whole(GREEN))?;
    let blue = stage.chain(&whole(BLUE))?;
    let panel = |chain, look: &Look, metres| stage.quad(chain, look.ahead(metres), [1.0; 2]);
    // A red scene and a green panel 2 m ahead. `change` makes the case.
    let shown_with = |depth: &Chain, change: &dyn Fn(&mut EyeFovDepthBody)| {
        stage.show(|look| {
            let mut body = depth_body(stage, look, &red, depth);
            change(&mut body);
            vec![
                stage.layer(LAYER_EYE_FOV_DEPTH, body),
                panel(&green, look, 2.0),
            ]
        })
    };

    for (name, format, samples) in [
        ("D16", FORMAT_D16_UNORM, 1),
        ("D24S8", FORMAT_D24_UNORM_S8_UINT, 1),
        ("D32", FORMAT_D32_FLOAT, 1),
        ("D32S8", FORMAT_D32_FLOAT_S8X24_UINT, 1),
        ("D32 with 4 samples", FORMAT_D32_FLOAT, 4),
        ("D24S8 with 4 samples", FORMAT_D24_UNORM_S8_UINT, 4),
        ("D32S8 with 4 samples", FORMAT_D32_FLOAT_S8X24_UINT, 4),
    ] {
        if game.refused(r, name, &depth_desc(format, samples)) {
            continue;
        }
        for (metres, color) in [(1.0, RED), (3.0, GREEN)] {
            let depth = depth_chain(game, format, samples, metres, PROJECTION)?;
            let shot = shown_with(&depth, &|_| {})?;
            let name = format!("{name}: scene at {metres} m, panel at 2 m");
            shot.check_centre(r, &name, color);
        }
    }
    let reversed = projection(100.0, 0.1);
    for (metres, color) in [(1.0, RED), (3.0, GREEN)] {
        let depth = depth_chain(game, FORMAT_D32_FLOAT, 1, metres, reversed)?;
        let shot = shown_with(&depth, &|body| body.projection = reversed)?;
        let name = format!("reversed depth: scene at {metres} m, panel at 2 m");
        shot.check_centre(r, &name, color);
    }

    let near = depth_chain(game, FORMAT_D32_FLOAT, 1, 1.0, PROJECTION)?;
    let far = depth_chain(game, FORMAT_D32_FLOAT, 1, 3.0, PROJECTION)?;
    let shot = shown_with(&far, &|body| body.depth[1] = near.handle())?;
    let spots = |shot: &Shot, colors: [Color; 2]| {
        let centre = shot.look.ahead(2.0).position;
        [0, 1].map(|eye| (shot.point(eye, centre), shown(colors[eye])))
    };
    shot.check(r, "a depth texture per eye", &spots(&shot, [GREEN, RED]));
    let shot = shown_with(&near, &|body| body.depth[1] = null_mut())?;
    shot.check(r, "right depth texture NULL", &spots(&shot, [RED; 2]));

    // A colour texture as depth can hold different values. It is twice as large as the colour
    // viewport, so only its upper left quarter counts: near on the left, far on the right.
    let size = Sizei { w: 512, h: 512 };
    let desc = plain(FORMAT_R16G16B16A16_FLOAT, TEXTURE_BIND_RENDER_TARGET, size);
    let value = |metres| [depth_at(PROJECTION, metres), 0.0, 0.0, 1.0];
    let parts = [
        ([0.0, 0.0, 1.0, 1.0], value(1.0)),
        ([0.25, 0.0, 0.5, 0.5], value(3.0)),
    ];
    let halves = painted(game, &desc, &parts)?;
    let shot = stage.show(|look| {
        vec![
            scene(stage, look, &red, &halves),
            stage.quad(&green, look.ahead(2.0), [2.0; 2]),
        ]
    })?;
    let parts = [([0.15, 0.5], RED), ([0.85, 0.5], GREEN)];
    let pose = shot.look.ahead(2.0);
    let name = "red channel of a larger colour texture";
    shot.check_quad(r, name, pose, [2.0; 2], &parts);

    let shot = stage.show(|look| {
        let locked = stage.quad(&green, math::at(0.0, 0.0, -2.0), [1.0; 2]);
        let scene = scene(stage, look, &red, &near);
        vec![scene, locked.with_flags(LAYER_FLAG_HEAD_LOCKED)]
    })?;
    shot.check_centre(r, "head-locked panel behind the scene", GREEN);
    let clear = stage.chain(&[])?;
    let shot =
        stage.show(|look| vec![scene(stage, look, &clear, &near), panel(&green, look, 2.0)])?;
    shot.check_centre(r, "a scene with alpha 0 hides nothing", GREEN);

    let shot = stage.show(|look| {
        vec![
            stage.eyes(look, &red),
            panel(&green, look, 2.0),
            panel(&blue, look, 3.0),
        ]
    })?;
    let name = "eye layer without depth: the last panel wins";
    shot.check_centre(r, name, BLUE);
    let shot = stage.show(|look| vec![panel(&green, look, 2.0), panel(&blue, look, 3.0)])?;
    shot.check_centre(r, "only panels: the nearer one wins", GREEN);

    for (scale, color) in [(1.0, GREEN), (0.5, RED)] {
        let shot = stage.show_slots(Some(&stage.scale(scale)), |look| {
            vec![
                Some(scene(stage, look, &red, &far)),
                Some(panel(&green, look, 2.0)),
            ]
        })?;
        let name = format!("world scale {scale}: scene at 3 m, panel at 2 m");
        shot.check_centre(r, &name, color);
    }

    let zeros = TimewarpProjectionDesc::default();
    let shot = shown_with(&near, &|body| body.projection = zeros)?;
    shot.check_centre(r, "projection of zeros, panel after the scene", GREEN);
    let shot = stage.show(|look| {
        let body = EyeFovDepthBody {
            projection: zeros,
            ..depth_body(stage, look, &red, &near)
        };
        vec![
            panel(&green, look, 2.0),
            stage.layer(LAYER_EYE_FOV_DEPTH, body),
        ]
    })?;
    shot.check_centre(r, "projection of zeros, panel before the scene", GREEN);
    let shot = shown_with(&far, &|body| body.projection.projection23 = 0.0)?;
    let name = "projection with only P23 = 0 hides every panel";
    shot.check_centre(r, name, RED);
    Ok(())
}

/// A compressed block of 4 x 4 texels with one colour.
struct Block {
    name: &'static str,
    format: i32,
    bytes: Vec<u8>,
    /// Red, green and blue in the mirror.
    expected: [u8; 3],
}

fn blocks() -> Vec<Block> {
    // Red 16 of 31, green 32 of 63 and blue 16 of 31, and index 0 for every texel.
    let bc1 = [0x10, 0x84, 0, 0, 0, 0, 0, 0];
    let bc2 = [[0xFF; 8], bc1].concat();
    let bc3 = [[0xFF, 0xFF, 0, 0, 0, 0, 0, 0], bc1].concat();
    // Mode 6: end points of 7 bits, red to alpha in pairs, then low bits and indices of 0. 64
    // with a low bit of 0 is 128.
    let mut bc7 = 1u128 << 6;
    for (i, value) in [64, 64, 64, 64, 64, 64, 127, 127].into_iter().enumerate() {
        bc7 |= value << (7 + 7 * i);
    }
    let bc7 = bc7.to_le_bytes().to_vec();
    // Mode 11: two end points of three 10-bit numbers.
    let bc6 = |value: u128| {
        let points = (0..6).map(|i| value << (5 + 10 * i));
        let block = points.fold(0b00011, |block, point| block | point);
        block.to_le_bytes().to_vec()
    };
    let block = |name, format, bytes: &[u8], expected| Block {
        name,
        format,
        bytes: bytes.to_vec(),
        expected,
    };
    let grey = [132, 130, 132];
    let as_light = |bytes: [u8; 3]| bytes.map(|byte| math::srgb(f32::from(byte) / 255.0));
    vec![
        block("BC1_UNORM", FORMAT_BC1_UNORM, &bc1, as_light(grey)),
        block("BC1_UNORM_SRGB", FORMAT_BC1_UNORM_SRGB, &bc1, grey),
        block("BC2_UNORM", FORMAT_BC2_UNORM, &bc2, as_light(grey)),
        block("BC2_UNORM_SRGB", FORMAT_BC2_UNORM_SRGB, &bc2, grey),
        block("BC3_UNORM", FORMAT_BC3_UNORM, &bc3, as_light(grey)),
        block("BC3_UNORM_SRGB", FORMAT_BC3_UNORM_SRGB, &bc3, grey),
        // The half floats 0.5005 and 0.508.
        block("BC6H_UF16", FORMAT_BC6H_UF16, &bc6(462), shown(GREY)),
        block("BC6H_SF16", FORMAT_BC6H_SF16, &bc6(231), shown(GREY)),
        block("BC7_UNORM", FORMAT_BC7_UNORM, &bc7, as_light([128; 3])),
        block("BC7_UNORM_SRGB", FORMAT_BC7_UNORM_SRGB, &bc7, [128; 3]),
    ]
}

fn textures(stage: &Stage, r: &mut Report) -> Outcome {
    let game = stage.game;
    let base = color(SIZE);
    let parts = in_quarters(FOUR);
    let eyes = |chain: &Chain| stage.show(|look| vec![stage.eyes(look, chain)]);

    for (name, format) in [
        ("R8G8B8A8_UNORM", FORMAT_R8G8B8A8_UNORM),
        ("R8G8B8A8_UNORM_SRGB", FORMAT_R8G8B8A8_UNORM_SRGB),
        ("B8G8R8A8_UNORM", FORMAT_B8G8R8A8_UNORM),
        ("B8G8R8A8_UNORM_SRGB", FORMAT_B8G8R8A8_UNORM_SRGB),
        ("B8G8R8X8_UNORM", FORMAT_B8G8R8X8_UNORM),
        ("B8G8R8X8_UNORM_SRGB", FORMAT_B8G8R8X8_UNORM_SRGB),
        ("R16G16B16A16_FLOAT", FORMAT_R16G16B16A16_FLOAT),
        ("R11G11B10_FLOAT", FORMAT_R11G11B10_FLOAT),
    ] {
        let desc = TextureSwapChainDesc { format, ..base };
        if game.refused(r, name, &desc) {
            continue;
        }
        let chain = painted(game, &desc, &quarters(FOUR))?;
        eyes(&chain)?.check_eyes(r, name, &parts);
    }
    let red = stage.chain(&whole(RED))?;
    let desc = TextureSwapChainDesc {
        format: FORMAT_B8G8R8X8_UNORM_SRGB,
        ..base
    };
    // The loop above has already reported a refused format.
    if game.gpu.refuses(&desc).is_none() {
        let chain = painted(game, &desc, &whole([0.0, 0.0, 1.0, 0.0]))?;
        let shot = stage.show(|look| vec![stage.eyes(look, &red), stage.eyes(look, &chain)])?;
        shot.check_eyes(r, "BGRX has alpha 1", &in_quarters([BLUE; 4]));
    }

    // Without any bind flag, so only an upload can fill them.
    for block in blocks() {
        let desc = plain(block.format, 0, SIZE);
        if game.refused(r, block.name, &desc) {
            continue;
        }
        let (across, down) = (SIZE.w / 4, SIZE.h / 4);
        let bytes = block.bytes.repeat((across * down) as usize);
        let level = (bytes, across * block.bytes.len() as i32);
        let chain = uploaded(game, &desc, &[level])?;
        let shot = eyes(&chain)?;
        let spots = [0, 1].map(|eye| (shot.eye(eye, [0.5; 2]), block.expected));
        shot.check(r, block.name, &spots);
    }

    let level = |size: i32| {
        let texels = [128, 128, 128, 255].repeat((size * size) as usize);
        (texels, size * 4)
    };
    let typeless = TextureSwapChainDesc {
        misc_flags: TEXTURE_MISC_DX_TYPELESS,
        ..base
    };
    for (name, desc, expected) in [
        (
            "128 in UNORM is linear light",
            plain(FORMAT_R8G8B8A8_UNORM, 0, SIZE),
            188,
        ),
        (
            "128 in UNORM_SRGB stays 128",
            plain(FORMAT_R8G8B8A8_UNORM_SRGB, 0, SIZE),
            128,
        ),
        ("128 with DX_Typeless stays 128", typeless, 128),
    ] {
        if game.refused(r, name, &desc) {
            continue;
        }
        let chain = uploaded(game, &desc, &[level(SIZE.w)])?;
        let shot = eyes(&chain)?;
        let spots = [0, 1].map(|eye| (shot.eye(eye, [0.5; 2]), [expected; 3]));
        shot.check(r, name, &spots);
    }

    // On the far panel 512 texels are about 110 pixels, on the near one 64 texels are.
    let size = Sizei { w: 512, h: 512 };
    let desc = TextureSwapChainDesc {
        mips: 0,
        ..color(size)
    };
    let levels: Vec<_> = (0..10)
        .map(|level| texels(512 >> level, [if level == 0 { RED } else { GREEN }; 4]))
        .collect();
    let mips = uploaded(game, &desc, &levels)?;
    let shot = stage.show(|look| {
        let near = quad_body(&mips, look.place(math::at(-0.6, 0.0, -2.0)), [1.0; 2]);
        let near = QuadBody {
            viewport: rect(0, 0, 64, 64),
            ..near
        };
        let far = look.place(math::at(0.6, 0.0, -2.0));
        vec![
            stage.layer(LAYER_QUAD, near),
            stage.quad(&mips, far, [1.0; 2]),
        ]
    })?;
    let pose = shot.look.ahead(2.0);
    let parts_of_two = [([0.2, 0.5], RED), ([0.8, 0.5], GREEN)];
    shot.check_quad(r, "mip levels", pose, [2.0; 2], &parts_of_two);
    let desc = TextureSwapChainDesc {
        misc_flags: TEXTURE_MISC_AUTO_GENERATE_MIPS,
        ..desc
    };
    let auto = painted(game, &desc, &whole(GREEN))?;
    let shot = stage.show(|look| vec![stage.quad(&auto, look.ahead(2.0), [1.0; 2])])?;
    shot.check_centre(r, "AutoGenerateMips fills the smaller levels", GREEN);

    let desc = TextureSwapChainDesc { samples: 4, ..base };
    let samples = painted(game, &desc, &quarters(FOUR))?;
    eyes(&samples)?.check_eyes(r, "eye layer with 4 samples", &parts);
    let shot = stage.show(|look| vec![stage.quad(&samples, look.ahead(2.0), [1.0; 2])])?;
    let pose = shot.look.ahead(2.0);
    shot.check_quad(r, "quad with 4 samples", pose, [1.0; 2], &parts);

    let desc = TextureSwapChainDesc {
        array_size: 2,
        ..base
    };
    let slices = [texels(SIZE.w, FOUR), texels(SIZE.w, [WHITE; 4])];
    let array = uploaded(game, &desc, &slices)?;
    eyes(&array)?.check_eyes(r, "array shows slice 0 to both eyes", &parts);

    let desc = TextureSwapChainDesc {
        static_image: 1,
        ..base
    };
    let image = painted(game, &desc, &quarters(FOUR))?;
    eyes(&image)?.check_eyes(r, "static image", &parts);

    let twice = painted(game, &base, &whole(RED))?;
    paint(game, &twice, &quarters(FOUR))?;
    eyes(&twice)?.check_eyes(r, "the second of two commits", &parts);
    Ok(())
}

/// The number of references to an object.
pub fn references(object: &IUnknown) -> u32 {
    let table = object.vtable();
    unsafe {
        (table.AddRef)(object.as_raw());
        (table.Release)(object.as_raw())
    }
}

/// Only for Direct3D 11, where the library draws on the context of the game.
fn state(stage: &Stage, r: &mut Report) -> Outcome {
    let game = stage.game;
    let Some(gpu) = own::<d3d11::Gpu>(game.gpu.as_ref()) else {
        return Ok(());
    };
    let (device, context) = (&gpu.device, &gpu.context);
    let constants = D3D11_BUFFER_DESC {
        ByteWidth: 64,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        ..Default::default()
    };
    let raster = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        CullMode: D3D11_CULL_FRONT,
        ..Default::default()
    };
    let (mut buffer, mut rasterizer, mut shader_view) = (None, None, None);
    // Any texture that no layer shows.
    let other = stage.chain(&whole(WHITE))?.texture(0)?;
    let other = d3d11::texture(&other)?;
    unsafe {
        device
            .CreateBuffer(&constants, None, Some(&mut buffer))
            .map_err(at("CreateBuffer"))?;
        device
            .CreateRasterizerState(&raster, Some(&mut rasterizer))
            .map_err(at("CreateRasterizerState"))?;
        device
            .CreateShaderResourceView(other, None, Some(&mut shader_view))
            .map_err(at("CreateShaderResourceView"))?;
    }
    let rasterizer = rasterizer.ok_or("CreateRasterizerState gave no state")?;
    let shader_view = shader_view.ok_or("CreateShaderResourceView gave no view")?;

    // Like many games, this one leaves the textures bound that it has just committed.
    let color_chain = game.chain(&color(SIZE))?;
    let current = color_chain.texture(color_chain.current_index()?)?;
    let target = gpu.target_view(d3d11::texture(&current)?)?;
    paint(game, &color_chain, &quarters(FOUR))?;
    let depth_desc = plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, SIZE);
    let depth_chain = game.chain(&depth_desc)?;
    let texture = depth_chain.texture(-1)?;
    let depth = gpu.depth_view(d3d11::texture(&texture)?, &depth_desc)?;
    gpu.fill_depth(&texture, &depth_desc, depth_at(PROJECTION, 3.0))?;
    game.api
        .ok("ovr_CommitTextureSwapChain", depth_chain.commit())?;
    let green = stage.chain(&whole(GREEN))?;

    let viewport = D3D11_VIEWPORT {
        TopLeftX: 3.0,
        TopLeftY: 5.0,
        Width: 77.0,
        Height: 99.0,
        MinDepth: 0.25,
        MaxDepth: 0.75,
    };
    let factor = [0.1, 0.2, 0.3, 0.4];
    unsafe {
        context.OMSetRenderTargets(Some(&[Some(target.clone())]), &depth);
        context.RSSetViewports(Some(&[viewport]));
        context.RSSetState(&rasterizer);
        context.OMSetBlendState(None, Some(&factor), 0x1234);
        context.PSSetShaderResources(0, Some(&[Some(shader_view.clone())]));
        context.VSSetConstantBuffers(0, Some(&[buffer.clone()]));
        context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_LINESTRIP);
    }

    let counts = || {
        [
            references((&rasterizer).into()),
            references((&shader_view).into()),
            references(other.into()),
        ]
    };
    let slots = |look: &Look| {
        vec![
            Some(scene(stage, look, &color_chain, &depth_chain)),
            Some(stage.quad(&green, look.ahead(2.0), [0.3; 2])),
        ]
    };
    let scale = stage.scale(1.0);
    stage.frame(Some(&scale), &slots)?;
    let before = counts();
    for _ in 0..5 {
        stage.frame(Some(&scale), &slots)?;
    }
    r.equal(
        "references to a rasterizer state, a shader view and its texture after 5 frames",
        before,
        counts(),
    );
    let shot = stage.show_slots(Some(&scale), slots)?;
    let name = "picture from textures that are still bound";
    shot.check_eyes(r, name, &in_quarters(FOUR));
    // Depth that cannot be read would hide the panel.
    let name = "panel before a depth texture that is still bound";
    shot.check_centre(r, name, GREEN);

    let (mut targets, mut depth_after) = ([None], None);
    let (mut count, mut viewport_after) = (1, D3D11_VIEWPORT::default());
    let (mut blend, mut factor_after, mut mask) = (None, [0.0; 4], 0);
    let mut views = [None];
    let mut buffers: [Option<ID3D11Buffer>; 1] = [None];
    let (rasterizer_after, topology) = unsafe {
        context.OMGetRenderTargets(Some(&mut targets), Some(&mut depth_after));
        context.RSGetViewports(&mut count, Some(&mut viewport_after));
        context.OMGetBlendState(Some(&mut blend), Some(&mut factor_after), Some(&mut mask));
        context.PSGetShaderResources(0, Some(&mut views));
        context.VSGetConstantBuffers(0, Some(&mut buffers));
        (context.RSGetState(), context.IAGetPrimitiveTopology())
    };
    // The objects compare by their pointers.
    r.equal("render target", [Some(target)], targets);
    r.equal("depth target", Some(depth), depth_after);
    r.equal("viewport", (1, viewport), (count, viewport_after));
    let expected = (None, factor, 0x1234);
    r.equal("blend state", expected, (blend, factor_after, mask));
    r.equal("shader resource", [Some(shader_view)], views);
    r.equal("constant buffer", [buffer], buffers);
    r.equal("rasterizer state", Some(rasterizer), rasterizer_after.ok());
    r.equal("topology", D3D_PRIMITIVE_TOPOLOGY_LINESTRIP, topology);
    Ok(())
}

/// Four small squares on white. A stretched or shifted picture moves them, and a bar is black.
fn marks(colors: [Color; 4]) -> [Part; 5] {
    let mut parts = [([0.0, 0.0, 1.0, 1.0], WHITE); 5];
    for (i, [u, v]) in MARKS.into_iter().enumerate() {
        parts[i + 1] = ([u - 0.04, v - 0.04, u + 0.04, v + 0.04], colors[i]);
    }
    parts
}

const MARKS: [[f32; 2]; 4] = [[0.4, 0.4], [0.6, 0.4], [0.4, 0.6], [0.6, 0.6]];

fn mirror(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let flat = flat_mirror(&game);
    Stage::new(&game, true, &flat)?.start()?;
    let left = painted(&game, &color(SIZE), &marks(FOUR))?;
    let right = painted(&game, &color(SIZE), &marks(OTHER_FOUR))?;
    let layers = |stage: &Stage, look: &Look| {
        let body = stage.eye_body(look, [&left, &right]);
        vec![stage.layer(LAYER_EYE_FOV, body)]
    };
    // The marks of the eyes in the mirror and its corners.
    let spots = |shot: &Shot, eyes: &[usize]| -> Vec<Spot> {
        let colors = [FOUR, OTHER_FOUR];
        let mut spots = Vec::new();
        for &eye in eyes {
            for (uv, color) in MARKS.into_iter().zip(colors[eye]) {
                spots.push((shot.eye(eye, uv), shown(color)));
            }
            let Recti { pos, size } = shot.stage.parts[eye];
            for [x, y] in [[1, 1], [31, 1], [1, 31], [31, 31]] {
                let at = [pos.x + size.w * x / 32, pos.y + size.h * y / 32];
                spots.push((at, shown(WHITE)));
            }
        }
        spots
    };

    const BOTH: &[usize] = &[0, 1];
    let one_eye = MIRROR_LEFT_EYE_ONLY | MIRROR_RIGHT_EYE_ONLY;
    let symmetric = MIRROR_FORCE_SYMMETRIC_FOV;
    let (wide, tall) = ((1024, 256), (384, 512));
    let usual = (flat.width, flat.height);
    for (name, options, (width, height), eyes) in [
        ("both eyes", 0, usual, BOTH),
        ("left eye", MIRROR_LEFT_EYE_ONLY, (512, 512), &[0]),
        ("right eye", MIRROR_RIGHT_EYE_ONLY, (512, 512), &[1]),
        ("symmetric view", symmetric, usual, BOTH),
        ("lens picture", MIRROR_POST_DISTORTION, usual, BOTH),
        (
            "lens picture and symmetric view",
            MIRROR_POST_DISTORTION | symmetric,
            usual,
            BOTH,
        ),
        ("system layers", 0x08 | 0x10 | 0x20, usual, BOTH),
        ("unknown options", 0x100, usual, BOTH),
        ("wide, both eyes", 0, wide, BOTH),
        ("tall, both eyes", 0, tall, BOTH),
        ("wide, left eye", MIRROR_LEFT_EYE_ONLY, wide, &[0]),
        ("tall, right eye", MIRROR_RIGHT_EYE_ONLY, (300, 512), &[1]),
        ("wide, symmetric view", symmetric, wide, BOTH),
    ] {
        let desc = MirrorTextureDesc {
            width,
            height,
            options,
            ..flat
        };
        let stage = Stage::new(&game, true, &desc)?;
        let shot = stage.show(|look| layers(&stage, look))?;
        shot.check(r, name, &spots(&shot, eyes));
    }
    let desc = MirrorTextureDesc {
        options: one_eye,
        ..flat
    };
    let stage = Stage::new(&game, true, &desc)?;
    let shot = stage.show(|look| layers(&stage, look))?;
    let lit = shot.picture.bytes.as_chunks::<4>().0.iter();
    let lit = lit.filter(|[r, g, b, _]| (*r, *g, *b) != (0, 0, 0)).count();
    r.equal("left and right eye only: pixels that are not black", 0, lit);
    drop(shot);
    drop(stage);

    // Vulkan has no older call.
    let suffix = api.graphics.suffix();
    if suffix != "Vk" {
        // The older call reads no options, so this one must not count.
        let desc = MirrorTextureDesc {
            options: MIRROR_LEFT_EYE_ONLY,
            ..flat
        };
        let mut stage = Stage::new(&game, false, &desc)?;
        let half = flat.width / 2;
        stage.parts = [0, 1].map(|eye| rect(eye * half, 0, half, flat.height));
        let sizes = stage.parts.map(|part| part.size);
        stage.fov = [0, 1].map(|eye| math::crop(game.hmd.default_eye_fov[eye], sizes[eye]));
        let shot = stage.show(|look| layers(&stage, look))?;
        let name = format!("ovr_CreateMirrorTexture{suffix} shows both eyes");
        shot.check(r, &name, &spots(&shot, BOTH));
        drop(shot);
        drop(stage);
    }

    let desc = MirrorTextureDesc {
        misc_flags: TEXTURE_MISC_DX_TYPELESS,
        ..flat
    };
    let stage = Stage::new(&game, true, &desc)?;
    let shot = stage.show(|look| layers(&stage, look))?;
    shot.check(r, "DX_Typeless", &spots(&shot, BOTH));
    if let Texture::D3D11(texture) = stage.mirror.texture()? {
        let format = texture_desc(&texture).Format;
        r.equal("its format", DXGI_FORMAT_R8G8B8A8_TYPELESS, format);
    }
    // The mirror changes only at the end of a frame.
    sleep_ms(100);
    check_spots(
        r,
        "the picture stays without a frame",
        &stage.picture()?,
        &spots(&shot, BOTH),
    );
    drop(shot);
    drop(stage);

    let grey = painted(&game, &color(SIZE), &whole(GREY))?;
    for (name, format, expected) in [
        ("half the light in UNORM_SRGB", flat.format, 188),
        ("half the light in UNORM", FORMAT_R8G8B8A8_UNORM, 128),
    ] {
        let desc = MirrorTextureDesc { format, ..flat };
        let stage = Stage::new(&game, true, &desc)?;
        let shot = stage.show(|look| vec![stage.eyes(look, &grey)])?;
        let spots = [0, 1].map(|eye| (shot.eye(eye, [0.5; 2]), [expected; 3]));
        shot.check(r, name, &spots);
    }
    Ok(())
}

fn mirror_errors(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let (session, nobody) = (game.session(), null_mut());
    let flat = flat_mirror(&game);
    let unknown: Mirror = without_provenance_mut(usize::MAX);
    let buffer = |session, mirror| game.gpu.mirror_buffer(api, session, mirror).0;
    r.equal(
        "buffer before the first texture",
        ERROR_NOT_INITIALIZED,
        buffer(session, unknown),
    );

    let suffix = api.graphics.suffix();
    let calls = [
        (format!("ovr_CreateMirrorTextureWithOptions{suffix}"), true),
        (format!("ovr_CreateMirrorTexture{suffix}"), false),
    ];
    // A handle that a call returns by mistake ends with the session.
    let create = |gpu: &dyn Gpu, session, desc: *const _, with_options| {
        gpu.create_mirror(api, session, desc, &mut null_mut(), with_options)
    };
    let refused = |r: &mut Report, name: &str, expected, desc: MirrorTextureDesc| {
        for (function, with_options) in &calls {
            if let Some(result) = create(game.gpu.as_ref(), session, &desc, *with_options) {
                r.equal(&format!("{function}: {name}"), expected, result);
            }
        }
    };
    for (function, with_options) in &calls {
        let with_options = *with_options;
        let gpu = game.gpu.as_ref();
        let Some(no_output) = gpu.create_mirror(api, nobody, &flat, null_mut(), with_options)
        else {
            continue;
        };
        let mut mirror = null_mut();
        let no_device = unsafe {
            match (suffix, with_options) {
                ("DX", true) => Some((api.create_mirror)(nobody, null_mut(), &flat, &mut mirror)),
                ("DX", false) => Some((api.create_mirror_dx)(
                    nobody,
                    null_mut(),
                    &flat,
                    &mut mirror,
                )),
                ("Vk", _) => Some((api.create_mirror_vk)(
                    nobody,
                    null_mut(),
                    &flat,
                    &mut mirror,
                )),
                // OpenGL has no such argument.
                _ => None,
            }
        };
        if let Some(no_device) = no_device {
            let name = format!("{function}: NULL device");
            r.equal(&name, ERROR_INVALID_PARAMETER, no_device);
        }
        let results = [
            Some(no_output),
            create(gpu, nobody, null(), with_options),
            create(gpu, nobody, &flat, with_options),
        ];
        r.equal(
            &format!("{function}: NULL output, description, session"),
            [
                ERROR_INVALID_PARAMETER,
                ERROR_INVALID_PARAMETER,
                ERROR_INVALID_SESSION,
            ]
            .map(Some),
            results,
        );
    }
    for (name, expected, desc) in [
        (
            "typeless R11G11B10",
            ERROR_INVALID_PARAMETER,
            MirrorTextureDesc {
                format: FORMAT_R11G11B10_FLOAT,
                misc_flags: TEXTURE_MISC_DX_TYPELESS,
                ..flat
            },
        ),
        (
            "AllowGenerateMips",
            ERROR_INVALID_PARAMETER,
            MirrorTextureDesc {
                misc_flags: TEXTURE_MISC_ALLOW_GENERATE_MIPS,
                ..flat
            },
        ),
        (
            "width 0",
            ERROR_INITIALIZE,
            MirrorTextureDesc { width: 0, ..flat },
        ),
        (
            "BC1",
            ERROR_INITIALIZE,
            MirrorTextureDesc {
                format: FORMAT_BC1_UNORM,
                ..flat
            },
        ),
        (
            "D32",
            ERROR_INITIALIZE,
            MirrorTextureDesc {
                format: FORMAT_D32_FLOAT,
                ..flat
            },
        ),
    ] {
        refused(r, name, expected, desc);
    }

    let stage = Stage::new(&game, true, &flat)?;
    refused(r, "a second mirror", ERROR_REINITIALIZATION, flat);
    if let Some(second) = game.gpu.second()? {
        r.equal(
            "a second mirror on another device",
            Some(ERROR_INVALID_PARAMETER),
            create(second.as_ref(), session, &flat, true),
        );
        r.equal(
            "a texture on another device beside the mirror",
            Some(ERROR_INVALID_PARAMETER),
            game.try_chain(second.as_ref(), &color(SIZE)).err(),
        );
    }

    let good = stage.mirror.handle();
    let iid = guid(&ID3D11Texture2D::IID);
    let no_output = unsafe {
        match suffix {
            "DX" => (api.get_mirror_buffer)(nobody, null_mut(), iid, null_mut()),
            "GL" => (api.get_mirror_buffer_gl)(nobody, null_mut(), null_mut()),
            _ => (api.get_mirror_buffer_vk)(nobody, null_mut(), null_mut()),
        }
    };
    r.equal(
        "buffer: NULL output, NULL mirror, NULL session, another handle",
        [
            ERROR_INVALID_PARAMETER,
            ERROR_INVALID_PARAMETER,
            ERROR_INVALID_SESSION,
            ERROR_INVALID_PARAMETER,
        ],
        [
            no_output,
            buffer(nobody, null_mut()),
            buffer(nobody, good),
            buffer(session, unknown),
        ],
    );
    if suffix == "DX" {
        let (other, mut output) = (guid(&ID3D11Buffer::IID), null_mut());
        let result = unsafe { (api.get_mirror_buffer)(session, good, other, &mut output) };
        r.equal("buffer: another interface", ERROR_INITIALIZE, result);
    }
    unsafe {
        (api.destroy_mirror)(session, null_mut());
        (api.destroy_mirror)(nobody, good);
        (api.destroy_mirror)(session, unknown);
    }
    let result = buffer(session, good);
    r.equal("still there after three wrong destroys", SUCCESS, result);
    drop(stage);
    let _chain = game.chain(&color(SIZE))?;
    r.equal(
        "buffer of a destroyed mirror",
        ERROR_INVALID_PARAMETER,
        buffer(session, good),
    );

    let stage = Stage::new(&game, true, &flat)?;
    stage.start()?;
    let green = stage.chain(&whole(GREEN))?;
    let shot = stage.show(|look| vec![stage.eyes(look, &green)])?;
    shot.check_centre(r, "a new mirror after the old one", GREEN);
    Ok(())
}
