//! `--room` for a person and suite `room` for a driver outside the process: one fixed set of
//! layers around a place to stand, all of them in one frame.

use std::path::Path;
use std::time::{Duration, Instant};

use oxivr_core::abi::*;
use serde_json::{Value, json};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_D32_FLOAT;

use crate::checks::{Outcome, refresh_period_ms, sleep_ms};
use crate::d3d11::WHITE;
use crate::libovr::{Api, Chain, Eyes, Game, Layer, MirrorTexture, color, plain};
use crate::math;
use crate::report::{self, Report};
use crate::scene::{FLOOR, Object, Painter};

/// Linear red, green, blue and alpha.
type Color = [f32; 4];
/// A rectangle as parts of a picture (left, top, right, bottom) and its colour.
type Part = ([f32; 4], Color);

const BLACK: Color = [0.0, 0.0, 0.0, 1.0];
/// The world around the room, in the order of the cube faces: +X, -X, +Y, -Y, +Z, -Z.
const WORLD: [Color; 6] = [
    [0.3, 0.02, 0.02, 1.0],
    [0.02, 0.2, 0.02, 1.0],
    [0.3, 0.3, 0.3, 1.0],
    [0.2, 0.02, 0.2, 1.0],
    [0.3, 0.25, 0.02, 1.0],
    [0.02, 0.05, 0.3, 1.0],
];
const PILLAR: Object = Object {
    place: math::at(-0.18, 1.1, -1.5),
    half_size: [0.18, 1.1, 0.15],
    color: [0.8, 0.3, 0.05],
    grid: 0.0,
};
/// The pillar covers the left half of the chart for a player at the origin.
const CHART: Posef = math::at(0.0, 1.5, -2.0);
const CHART_SIZE: [f32; 2] = [1.0; 2];
/// White with alpha 0.5; a layer multiplies its colours by alpha beforehand.
const BORDER: Color = [0.5; 4];
const STRIPES: [Color; 4] = [
    [0.8, 0.8, 0.0, 1.0],
    [0.0, 0.6, 0.6, 1.0],
    [0.7, 0.0, 0.5, 1.0],
    [0.9, 0.9, 0.9, 1.0],
];
const RADIUS: f32 = 2.0;
const ANGLE: f32 = 0.8;
const ASPECT: f32 = 2.0;
const ARROW: Color = [1.0, 0.8, 0.0, 1.0];
const ARROW_GROUND: Color = [0.02, 0.1, 0.1, 1.0];
const ARROW_SIZE: [f32; 2] = [0.6; 2];
const LOCKED: Color = [0.0, 0.8, 0.2, 1.0];
/// Relative to the head.
const LOCKED_PLACE: Posef = math::at(0.45, -0.45, -1.0);
const LOCKED_SIZE: [f32; 2] = [0.15; 2];

/// To the right of the player, at the height of the eyes.
fn cylinder_place() -> Posef {
    math::compose(math::at(0.0, 1.5, 0.0), math::yaw(-45.0))
}

/// To the left of the player and turned to him.
fn arrow_place() -> Posef {
    let turned = math::compose(math::at(0.0, 1.5, 0.0), math::yaw(35.0));
    math::compose(turned, math::at(0.0, 0.0, -1.8))
}

/// White with line pairs of 1, 2 and 4 pixels on the right half and a half-transparent border.
fn chart_parts(size: f32) -> Vec<Part> {
    let mut parts = vec![
        ([0.0, 0.0, 1.0, 1.0], BORDER),
        ([0.1, 0.1, 0.9, 0.9], WHITE),
    ];
    for (width, top) in [(1.0, 0.16), (2.0, 0.38), (4.0, 0.6)] {
        // In whole pixels, so that every line has its exact width.
        let [upright, flat, top] = [0.52, 0.72, top].map(|part: f32| (part * size).round());
        let length = (0.16 * size).round();
        for line in 0..(length / (2.0 * width)) as i32 {
            let start = 2.0 * width * line as f32;
            for part in [
                [upright + start, top, upright + start + width, top + length],
                [flat, top + start, flat + length, top + start + width],
            ] {
                parts.push((part.map(|pixel| pixel / size), BLACK));
            }
        }
    }
    parts
}

