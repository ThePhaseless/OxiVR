//! `--play`: a room for a person who tries the controllers, their vibration, the sound, the play
//! area and the recentering, until Ctrl+C or `ShouldQuit`.

use std::ptr::null_mut;
use std::time::{Duration, Instant};

use oxivr_core::abi::*;
use serde_json::json;
use windows::Win32::Media::Audio::{
    CALLBACK_NULL, HWAVEOUT, WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEHDR, WHDR_DONE, waveOutClose,
    waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite,
};
use windows::core::PSTR;

use crate::answers::wave_name;
use crate::checks::{Outcome, refresh_period_ms, sleep_ms};
use crate::geometry::{self, FLOOR, Object};
use crate::libovr::{Api, Chain, Eyes, Game, Layer, plain};
use crate::math;
use crate::report::Report;

type Rgb = [f32; 3];

const OFF: Rgb = [0.06; 3];
const BUTTON: Rgb = [1.0, 0.7, 0.0];
const TOUCH: Rgb = [0.1, 0.7, 1.0];
const TRIGGER: Rgb = [1.0, 0.1, 0.05];
const GRIP: Rgb = [0.6, 0.1, 1.0];
const STICK: Rgb = [0.1, 1.0, 0.2];
const HANDS: [Rgb; 2] = [[1.0, 0.4, 0.1], [0.1, 0.6, 1.0]];
const EDGE: Rgb = [0.9, 0.9, 0.2];
const CLOSEST: Rgb = [1.0, 0.0, 0.6];

/// The boxes of each hand from left to right.
const BUTTONS: [&[u32]; 2] = [
    &[BUTTON_X, BUTTON_Y, BUTTON_LTHUMB, BUTTON_ENTER],
    &[BUTTON_A, BUTTON_B, BUTTON_RTHUMB],
];
const TOUCHES: [&[u32]; 2] = [
    &[
        TOUCH_X,
        TOUCH_Y,
        TOUCH_LTHUMB,
        TOUCH_LTHUMB_REST,
        TOUCH_LINDEX_TRIGGER,
        TOUCH_LINDEX_POINTING,
        TOUCH_LTHUMB_UP,
    ],
    &[
        TOUCH_A,
        TOUCH_B,
        TOUCH_RTHUMB,
        TOUCH_RTHUMB_REST,
        TOUCH_RINDEX_TRIGGER,
        TOUCH_RINDEX_POINTING,
        TOUCH_RTHUMB_UP,
    ],
];
const PAD_BUTTONS: [u32; 14] = [
    BUTTON_A,
    BUTTON_B,
    BUTTON_X,
    BUTTON_Y,
    BUTTON_UP,
    BUTTON_DOWN,
    BUTTON_LEFT,
    BUTTON_RIGHT,
    BUTTON_ENTER,
    BUTTON_BACK,
    BUTTON_LSHOULDER,
    BUTTON_RSHOULDER,
    BUTTON_LTHUMB,
    BUTTON_RTHUMB,
];
/// Ahead of the player, below the eyes and larger than the ones on the hands.
const PAD: Panel = Panel {
    place: math::at(0.0, 1.0, -1.2),
    scale: 3.0,
};

/// Shows inputs. Its front is +Z.
struct Panel {
    place: Posef,
    scale: f32,
}

impl Panel {
    fn block(&self, centre: [f32; 3], half_size: [f32; 3], color: Rgb) -> Object {
        let [x, y, z] = centre.map(|v| v * self.scale);
        Object {
            place: math::compose(self.place, math::at(x, y, z)),
            half_size: half_size.map(|v| v * self.scale),
            color,
            grid: 0.0,
        }
    }

    /// A row of boxes, one for each bit.
    fn lights(&self, y: f32, bits: &[u32], state: u32, color: Rgb) -> impl Iterator<Item = Object> {
        let middle = (bits.len() as f32 - 1.0) / 2.0;
        bits.iter().enumerate().map(move |(i, bit)| {
            let color = if state & bit != 0 { color } else { OFF };
            self.block([(i as f32 - middle) * 0.018, y, 0.0], [0.007; 3], color)
        })
    }

    /// Grows from left to right with a value from 0 to 1.
    fn bar(&self, y: f32, value: f32, color: Rgb) -> [Object; 2] {
        const HALF: f32 = 0.06;
        let filled = HALF * value.clamp(0.0, 1.0);
        [
            self.block([0.0, y, 0.0], [HALF, 0.004, 0.002], OFF),
            self.block([filled - HALF, y, 0.001], [filled, 0.004, 0.002], color),
        ]
    }

