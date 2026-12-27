//! `--scene`: a room for a person with a headset. A floor grid, a cube on each hand and a
//! different corner mark for each eye, until Ctrl+C or `ShouldQuit`.

use oxivr_core::abi::*;
use serde_json::json;

use crate::checks::{refresh_period_ms, sleep_ms};
use crate::geometry::{self, FLOOR, Object};
use crate::graphics::{GREEN, RED};
use crate::libovr::{Api, Eyes, Game};
use crate::math;
use crate::report::Report;

/// Draws both eyes and commits their textures.
fn draw_eyes(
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
        let (texture, desc) = (&chain.texture(-1)?, &chain.desc);
        let ground = [(None, [0.01, 0.01, 0.02, 1.0])];
        game.gpu.fill(texture, desc, &ground)?;
        let projection = math::projection(fov, 0.05, 100.0);
        let vertices = geometry::vertices(projection, pose, &objects);
        game.gpu.draw((texture, desc), None, &vertices)?;
        // The left eye has a red mark up on the left, the right eye a green one on the right.
        let (color, right) = [(RED, -0.4), (GREEN, 0.4)][eye];
        let mark = math::square(fov, chain.size, [right, 0.4]);
        game.gpu.fill(texture, desc, &[(Some(mark), color)])?;
        game.api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
    }
    Ok(())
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
        draw_eyes(&game, &eyes, poses, &tracking)?;
        let result = game.submit2(index, &eyes.layer(poses));
        api.ok("ovr_SubmitFrame2", result)?;
        index += 1;
    }
}