/// An arrow that points up when the first row of the texture is the bottom of the picture.
fn arrow_parts() -> Vec<Part> {
    let mut parts = vec![
        ([0.0, 0.0, 1.0, 1.0], ARROW_GROUND),
        ([0.42, 0.5, 0.58, 0.9], ARROW),
    ];
    parts.extend((0..8).map(|step| {
        let (half, top) = (0.04 * (step + 1) as f32, 0.1 + 0.05 * step as f32);
        ([0.5 - half, top, 0.5 + half, top + 0.05], ARROW)
    }));
    for ([_, top, _, bottom], _) in &mut parts {
        (*top, *bottom) = (1.0 - *bottom, 1.0 - *top);
    }
    parts
}

fn painted<'a>(game: &'a Game, size: Sizei, parts: &[Part]) -> Result<Chain<'a>, String> {
    let chain = game.chain(&color(size))?;
    let view = game.gpu.target_view(&chain.texture(-1)?)?;
    for &([left, top, right, bottom], color) in parts {
        let pixel = |part: f32, size: i32| (part * size as f32).round() as i32;
        let part = [
            pixel(left, size.w),
            pixel(top, size.h),
            pixel(right, size.w),
            pixel(bottom, size.h),
        ];
        game.gpu.fill(&view, color, Some(part));
    }
    game.api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
    Ok(chain)
}

fn world(game: &Game) -> Result<Chain<'_>, String> {
    const SIZE: i32 = 16;
    let chain = game.chain(&TextureSwapChainDesc {
        texture_type: TEXTURE_CUBE,
        array_size: 6,
        ..color(Sizei { w: SIZE, h: SIZE })
    })?;
    let texture = chain.texture(-1)?;
    for (face, color) in WORLD.into_iter().enumerate() {
        let texels = color.map(math::srgb).repeat((SIZE * SIZE) as usize);
        game.gpu
            .upload(&texture, face as u32, &texels, 4 * SIZE as u32);
    }
    game.api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
    Ok(chain)
}

struct Room<'a> {
    game: &'a Game,
    painter: Painter,
    eyes: Eyes<'a>,
    depth: [Chain<'a>; 2],
    world: Chain<'a>,
    chart: Chain<'a>,
    stripes: Chain<'a>,
    arrow: Chain<'a>,
    locked: Chain<'a>,
}