    fn stick(&self, x: f32, stick: Vector2f) -> [Object; 2] {
        const HALF: f32 = 0.02;
        let dot = [x + stick.x * HALF, 0.13 + stick.y * HALF, 0.004];
        [
            self.block([x, 0.13, 0.0], [HALF, HALF, 0.001], OFF),
            self.block(dot, [0.004; 3], STICK),
        ]
    }

    fn triggers(&self, state: &InputState, hand: usize) -> impl Iterator<Item = Object> {
        self.bar(0.086, state.hand_trigger[hand], GRIP)
            .into_iter()
            .chain(self.bar(0.098, state.index_trigger[hand], TRIGGER))
    }
}

/// The hand itself, its ray and everything that it touches or presses.
fn hand_objects(hand: usize, pose: Posef, touch: &InputState) -> Vec<Object> {
    let panel = Panel {
        place: pose,
        scale: 1.0,
    };
    let mut objects = vec![
        panel.block([0.0; 3], [0.03; 3], HANDS[hand]),
        panel.block([0.0, 0.0, -1.5], [0.002, 0.002, 1.5], HANDS[hand]),
    ];
    objects.extend(panel.lights(0.05, TOUCHES[hand], touch.touches, TOUCH));
    objects.extend(panel.lights(0.068, BUTTONS[hand], touch.buttons, BUTTON));
    objects.extend(panel.triggers(touch, hand));
    objects.extend(panel.stick(0.0, touch.thumbstick[hand]));
    objects
}

fn pad_objects(pad: &InputState) -> Vec<Object> {
    let mut objects: Vec<_> = PAD
        .lights(0.068, &PAD_BUTTONS, pad.buttons, BUTTON)
        .collect();
    objects.extend(PAD.bar(0.086, pad.index_trigger[1], TRIGGER));
    objects.extend(PAD.bar(0.098, pad.index_trigger[0], TRIGGER));
    objects.extend(PAD.stick(-0.04, pad.thumbstick[0]));
    objects.extend(PAD.stick(0.04, pad.thumbstick[1]));
    objects
}

/// A thin beam on the floor between two corners.
fn beam(a: Vector3f, b: Vector3f) -> Object {
    let (x, z) = (b.x - a.x, b.z - a.z);
    let middle = math::at((a.x + b.x) / 2.0, (a.y + b.y) / 2.0, (a.z + b.z) / 2.0);
    Object {
        place: math::compose(middle, math::yaw((-z).atan2(x).to_degrees())),
        half_size: [x.hypot(z) / 2.0, 0.01, 0.01],
        color: EDGE,
        grid: 0.0,
    }
}

/// A post at every corner of the play area and a beam to the next one. Nothing without a play area.
fn edge_objects(game: &Game) -> Result<Vec<Object>, String> {
    let get = |points, count: &mut i32| {
        let result = unsafe {
            (game.api.get_boundary_geometry)(game.session(), BOUNDARY_PLAY_AREA, points, count)
        };
        game.api.ok("ovr_GetBoundaryGeometry", result)
    };
    // As games do: first the count, then the points.
    let mut count = 0;
    get(null_mut(), &mut count)?;
    let mut points = vec![Vector3f::default(); count.max(0) as usize];
    if !points.is_empty() {
        get(points.as_mut_ptr(), &mut count)?;
    }
    let next = points.iter().cycle().skip(1);
    Ok(points
        .iter()
        .zip(next)
        .flat_map(|(&a, &b)| {
            let post = Object {
                place: math::at(a.x, a.y + 1.25, a.z),
                half_size: [0.02, 1.25, 0.02],
                color: EDGE,
                grid: 0.0,
            };
            [post, beam(a, b)]
        })
        .collect())
}

/// The point of the play area's walls that is closest to a hand.
fn closest_object(game: &Game, hand: Vector3f) -> Result<Option<Object>, String> {
    let mut found = BoundaryTestResult::default();
    let result = unsafe {
        (game.api.test_boundary_point)(game.session(), &hand, BOUNDARY_PLAY_AREA, &mut found)
    };
    game.api.ok("ovr_TestBoundaryPoint", result)?;
    let point = found.point;
    Ok((result == SUCCESS).then(|| Object {
        place: math::at(point.x, point.y, point.z),
        half_size: [0.03; 3],
        color: CLOSEST,
        grid: 0.0,
    }))
}

