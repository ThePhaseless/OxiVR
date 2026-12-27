//! `--scene`: a room for a person with a headset. A floor grid, a cube on each hand and a
//! different corner mark for each eye, until Ctrl+C or `ShouldQuit`.

use std::ffi::c_void;

use oxivr_core::abi::*;
use serde_json::json;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_CULL_BACK, D3D11_FILL_SOLID,
    D3D11_RASTERIZER_DESC, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT, ID3D11Buffer,
    ID3D11DepthStencilView, ID3D11DeviceContext1, ID3D11PixelShader, ID3D11RasterizerState,
    ID3D11RenderTargetView, ID3D11VertexShader,
};
use windows::core::{PCSTR, s};

use crate::checks::{refresh_period_ms, sleep_ms};
use crate::d3d11::{GREEN, Gpu, RED, at};
use crate::libovr::{Api, Eyes, Game};
use crate::math::{self, Matrix};
use crate::report::Report;

/// Draws one cube from the vertex number alone. The floor is a cube without height.
const SHADER: &str = r"
cbuffer Shape : register(b0) {
    row_major float4x4 clip_from_shape;
    float3 color;
    float grid; // half the size of the floor in metres; 0 for a cube without lines
};

struct Corner {
    float4 position : SV_Position;
    float2 place : PLACE;
    float light : LIGHT;
};

Corner vs_main(uint id : SV_VertexID) {
    static const float2 corners[6] = {
        float2(-1, -1), float2(1, -1), float2(-1, 1), float2(-1, 1), float2(1, -1), float2(1, 1)
    };
    uint face = id / 6;
    uint axis = face / 2;
    float side = face % 2 ? 1 : -1;
    float2 uv = corners[id % 6];
    uv.x *= side; // keeps the front of each face outside
    float3 p = float3(side, uv);
    p = axis == 0 ? p.xyz : axis == 1 ? p.zxy : p.yzx;

    Corner corner;
    corner.position = mul(clip_from_shape, float4(p, 1));
    corner.place = p.xz * grid;
    corner.light = 0.5 + 0.25 * axis;
    return corner;
}

float4 ps_main(Corner corner) : SV_Target {
    if (grid == 0) return float4(color * corner.light, 1);
    float2 away = abs(frac(corner.place + 0.5) - 0.5) / fwidth(corner.place);
    float no_line = saturate(min(away.x, away.y) - 0.5);
    return float4(lerp(color, color * 0.1, no_line), 1);
}
";