impl<'a> Room<'a> {
    fn new(game: &'a Game) -> Result<Self, String> {
        let eyes = Eyes::new(game)?;
        let depth = |eye: usize| {
            let size = eyes.chains[eye].size;
            game.chain(&plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, size))
        };
        let square = |side| Sizei { w: side, h: side };
        let stripes: Vec<Part> = (0..4)
            .map(|i| {
                let left = i as f32 / 4.0;
                ([left, 0.0, left + 0.25, 1.0], STRIPES[i])
            })
            .collect();
        Ok(Self {
            game,
            painter: Painter::new(&game.gpu)?,
            depth: [depth(0)?, depth(1)?],
            eyes,
            world: world(game)?,
            chart: painted(game, square(512), &chart_parts(512.0))?,
            stripes: painted(game, Sizei { w: 512, h: 256 }, &stripes)?,
            arrow: painted(game, square(256), &arrow_parts())?,
            locked: painted(game, square(64), &[([0.0, 0.0, 1.0, 1.0], LOCKED)])?,
        })
    }

    /// Draws the floor and the pillar for both eyes and gives them as a layer. The rest of its
    /// picture is transparent, so the world shows behind them.
    fn scene(&self, poses: [Posef; 2]) -> Result<Layer, String> {
        let game = self.game;
        let mut projection = TimewarpProjectionDesc::default();
        for (eye, pose) in poses.into_iter().enumerate() {
            let (chain, depth) = (&self.eyes.chains[eye], &self.depth[eye]);
            let view = game.gpu.target_view(&chain.texture(-1)?)?;
            game.gpu.fill(&view, [0.0; 4], None);
            let texture = depth.texture(-1)?;
            let depth_view = game.gpu.fill_depth(&texture, DXGI_FORMAT_D32_FLOAT, 1.0)?;
            let matrix = math::projection(game.hmd.default_eye_fov[eye], 0.05, 100.0);
            // The third and fourth row do not depend on the eye.
            projection = TimewarpProjectionDesc {
                projection22: matrix[2][2],
                projection23: matrix[2][3],
                projection32: matrix[3][2],
            };
            self.painter.draw(
                &view,
                Some(&depth_view),
                chain.size,
                matrix,
                pose,
                &[FLOOR, PILLAR],
            );
            for chain in [chain, depth] {
                game.api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
            }
        }
        let [left, right] = &self.eyes.chains;
        let body = EyeFovDepthBody {
            eye_fov: EyeFovBody {
                color: [left.handle(), right.handle()],
                viewport: [full(left), full(right)],
                render_pose: poses,
                ..left.body()
            },
            depth: self.depth.each_ref().map(Chain::handle),
            projection,
        };
        Ok(Layer::new(game.minor, LAYER_EYE_FOV_DEPTH, body))
    }

    fn quad(&self, chain: &Chain, pose: Posef, [x, y]: [f32; 2]) -> Layer {
        let body = QuadBody {
            color: chain.handle(),
            viewport: full(chain),
            pose,
            size: Vector2f { x, y },
        };
        Layer::new(self.game.minor, LAYER_QUAD, body)
    }

    /// The slots of a frame that is drawn from these eyes.
    fn layers(&self, eyes: [Posef; 2]) -> Result<Vec<Layer>, String> {
        let minor = self.game.minor;
        let world = CubeBody {
            orientation: Posef::IDENTITY.orientation,
            color: self.world.handle(),
        };
        let stripes = CylinderBody {
            color: self.stripes.handle(),
            viewport: full(&self.stripes),
            pose: cylinder_place(),
            radius: RADIUS,
            angle: ANGLE,
            aspect: ASPECT,
        };
        // LibOVR refuses a cylinder of an SDK before 1.25.
        let cylinder = if minor < 25 {
            LAYER_DISABLED
        } else {
            LAYER_CYLINDER
        };
        Ok(vec![
            Layer::new(minor, LAYER_CUBE, world),
            self.scene(eyes)?,
            self.quad(&self.chart, CHART, CHART_SIZE),
            Layer::new(minor, cylinder, stripes),
            self.quad(&self.arrow, arrow_place(), ARROW_SIZE)
                .with_flags(LAYER_FLAG_BOTTOM_LEFT),
            self.quad(&self.locked, LOCKED_PLACE, LOCKED_SIZE)
                .with_flags(LAYER_FLAG_HEAD_LOCKED),
        ])
    }

    /// The colours that a player with this head sees; the sample `room` of the report.
    fn sample(&self, head: Posef) -> Value {
        let chart = |u, v| math::quad_point(CHART, CHART_SIZE, [u, v]);
        let arrow = |u, v| math::quad_point(arrow_place(), ARROW_SIZE, [u, v]);
        let stripe = |i: usize| {
            let place = [(i as f32 + 0.5) / 4.0, 0.5];
            math::cylinder_point(cylinder_place(), RADIUS, ANGLE, ASPECT, place)
        };
        let ahead = WORLD[5];
        let [r, g, b] = PILLAR.color;
        let floor = FLOOR.color.map(|c| c * 0.1);
        let mut spots = vec![
            // Above the chart
            ("world ahead", math::at(0.6, 3.0, -4.0).position, ahead),
            (
                "floor between the lines",
                math::at(0.5, 0.0, -2.5).position,
                [floor[0], floor[1], floor[2], 1.0],
            ),
            ("pillar before the chart", chart(0.25, 0.7), [r, g, b, 1.0]),
            ("chart", chart(0.7, 0.85), WHITE),
            (
                "border of the chart",
                chart(0.7, 0.05),
                std::array::from_fn(|i| BORDER[i] + 0.5 * ahead[i]),
            ),
            ("head of the arrow", arrow(0.36, 0.425), ARROW),
            ("beside the arrow", arrow(0.36, 0.6), ARROW_GROUND),
            (
                "head-locked panel",
                math::compose(head, LOCKED_PLACE).position,
                LOCKED,
            ),
        ];
        if self.game.minor >= 25 {
            spots.push(("stripe 1", stripe(0), STRIPES[0]));
            spots.push(("stripe 2", stripe(1), STRIPES[1]));
        }
        let mut sample = Vec::new();
        for (eye, view) in self.game.eye_poses(head).into_iter().enumerate() {
            let fov = self.game.hmd.default_eye_fov[eye];
            for &(name, point, [r, g, b, _]) in &spots {
                let rgb = [r, g, b].map(math::srgb);
                let [right, up] = math::tangent(view, point);
                sample.push(json!({
                    "eye": eye,
                    "name": name,
                    "x": (fov.left + right) / (fov.left + fov.right),
                    "y": (fov.up - up) / (fov.up + fov.down),
                    "rgb": rgb,
                }));
            }
        }
        json!(sample)
    }
}