/// Three ticks of 31 ms with 94 ms of silence between them, at 320 samples per second.
fn three_ticks() -> Vec<u8> {
    let tick = [[255; 10].as_slice(), &[0; 30]].concat();
    tick.repeat(3)
}

/// One second of 440 Hz.
fn tone() -> Vec<i16> {
    let step = std::f32::consts::TAU * 440.0 / TONE_RATE as f32;
    (0..TONE_RATE)
        .map(|i| ((i as f32 * step).sin() * 8000.0) as i16)
        .collect()
}

const TONE_RATE: u32 = 48000;

/// Plays the tone to its end on a device of Windows' older sound functions.
fn play_tone(device: u32) -> Result<(), String> {
    let ok = |step: &str, code: u32| match code {
        0 => Ok(()),
        _ => Err(format!("{step} returned {code} for wave device {device}")),
    };
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: TONE_RATE,
        nAvgBytesPerSec: 2 * TONE_RATE,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let mut samples = tone();
    let mut header = WAVEHDR {
        lpData: PSTR(samples.as_mut_ptr().cast()),
        dwBufferLength: size_of_val(&samples[..]) as u32,
        ..Default::default()
    };
    // Windows writes to the header while the sound plays, so it is only used through this pointer.
    let header = &raw mut header;
    let size = size_of::<WAVEHDR>() as u32;
    let mut out = HWAVEOUT::default();
    unsafe {
        let opened = waveOutOpen(Some(&mut out), device, &format, None, None, CALLBACK_NULL);
        ok("waveOutOpen", opened)?;
        let played = ok(
            "waveOutPrepareHeader",
            waveOutPrepareHeader(out, header, size),
        )
        .and_then(|()| ok("waveOutWrite", waveOutWrite(out, header, size)))
        .and_then(|()| {
            let begin = Instant::now();
            while (&raw const (*header).dwFlags).read_volatile() & WHDR_DONE == 0 {
                if begin.elapsed() > Duration::from_secs(3) {
                    return Err(format!("wave device {device} does not finish the tone"));
                }
                sleep_ms(10);
            }
            Ok(())
        });
        // Gives the samples back also when the device hangs.
        waveOutReset(out);
        waveOutUnprepareHeader(out, header, size);
        waveOutClose(out);
        played
    }
}

/// Starts the tone on the device that the library names now. A person hears whether it works, so
/// an error is only shown.
fn start_tone(api: &Api) {
    let mut device = 0;
    let result = unsafe { (api.get_audio_out_wave_id)(&mut device) };
    if let Err(text) = api.ok("ovr_GetAudioDeviceOutWaveId", result) {
        eprintln!("no tone: {text}");
        return;
    }
    // Opening a device takes longer than a frame.
    std::thread::spawn(move || {
        if let Err(text) = play_tone(device) {
            eprintln!("no tone: {text}");
        }
    });
}

/// What the player pressed in the last frame.
#[derive(Default)]
struct Pressed {
    touch: InputState,
    pad: InputState,
}

impl Pressed {
    /// Does what the inputs ask for and remembers them.
    fn react(&mut self, game: &Game, touch: InputState, pad: InputState) -> Outcome {
        let api = game.api;
        for (hand, controller) in [CONTROLLER_LTOUCH, CONTROLLER_RTOUCH]
            .into_iter()
            .enumerate()
        {
            let (now, before) = (touch.index_trigger[hand], self.touch.index_trigger[hand]);
            // Also once with 0, which stops it. After that a call would empty the sample queue.
            if now > 0.0 || before > 0.0 {
                let result = game.vibrate(controller, 1.0, now);
                api.ok("ovr_SetControllerVibration", result)?;
            }
            if touch.hand_trigger[hand] > 0.5 && self.touch.hand_trigger[hand] <= 0.5 {
                let result = game.submit_samples(controller, &three_ticks());
                api.ok("ovr_SubmitControllerVibration", result)?;
            }
        }
        if pad.buttons & !self.pad.buttons & BUTTON_A != 0 {
            let result = game.vibrate(CONTROLLER_XBOX, 0.5, 1.0);
            api.ok("ovr_SetControllerVibration for the pad", result)?;
        }
        let pressed = touch.buttons & !self.touch.buttons;
        if pressed & (BUTTON_A | BUTTON_X) != 0 {
            start_tone(api);
        }
        if pressed & (BUTTON_B | BUTTON_Y) != 0 {
            let result = unsafe { (api.recenter)(game.session()) };
            if result == ERROR_INVALID_HEADSET_ORIENTATION {
                eprintln!("not recentered: the head looks straight up or down");
            } else {
                api.ok("ovr_RecenterTrackingOrigin", result)?;
            }
        }
        *self = Self { touch, pad };
        Ok(())
    }
}