/// The constant buffer of the shader.
#[repr(C)]
struct Shape {
    clip_from_shape: Matrix,
    color: [f32; 3],
    grid: f32,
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

pub struct Painter {
    context: ID3D11DeviceContext1,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    shape: ID3D11Buffer,
    rasterizer: ID3D11RasterizerState,
}

impl Painter {
    pub fn new(gpu: &Gpu) -> Result<Self, String> {
        let vertex_code = compile(s!("vs_main"), s!("vs_5_0"))?;
        let pixel_code = compile(s!("ps_main"), s!("ps_5_0"))?;
        let buffer = D3D11_BUFFER_DESC {
            ByteWidth: size_of::<Shape>() as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let state = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_BACK,
            FrontCounterClockwise: true.into(),
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let (mut vertex, mut pixel, mut shape, mut rasterizer) = (None, None, None, None);
        unsafe {
            gpu.device
                .CreateVertexShader(&vertex_code, None, Some(&mut vertex))
                .map_err(at("CreateVertexShader"))?;
            gpu.device
                .CreatePixelShader(&pixel_code, None, Some(&mut pixel))
                .map_err(at("CreatePixelShader"))?;
            gpu.device
                .CreateBuffer(&buffer, None, Some(&mut shape))
                .map_err(at("CreateBuffer"))?;
            gpu.device
                .CreateRasterizerState(&state, Some(&mut rasterizer))
                .map_err(at("CreateRasterizerState"))?;
        }
        match (vertex, pixel, shape, rasterizer) {
            (Some(vertex), Some(pixel), Some(shape), Some(rasterizer)) => Ok(Self {
                context: gpu.context.clone(),
                vertex,
                pixel,
                shape,
                rasterizer,
            }),
            _ => Err("Direct3D 11 succeeded without an object".into()),
        }
    }

    /// Draws a view of the room from `pose`. Without a depth view the last object is on top.
    pub fn draw(
        &self,
        view: &ID3D11RenderTargetView,
        depth: Option<&ID3D11DepthStencilView>,
        size: Sizei,
        projection: Matrix,
        pose: Posef,
        objects: &[Object],
    ) {
        let context = &self.context;
        unsafe {
            context.OMSetRenderTargets(Some(&[Some(view.clone())]), depth);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: size.w as f32,
                Height: size.h as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            context.RSSetState(&self.rasterizer);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.vertex, None);
            context.PSSetShader(&self.pixel, None);
            context.VSSetConstantBuffers(0, Some(&[Some(self.shape.clone())]));
            context.PSSetConstantBuffers(0, Some(&[Some(self.shape.clone())]));
        }
        let eye_from_room = math::invert(pose);
        for object in objects {
            let [x, y, z] = object.half_size;
            let place = math::compose(eye_from_room, object.place);
            let place = math::matrix(place, Vector3f { x, y, z });
            let shape = Shape {
                clip_from_shape: math::product(projection, place),
                color: object.color,
                grid: object.grid,
            };
            let data = (&raw const shape).cast::<c_void>();
            unsafe {
                context.UpdateSubresource(&self.shape, 0, None, data, 0, 0);
                context.Draw(36, 0);
            }
        }
    }
}

/// Draws both eyes and commits their textures.
fn draw_eyes(
    painter: &Painter,
    game: &Game,
    eyes: &Eyes,
    poses: [Posef; 2],
    tracking: &TrackingState,
) -> Result<(), String> {
    // shortcut: no depth buffer, so the hands always cover the floor and the right hand the left
    // one; add a depth texture when the scene gets more objects.
    let mut objects = vec![FLOOR];
    for (hand, color) in [[1.0, 0.4, 0.1], [0.1, 0.6, 1.0]].into_iter().enumerate() {
        if tracking.hand_status[hand] & STATUS_ORIENTATION_VALID != 0 {
            objects.push(Object {
                place: tracking.hands[hand].pose,
                half_size: [0.04; 3],
                color,
                grid: 0.0,
            });
        }
    }
    for (eye, pose) in poses.into_iter().enumerate() {
        let chain = &eyes.chains[eye];
        let fov = game.hmd.default_eye_fov[eye];
        let view = game.gpu.target_view(&chain.texture(-1)?)?;
        game.gpu.fill(&view, [0.01, 0.01, 0.02, 1.0], None);
        let projection = math::projection(fov, 0.05, 100.0);
        painter.draw(&view, None, chain.size, projection, pose, &objects);
        // The left eye has a red mark up on the left, the right eye a green one on the right.
        let (color, right) = [(RED, -0.4), (GREEN, 0.4)][eye];
        let mark = math::square(fov, chain.size, [right, 0.4]);
        game.gpu.fill(&view, color, Some(mark));
        game.api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
    }
    Ok(())
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>, String> {
    let (mut code, mut errors) = (None, None);
    let result = unsafe {
        D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            None,
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    let bytes = |blob: &ID3DBlob| unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
            .to_vec()
    };
    result.map_err(|e| {
        let text = errors.as_ref().map(bytes).unwrap_or_default();
        format!("D3DCompile: {e}: {}", String::from_utf8_lossy(&text))
    })?;
    code.as_ref()
        .map(bytes)
        .ok_or("D3DCompile gave no code".into())
}

pub fn run(api: &'static Api, minor: u32, report: &mut Report) {
    report.group = "scene";
    // Shown before the scene starts, because Ctrl+C ends the program without a report.
    for (name, expected) in [
        ("floor", "the grid stands still when you move your head"),
        (
            "hands",
            "an orange cube follows the left hand, a blue one the right hand",
        ),
        (
            "eyes",
            "only the left eye sees a red mark, only the right eye a green one",
        ),
        (
            "menu",
            "picture and hands come back after the SteamVR menu was open",
        ),
        (
            "headset off",
            "picture and hands come back after a minute without the headset",
        ),
    ] {
        report.needs_human(name, expected, "look at it");
    }
    match play(api, minor) {
        Ok(()) => report.set("ended_by", json!("should_quit")),
        Err(text) => report.check("runs to its end", false, "no error", text),
    }
}

/// Returns when the game should quit. Sends frames only while `IsVisible` is 1.
fn play(api: &'static Api, minor: u32) -> Result<(), String> {
    let game = Game::start(api, minor)?;
    let origin = game.set_origin(TRACKING_ORIGIN_FLOOR_LEVEL);
    api.ok("ovr_SetTrackingOriginType", origin)?;
    let eyes = Eyes::new(&game)?;
    let painter = Painter::new(&game.gpu)?;
    let mut index = 0;
    loop {
        let (result, status) = game.status();
        api.ok("ovr_GetSessionStatus", result)?;
        if status.should_quit != 0 {
            return Ok(());
        }
        if status.display_lost != 0 {
            return Err("the display is lost".into());
        }
        if status.visible == 0 {
            sleep_ms(refresh_period_ms(&game));
            continue;
        }
        let tracking = game.tracking(game.predicted(index));
        let poses = game.eye_poses(tracking.head.pose);
        draw_eyes(&painter, &game, &eyes, poses, &tracking)?;
        let result = game.submit2(index, &eyes.layer(poses));
        api.ok("ovr_SubmitFrame2", result)?;
        index += 1;
    }
}