fn full(chain: &Chain) -> Recti {
    Recti {
        size: chain.size,
        ..Default::default()
    }
}

/// Both eyes side by side, each in the shape of its view.
fn mirror(game: &Game) -> Result<MirrorTexture<'_>, String> {
    const HEIGHT: i32 = 1024;
    let fov = game.hmd.default_eye_fov[0];
    let width = HEIGHT as f32 * (fov.left + fov.right) / (fov.up + fov.down);
    let desc = MirrorTextureDesc {
        format: FORMAT_R8G8B8A8_UNORM_SRGB,
        width: 2 * width.round() as i32,
        height: HEIGHT,
        ..Default::default()
    };
    game.mirror(game.api.create_mirror, &desc)
}

/// Suite `room`
pub fn check(api: &'static Api, minor: u32, limit: Duration, r: &mut Report) -> Outcome {
    play(api, minor, Some(limit), None, r)
}

/// `--room`: until Ctrl+C or `ShouldQuit`. After 300 frames the mirror goes to the file `picture`.
pub fn run(api: &'static Api, minor: u32, picture: &Path, report: &mut Report) {
    report.group = "room";
    // Shown before the room starts, because Ctrl+C ends the program without a report.
    for (name, expected) in [
        (
            "floor and pillar",
            "they stand still when you move your head and are as sharp as in --scene",
        ),
        (
            "world",
            "far away: blue ahead, red on the right, green on the left, yellow behind you, grey \
             above; the floor hides the purple below",
        ),
        ("chart", "2 m ahead; the orange pillar hides its left half"),
        (
            "lines of the chart",
            "the lines of 2 pixels, in the middle row, can be told apart",
        ),
        (
            "border of the chart",
            "half-transparent and white, without a dark fringe",
        ),
        (
            "cylinder",
            "on the right, curved around you; stripes from the left: yellow, turquoise, purple, \
             white",
        ),
        ("arrow", "on the left, points up"),
        (
            "head-locked panel",
            "a small green panel stays at the lower right when you move your head",
        ),
        (
            "mirror.bmp",
            "a file with both eyes side by side, upright, without bars",
        ),
    ] {
        report.needs_human(name, expected, "look at it");
    }
    if let Err(text) = play(api, minor, None, Some(picture), report) {
        report.check("runs to its end", false, "no error", text);
    }
}

/// Returns when the game should quit or the time is over. Sends frames only while `IsVisible` is 1.
fn play(
    api: &'static Api,
    minor: u32,
    limit: Option<Duration>,
    picture: Option<&Path>,
    r: &mut Report,
) -> Outcome {
    let game = Game::start(api, minor)?;
    let origin = game.set_origin(TRACKING_ORIGIN_FLOOR_LEVEL);
    api.ok("ovr_SetTrackingOriginType", origin)?;
    let room = Room::new(&game)?;
    let mut mirror = picture.map(|_| mirror(&game)).transpose()?;
    let begin = Instant::now();
    let (mut frames, mut last_head) = (0, Posef::IDENTITY);
    let ended_by = loop {
        let (result, status) = game.status();
        api.ok("ovr_GetSessionStatus", result)?;
        if status.should_quit != 0 {
            break "should_quit";
        }
        if status.display_lost != 0 {
            return Err("the display is lost".into());
        }
        if limit.is_some_and(|limit| begin.elapsed() >= limit) {
            break "time_limit";
        }
        if status.visible == 0 {
            sleep_ms(refresh_period_ms(&game));
            continue;
        }
        let index = game.begin_next()?;
        let head = game.tracking(game.predicted(index)).head.pose;
        let layers = room.layers(game.eye_poses(head))?;
        let result = game.end(index, &layers.iter().collect::<Vec<_>>());
        api.ok("ovr_EndFrame", result)?;
        (frames, last_head) = (frames + 1, head);
        if frames == 300
            && let (Some(path), Some(mirror)) = (picture, mirror.take())
        {
            let picture = game.gpu.read_back(&mirror.texture()?)?;
            let written = std::fs::write(path, report::bmp(picture.size, &picture.bytes));
            r.check("mirror.bmp is written", written.is_ok(), "Ok(())", &written);
        }
    };
    r.set("ended_by", json!(ended_by));
    r.sample("room", room.sample(last_head));
    r.check("sent frames", frames > 0, "at least 1", frames);
    Ok(())
}