fn input(game: &Game, controller: u32) -> Result<InputState, String> {
    let (result, state) = game.input(controller);
    game.api.ok("ovr_GetInputState", result)?;
    Ok(state)
}

/// Draws both eyes and their depth, commits the textures and gives them as a layer.
fn draw(
    game: &Game,
    eyes: &Eyes,
    depth: &[Chain; 2],
    poses: [Posef; 2],
    objects: &[Object],
) -> Result<Layer, String> {
    let mut projection = TimewarpProjectionDesc::default();
    for (eye, pose) in poses.into_iter().enumerate() {
        let (chain, depth) = (&eyes.chains[eye], &depth[eye]);
        let (texture, desc) = (&chain.texture(-1)?, &chain.desc);
        game.gpu
            .fill(texture, desc, &[(None, [0.01, 0.01, 0.02, 1.0])])?;
        let (depth_texture, depth_desc) = (&depth.texture(-1)?, &depth.desc);
        game.gpu.fill_depth(depth_texture, depth_desc, 1.0)?;
        let matrix = math::projection(game.hmd.default_eye_fov[eye], 0.05, 100.0);
        // The third and fourth row do not depend on the eye.
        projection = TimewarpProjectionDesc {
            projection22: matrix[2][2],
            projection23: matrix[2][3],
            projection32: matrix[3][2],
        };
        let vertices = geometry::vertices(matrix, pose, objects);
        let depth_target = Some((depth_texture, depth_desc));
        game.gpu.draw((texture, desc), depth_target, &vertices)?;
        for chain in [chain, depth] {
            game.api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
        }
    }
    let [left, right] = &eyes.chains;
    let body = EyeFovDepthBody {
        eye_fov: EyeFovBody {
            color: [left.handle(), right.handle()],
            viewport: [left.body().viewport[0], right.body().viewport[1]],
            render_pose: poses,
            ..left.body()
        },
        depth: depth.each_ref().map(Chain::handle),
        projection,
    };
    Ok(Layer::new(game.minor, LAYER_EYE_FOV_DEPTH, body))
}

/// The name of the speaker or the microphone that the library gives to games.
fn device_name(api: &Api, output: bool) -> String {
    let get = if output {
        api.get_audio_out_wave_id
    } else {
        api.get_audio_in_wave_id
    };
    let mut id = 0;
    let result = unsafe { get(&mut id) };
    if result < 0 {
        return format!("no device, code {result}");
    }
    wave_name(output, id).unwrap_or_else(|| "a device without a name".into())
}

pub fn run(api: &'static Api, minor: u32, report: &mut Report) {
    report.group = "play";
    // Shown before the room starts, because Ctrl+C ends the program without a report.
    for (name, expected) in [
        (
            "hands",
            "an orange cube sits in the left hand, a blue one in the right hand, and each ray \
             points where the hand points",
        ),
        (
            "buttons",
            "the upper row above each hand lights up yellow, from the left: X, Y, stick, menu; on \
             the right hand A, B, stick",
        ),
        (
            "touches",
            "the lower row lights up blue, from the left: X or A, Y or B, stick, thumb rest, index \
             trigger, pointing (finger off the trigger), thumb up",
        ),
        (
            "triggers and stick",
            "the red bar follows the index trigger, the purple one the grip, the green dot the \
             stick",
        ),
        (
            "constant vibration",
            "as strong as the index trigger is pulled, and it stops with it",
        ),
        ("vibration samples", "the grip gives three separate ticks"),
        ("tone", "A or X plays one second of sound in the headset"),
        (
            "recentering",
            "B or Y puts you in the middle, looking ahead; the SteamVR recentering does the same",
        ),
        (
            "play area",
            "yellow posts and lines stand on its edge, and a pink cube marks the closest point to \
             the right hand; none of them when SteamVR has no play area",
        ),
        (
            "one controller",
            "the room goes on when you switch one off, and its hand comes back when you switch it \
             on",
        ),
        (
            "Xbox pad",
            "a panel ahead shows it while it is connected, also when you do not use Touch; from \
             the left: A, B, X, Y, up, down, left, right, Start, View, left and right shoulder, \
             left and right stick; the upper bar is the left trigger",
        ),
        (
            "vibration of the pad",
            "one press of its A gives about 2.5 s, then it stops",
        ),
    ] {
        report.needs_human(name, expected, "try it");
    }
    match play(api, minor, report) {
        Ok(()) => report.set("ended_by", json!("should_quit")),
        Err(text) => report.check("runs to its end", false, "no error", text),
    }
}

/// Returns when the game should quit. Sends frames only while `IsVisible` is 1.
fn play(api: &'static Api, minor: u32, report: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    for (name, output) in [("speaker", true), ("microphone", false)] {
        let expected = "the headset, or the default device of Windows";
        report.needs_human(name, expected, &device_name(api, output));
    }
    let origin = game.set_origin(TRACKING_ORIGIN_FLOOR_LEVEL);
    api.ok("ovr_SetTrackingOriginType", origin)?;
    let eyes = Eyes::new(&game)?;
    let depth = |eye: usize| {
        let size = eyes.chains[eye].size;
        game.chain(&plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, size))
    };
    let depth = [depth(0)?, depth(1)?];
    let mut pressed = Pressed::default();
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
        let index = game.begin_next()?;
        let touch = input(&game, CONTROLLER_TOUCH)?;
        let pad = input(&game, CONTROLLER_XBOX)?;
        // Before the poses are read, because it can move the origin.
        pressed.react(&game, touch, pad)?;

        let tracking = game.tracking(game.predicted(index));
        let mut objects = vec![FLOOR];
        objects.extend(edge_objects(&game)?);
        for hand in 0..2 {
            if tracking.hand_status[hand] & STATUS_ORIENTATION_VALID != 0 {
                objects.extend(hand_objects(hand, tracking.hands[hand].pose, &touch));
            }
        }
        if tracking.hand_status[1] & STATUS_POSITION_VALID != 0 {
            objects.extend(closest_object(&game, tracking.hands[1].pose.position)?);
        }
        let types = unsafe { (api.get_connected_controller_types)(game.session()) };
        if types & CONTROLLER_XBOX != 0 {
            objects.extend(pad_objects(&pad));
        }
        let poses = game.eye_poses(tracking.head.pose);
        let layer = draw(&game, &eyes, &depth, poses, &objects)?;
        api.ok("ovr_EndFrame", game.end(index, &[&layer]))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_near(a: Posef, [x, y, z]: [f32; 3]) -> bool {
        let p = a.position;
        (p.x - x).abs() < 1e-5 && (p.y - y).abs() < 1e-5 && (p.z - z).abs() < 1e-5
    }

    #[test]
    fn beam_reaches_both_corners() {
        let corner = |x, z| Vector3f { x, y: 0.0, z };
        let beam = beam(corner(1.0, -2.0), corner(-0.5, 0.0));
        let [half, ..] = beam.half_size;
        let end = |x| math::compose(beam.place, math::at(x, 0.0, 0.0));
        assert!(is_near(end(-half), [1.0, 0.0, -2.0]));
        assert!(is_near(end(half), [-0.5, 0.0, 0.0]));
    }

    #[test]
    fn panel_shows_inputs() {
        let panel = Panel {
            place: math::at(1.0, 0.0, 0.0),
            scale: 2.0,
        };
        let lights: Vec<_> = panel.lights(0.05, &[1, 2, 4], 2, BUTTON).collect();
        assert_eq!(
            [0, 1, 2].map(|i| lights[i].color == BUTTON),
            [false, true, false]
        );
        assert!(is_near(lights[2].place, [1.036, 0.1, 0.0]));

        // A quarter covers the bar from its left end on.
        let [_, filled] = panel.bar(0.0, 0.25, TRIGGER);
        assert!((filled.half_size[0] - 0.03).abs() < 1e-6);
        assert!(is_near(filled.place, [0.91, 0.0, 0.002]));
    }

    #[test]
    fn clips_fit() {
        // The queue of the library takes 256 samples at once.
        assert_eq!(three_ticks().len(), 120);
        assert_eq!(tone().len(), TONE_RATE as usize);
    }
}
