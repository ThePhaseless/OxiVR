//! Checks of the calls that need neither a frame nor a controller: properties, the helpers that
//! are normally compiled into a game, sound devices and small answers.

use std::ffi::{CStr, c_char};
use std::ptr::{null, null_mut};

use oxivr_core::abi::*;
use serde_json::{Value, json};
use windows::Win32::Media::Audio::{
    WAVEINCAPSW, WAVEOUTCAPSW, waveInGetDevCapsW, waveInGetNumDevs, waveOutGetDevCapsW,
    waveOutGetNumDevs,
};
use windows::core::GUID;

use crate::checks::{Check, Outcome};
use crate::libovr::{Api, FnHandFunction, FnHybridFunction, Game};
use crate::math::{self, at, compose, pitch, yaw};
use crate::report::Report;

pub const GROUPS: [(&str, Check); 4] = [
    ("properties", properties),
    ("helpers", helpers),
    ("audio", audio),
    ("small answers", small_answers),
];

/// The last error that [`noting`] puts there before each call. No property gives it.
const NO_ERROR: OvrResult = ERROR_INVALID_SESSION;

/// The answer of a call that has no result code, and the last error after it.
fn noting<T>(api: &Api, call: impl FnOnce() -> T) -> (T, OvrResult) {
    unsafe { (api.get_session_status)(null_mut(), &mut SessionStatus::default()) };
    let answer = call();
    (answer, api.last_error().0)
}

fn properties(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    const REFUSED: OvrResult = ERROR_INVALID_PARAMETER;
    const UNKNOWN: &CStr = c"OxiVRNoSuchProperty";
    let game = Game::start(api, minor)?;
    let session = game.session();

    let get_bool = |name: &CStr, default| {
        noting(api, || unsafe {
            (api.get_bool)(session, name.as_ptr(), default)
        })
    };
    let get_int = |name: &CStr, default| {
        noting(api, || unsafe {
            (api.get_int)(session, name.as_ptr(), default)
        })
    };
    let get_float = |name: &CStr, default| {
        noting(api, || unsafe {
            (api.get_float)(session, name.as_ptr(), default)
        })
    };
    // 9.0 stands wherever the library has written nothing.
    let get_floats = |name: &CStr, capacity: u32| {
        let mut values = [9.0; 8];
        let (count, error) = noting(api, || unsafe {
            (api.get_float_array)(session, name.as_ptr(), values.as_mut_ptr(), capacity)
        });
        (count, values, error)
    };
    let get_string = |name: &CStr, default: &CStr| {
        let (text, error) = noting(api, || unsafe {
            (api.get_string)(session, name.as_ptr(), default.as_ptr())
        });
        (text_of(text), error)
    };
    let set_bool = |name: &CStr, value| {
        noting(api, || unsafe {
            (api.set_bool)(session, name.as_ptr(), value)
        })
    };
    let set_int = |name: &CStr, value| {
        noting(api, || unsafe {
            (api.set_int)(session, name.as_ptr(), value)
        })
    };
    let set_float = |name: &CStr, value| {
        noting(api, || unsafe {
            (api.set_float)(session, name.as_ptr(), value)
        })
    };
    let set_floats = |name: &CStr, values: &[f32]| {
        let count = values.len() as u32;
        noting(api, || unsafe {
            (api.set_float_array)(session, name.as_ptr(), values.as_ptr(), count)
        })
    };
    let set_string = |name: &CStr, value: &CStr| {
        noting(api, || unsafe {
            (api.set_string)(session, name.as_ptr(), value.as_ptr())
        })
    };

    // Start values. The default of each question is another number.
    for name in [
        c"PerfHudMode",
        c"PerfHudModeAll",
        c"LayerHudMode",
        c"LayerHudCurrentLayer",
        c"DebugHudStereoMode",
        c"EyeReliefDial",
    ] {
        r.equal(&format!("{name:?}"), (0, NO_ERROR), get_int(name, 7));
    }
    for name in [
        c"LayerHudShowAll",
        c"DebugHudStereoGuideInfoEnable",
        c"HSWVisible",
        c"CustomEyeRender",
    ] {
        r.equal(&format!("{name:?}"), (0, NO_ERROR), get_bool(name, 1));
    }
    for (name, value) in [
        (c"PlayerHeight", 1.778),
        (c"EyeHeight", 1.675),
        (c"IPD", 0.064),
        (c"AdaptiveGpuPerformanceScale", 1.0),
        (c"CpuStartToGpuEndSeconds", 0.0),
        (c"PixelsPerDisplayPixel", 0.0),
        (c"PixelsPerDisplayPixelOverride", 0.0),
        (c"ClientFovTanAngleMultiplierX", 0.0),
        (c"ClientFovTanAngleMultiplierY", 0.0),
    ] {
        r.equal(
            &format!("{name:?}"),
            (value, NO_ERROR),
            get_float(name, 7.0),
        );
    }
    let origin = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
    let arrays: [(&CStr, &[f32]); 10] = [
        (c"NeckEyeDistance", &[0.0805, 0.075]),
        (c"EyeToNoseDist", &[0.032, 0.032]),
        (c"NeckModelVector3f", &[0.0, 0.075, -0.0805]),
        (c"EyeLevelCenteredFromWorld", &origin),
        (c"FloorLevelCenteredFromWorld", &origin),
        (c"DebugHudStereoGuideSize2f", &[0.0; 2]),
        (c"DebugHudStereoGuidePosition3f", &[0.0; 3]),
        (c"DebugHudStereoGuideYawPitchRoll3f", &[0.0; 3]),
        (c"DebugHudStereoGuideColor4f", &[0.0; 4]),
        (c"DistortionClearColor", &[0.0; 4]),
    ];
    for (name, expected) in arrays {
        let mut values = [9.0; 8];
        values[..expected.len()].copy_from_slice(expected);
        let expected = (expected.len() as u32, values, NO_ERROR);
        r.equal(&format!("{name:?}"), expected, get_floats(name, 8));
    }
    r.equal(
        "\"Gender\"",
        ("Unknown".into(), NO_ERROR),
        get_string(c"Gender", c"other"),
    );

    // Keys whose number nobody knows: the default comes back without an error.
    r.equal(
        "unknown number, int",
        (7, NO_ERROR),
        get_int(c"TextureSwapChainDepth", 7),
    );
    r.equal(
        "unknown number, bool",
        (1, NO_ERROR),
        get_bool(c"UseFovStencil", 1),
    );
    r.equal(
        "unknown number, float",
        (7.0, NO_ERROR),
        get_float(c"PixelPersistence", 7.0),
    );
    let (_, values, error) = get_floats(c"ScreenSize", 8);
    r.equal(
        "unknown number, floats",
        ([9.0; 8], NO_ERROR),
        (values, error),
    );

    if r.allows("every setter, and the values after it") {
        // Read back. Each value then returns to its start, because it outlives the session.
        r.equal("set an int", (1, NO_ERROR), set_int(c"PerfHudMode", 3));
        r.equal("read it", (3, NO_ERROR), get_int(c"PerfHudMode", 7));
        r.equal(
            "read it with the prefix server:",
            (3, NO_ERROR),
            get_int(c"server:PerfHudMode", 7),
        );
        set_int(c"server:PerfHudMode", 0);
        r.equal(
            "the prefix server: also sets it",
            (0, NO_ERROR),
            get_int(c"PerfHudMode", 7),
        );
        r.equal("set a bool", (1, NO_ERROR), set_bool(c"LayerHudShowAll", 1));
        r.equal("read it", (1, NO_ERROR), get_bool(c"LayerHudShowAll", 0));
        set_bool(c"LayerHudShowAll", 0);
        let pixels = c"PixelsPerDisplayPixelOverride";
        r.equal("set a float", (1, NO_ERROR), set_float(pixels, 1.25));
        r.equal("read it", (1.25, NO_ERROR), get_float(pixels, 7.0));
        set_float(pixels, 0.0);
        let color = c"DebugHudStereoGuideColor4f";
        r.equal(
            "set floats, one more than there are",
            (1, NO_ERROR),
            set_floats(color, &[0.1, 0.2, 0.3, 0.4, 0.5]),
        );
        r.equal(
            "read them",
            (4, [0.1, 0.2, 0.3, 0.4, 9.0, 9.0, 9.0, 9.0], NO_ERROR),
            get_floats(color, 8),
        );
        r.equal(
            "read them with room for two",
            (2, [0.1, 0.2, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0], NO_ERROR),
            get_floats(color, 2),
        );
        set_floats(color, &[0.0; 4]);

        // Refused
        r.equal("set int IPD", (0, REFUSED), set_int(c"IPD", 7));
        r.equal("set an unknown bool", (0, REFUSED), set_bool(UNKNOWN, 1));
        r.equal(
            "set a read-only float",
            (0, REFUSED),
            set_float(c"IPD", 0.07),
        );
        r.equal("it stays", (0.064, NO_ERROR), get_float(c"IPD", 7.0));
        r.equal(
            "set read-only floats",
            (0, REFUSED),
            set_floats(c"NeckEyeDistance", &[1.0, 1.0]),
        );
        r.equal(
            "set a read-only string",
            (0, REFUSED),
            set_string(c"Gender", c"other"),
        );
        let set = noting(api, || unsafe { (api.set_int)(session, null(), 7) });
        r.equal("set with a NULL name", (0, REFUSED), set);
    }

    // Refused
    r.equal("int IPD", (7, REFUSED), get_int(c"IPD", 7));
    r.equal(
        "float PerfHudMode",
        (7.0, REFUSED),
        get_float(c"PerfHudMode", 7.0),
    );
    r.equal("unknown bool", (1, REFUSED), get_bool(UNKNOWN, 1));
    r.equal("unknown int", (7, REFUSED), get_int(UNKNOWN, 7));
    r.equal("unknown float", (7.0, REFUSED), get_float(UNKNOWN, 7.0));
    r.equal(
        "unknown floats",
        (0, [9.0; 8], REFUSED),
        get_floats(UNKNOWN, 8),
    );
    r.equal(
        "unknown string",
        ("other".into(), REFUSED),
        get_string(UNKNOWN, c"other"),
    );
    let read = noting(api, || unsafe { (api.get_int)(session, null(), 7) });
    r.equal("get with a NULL name", (7, NO_ERROR), read);

    // Of the session
    let near = |r: &mut Report, name: &CStr, expected: f32| {
        let (value, error) = get_float(name, 7.0);
        let ok = (value - expected).abs() < 1e-5 && error == NO_ERROR;
        let text = format!("{expected} without an error");
        r.check(&format!("{name:?}"), ok, &text, (value, error));
    };
    near(r, c"VsyncToNextVsync", 1.0 / game.hmd.refresh_rate);
    let [a, b] = [0, 1].map(|eye| game.render_desc(eye).hmd_to_eye_pose.position);
    let apart = (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z);
    near(r, c"LensSeparation", apart);
    // A bad session is no error by itself. `NO_ERROR` could not tell, so an unknown name comes first.
    game.destroy();
    for (what, handle) in [("NULL", null_mut()), ("a destroyed session", session)] {
        for name in [c"VsyncToNextVsync", c"LensSeparation"] {
            get_float(UNKNOWN, 7.0);
            let value = unsafe { (api.get_float)(handle, name.as_ptr(), 7.0) };
            let answer = (value, api.last_error().0);
            r.equal(&format!("{name:?} of {what}"), (7.0, REFUSED), answer);
        }
    }
    Ok(())
}

fn text_of(text: *const c_char) -> String {
    if text.is_null() {
        return "NULL".into();
    }
    // SAFETY: the library returns a text or the pointer it got, and both end with 0.
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

fn helpers(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    projections(&game, r);
    poses(&game, r);
    sound_files(api, r);
    Ok(())
}

fn same_matrix(a: math::Matrix, b: math::Matrix) -> bool {
    let pairs = a.iter().flatten().zip(b.iter().flatten());
    pairs.into_iter().all(|(a, b)| (a - b).abs() < 1e-4)
}

fn projections(game: &Game, r: &mut Report) {
    const NEAR: f32 = 0.1;
    const FAR: f32 = 100.0;
    let api = game.api;
    let fov = game.hmd.default_eye_fov[0];
    let library = |flags| unsafe { (api.projection)(fov, NEAR, FAR, flags) };
    let own = math::projection(fov, NEAR, FAR);
    for (name, flags) in [
        ("projection", 0),
        (
            "projection, the infinite flag alone changes nothing",
            PROJECTION_FAR_CLIP_AT_INFINITY,
        ),
    ] {
        let matrix = library(flags).m;
        let ok = same_matrix(own, matrix);
        r.check(name, ok, &format!("{own:?}"), matrix);
    }

    // The depth of the near plane and of the far end in clip space.
    let reversed = PROJECTION_FAR_LESS_THAN_NEAR;
    let infinite = reversed | PROJECTION_FAR_CLIP_AT_INFINITY;
    let open_gl = PROJECTION_CLIP_RANGE_OPENGL;
    for (flags, far, near_depth, far_depth) in [
        (0, FAR, 0.0, 1.0),
        (reversed, FAR, 1.0, 0.0),
        (infinite, 1e6, 1.0, 0.0),
        (open_gl, FAR, -1.0, 1.0),
        (open_gl | reversed, FAR, 1.0, -1.0),
        (open_gl | infinite, 1e6, 1.0, -1.0),
    ] {
        for (hand, ahead) in [(0, -1.0), (PROJECTION_LEFT_HANDED, 1.0)] {
            let flags = flags | hand;
            let m = library(flags).m;
            for (plane, distance, depth) in [("near", NEAR, near_depth), ("far", far, far_depth)] {
                // The upper right corner of the plane
                let corner = [fov.right * distance, fov.up * distance, ahead * distance];
                let clip = m.map(|[a, b, c, d]| a * corner[0] + b * corner[1] + c * corner[2] + d);
                let actual = [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]];
                let expected = [1.0, 1.0, depth];
                let ok = clip[3] > 0.0
                    && actual
                        .iter()
                        .zip(expected)
                        .all(|(a, e)| (a - e).abs() < 1e-4);
                r.check(
                    &format!("projection with flags {flags}, corner of the {plane} plane"),
                    ok,
                    &format!("{expected:?}"),
                    actual,
                );
            }
        }
    }

    // The library brings OpenGL depth back to 0..1, so both ways end in the same numbers.
    for flags in [0, open_gl] {
        let desc = unsafe { (api.timewarp_projection)(library(flags), flags) };
        let actual = [desc.projection22, desc.projection23, desc.projection32];
        let expected = [own[2][2], own[2][3], own[3][2]];
        let ok = actual
            .iter()
            .zip(expected)
            .all(|(a, e)| (a - e).abs() < 1e-4);
        let name = format!("timewarp description with flags {flags}");
        r.check(&name, ok, &format!("{expected:?}"), actual);
    }

    // A flat picture 2 m ahead, seen from an eye beside the middle: the place of a pixel must be
    // where the projection shows the same point of the room. Pixel rows count downwards.
    let (scale, distance, eye_x) = (Vector2f { x: 0.002, y: 0.003 }, 2.0, -0.032);
    let ortho = unsafe { (api.ortho_projection)(Matrix4f { m: own }, scale, distance, eye_x) }.m;
    let pixel = [120.0, 80.0];
    let point = [
        pixel[0] * scale.x * distance - eye_x,
        -pixel[1] * scale.y * distance,
        -distance,
    ];
    let seen = |row: [f32; 4]| row[0] * point[0] + row[1] * point[1] + row[2] * point[2] + row[3];
    let expected = [seen(own[0]) / distance, seen(own[1]) / distance, 0.0, 1.0];
    let actual = ortho.map(|row| row[0] * pixel[0] + row[1] * pixel[1] + row[3]);
    let ok = actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (a - e).abs() < 1e-4);
    r.check(
        "place of a pixel in a flat picture",
        ok,
        &format!("{expected:?}"),
        actual,
    );
}

fn same_pose(a: Posef, b: Posef, metres: f32) -> bool {
    let (p, q) = (a.position, b.position);
    let (s, t) = (a.orientation, b.orientation);
    let apart = (p.x - q.x).hypot(p.y - q.y).hypot(p.z - q.z);
    let turn = s.x * t.x + s.y * t.y + s.z * t.z + s.w * t.w;
    apart < metres && (turn.abs() - 1.0).abs() < 1e-3
}

fn poses(game: &Game, r: &mut Report) {
    let api = game.api;
    let head = compose(at(0.5, 1.5, -0.25), compose(yaw(40.0), pitch(-20.0)));
    let (p, q) = (head.position, head.orientation);
    let mirrored = Posef {
        orientation: Quatf {
            x: -q.x,
            w: -q.w,
            ..q
        },
        position: Vector3f { x: -p.x, ..p },
    };
    let mut flipped = Posef::default();
    unsafe { (api.flip_handedness)(&head, &mut flipped) };
    r.equal("the other handedness", mirrored, flipped);
    let mut place = head;
    unsafe { (api.flip_handedness)(&raw const place, &raw mut place) };
    r.equal("the other handedness in place", mirrored, place);

    let offsets = [at(-0.032, 0.001, 0.002), at(0.033, 0.001, 0.002)].map(|pose| pose.position);
    let on_head = |head| offsets.map(|v| compose(head, at(v.x, v.y, v.z)));
    let check = |r: &mut Report, name: &str, head, metres, actual: [Posef; 2]| {
        let expected = on_head(head);
        let ok = (0..2).all(|eye| same_pose(expected[eye], actual[eye], metres));
        r.check(name, ok, &format!("{expected:?}"), actual);
    };
    let mut eyes = [Posef::default(); 2];
    unsafe { (api.calc_eye_poses)(head, offsets.as_ptr(), eyes.as_mut_ptr()) };
    check(r, "ovr_CalcEyePoses", head, 1e-4, eyes);

    let mut eyes = [Posef::default(); 2];
    let mut sampled = -1.0;
    let before = api.now();
    unsafe {
        let (offsets, eyes) = (offsets.as_ptr(), eyes.as_mut_ptr());
        (api.get_eye_poses)(game.session(), 0, 1, offsets, eyes, &mut sampled);
    }
    let after = api.now();
    let ok = (before..=after).contains(&sampled);
    let expected = format!("{before} to {after}");
    r.check("ovr_GetEyePoses: sample time", ok, &expected, sampled);
    // A real head moves a little between the two calls.
    let head = game.tracking(game.predicted(0)).head.pose;
    check(r, "ovr_GetEyePoses", head, 0.01, eyes);
}

/// A WAV file with the plain header of 44 bytes.
fn wav(channels: u16, bits: u16, rate: u32, data: &[u8]) -> Vec<u8> {
    let frame = channels * bits / 8;
    let mut file = b"RIFF".to_vec();
    file.extend((36 + data.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    // Format 1 is whole numbers.
    file.extend([1, channels].map(u16::to_le_bytes).as_flattened());
    file.extend(rate.to_le_bytes());
    file.extend((rate * u32::from(frame)).to_le_bytes());
    file.extend([frame, bits].map(u16::to_le_bytes).as_flattened());
    file.extend(b"data");
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(data);
    file
}

fn sound_files(api: &Api, r: &mut Report) {
    const FRAMES: i16 = 480;
    let read = |file: &[u8], size: usize, channel| {
        let mut sound = AudioChannelData::default();
        let data = file.as_ptr().cast();
        let result = unsafe { (api.read_wav)(&mut sound, data, size as i32, channel) };
        (result, sound)
    };
    // The left channel rises, the right one falls.
    let samples = (0..FRAMES).flat_map(|i| [i * 64, i * -64]);
    let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
    let file = wav(2, 16, 48000, &data);
    for (channel, name, step) in [(0, "left", 64.0), (1, "right", -64.0)] {
        let (result, mut sound) = read(&file, file.len(), channel);
        r.equal(
            &format!("WAV file, {name} channel"),
            (SUCCESS, i32::from(FRAMES), 48000),
            (result, sound.count, sound.frequency),
        );
        if result != SUCCESS || sound.samples.is_null() || sound.count != i32::from(FRAMES) {
            continue;
        }
        // SAFETY: the call succeeded and says that there are so many samples.
        let samples = unsafe { std::slice::from_raw_parts(sound.samples, FRAMES as usize) };
        let wrong = samples
            .iter()
            .enumerate()
            .find(|&(i, sample)| (sample - i as f32 * step / 32767.0).abs() > 1e-5);
        r.equal(&format!("its samples, {name} channel"), None, wrong);

        let mut clip = HapticsClip::default();
        let result = unsafe { (api.gen_haptics)(&mut clip, &sound, 0) };
        // One byte per 150 samples: 48000 samples per second against 320.
        r.equal("clip of the sound", (SUCCESS, 4), (result, clip.count));
        if result == SUCCESS && clip.count == 4 && !clip.samples.is_null() {
            // SAFETY: as above.
            let bytes = unsafe { clip.samples.cast::<[u8; 4]>().read() };
            // 150, 300 and 450 * 64 / 32767 * 255
            r.equal("its bytes", [0, 75, 149, 224], bytes);
        }
        for name in ["released", "released again"] {
            unsafe {
                (api.release_haptics)((&raw mut clip).cast());
                (api.release_audio)((&raw mut sound).cast());
            }
            r.equal(
                name,
                (HapticsClip::default(), AudioChannelData::default()),
                (clip, sound),
            );
        }
    }

    let mut bad_header = file.clone();
    bad_header[8] = b'X';
    for (name, expected, file, size) in [
        ("WAV file of 44 bytes", ERROR_INVALID_PARAMETER, &file, 44),
        (
            "file that is no WAV",
            ERROR_INVALID_OPERATION,
            &bad_header,
            bad_header.len(),
        ),
        (
            "WAV file with 24 bits",
            ERROR_UNSUPPORTED,
            &wav(1, 24, 48000, &data),
            44 + data.len(),
        ),
    ] {
        r.equal(name, expected, read(file, size, 0).0);
    }
    let samples = [0.5; 4];
    let sound = AudioChannelData {
        samples: samples.as_ptr(),
        count: 4,
        frequency: 320,
    };
    let mut clip = HapticsClip::default();
    let result = unsafe { (api.gen_haptics)(&mut clip, &sound, 1) };
    r.equal("clip with mode 1", ERROR_INVALID_PARAMETER, result);
}

/// The name that Windows' older sound functions give a device, cut after 31 characters.
pub fn wave_name(output: bool, id: u32) -> Option<String> {
    // This number stands for "the default device", not for a device.
    if id == u32::MAX {
        return None;
    }
    let (result, name) = if output {
        let mut caps = WAVEOUTCAPSW::default();
        let size = size_of_val(&caps) as u32;
        let result = unsafe { waveOutGetDevCapsW(id as usize, &mut caps, size) };
        (result, caps.szPname)
    } else {
        let mut caps = WAVEINCAPSW::default();
        let size = size_of_val(&caps) as u32;
        let result = unsafe { waveInGetDevCapsW(id as usize, &mut caps, size) };
        (result, caps.szPname)
    };
    (result == 0).then(|| until_zero(&name))
}

fn until_zero(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

fn audio(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let _game = Game::start(api, minor)?;
    let speaker = Direction {
        output: true,
        devices: unsafe { waveOutGetNumDevs() },
        guid: api.get_audio_out_guid,
        text: api.get_audio_out_guid_str,
        wave_id: api.get_audio_out_wave_id,
    };
    let microphone = Direction {
        output: false,
        devices: unsafe { waveInGetNumDevs() },
        guid: api.get_audio_in_guid,
        text: api.get_audio_in_guid_str,
        wave_id: api.get_audio_in_wave_id,
    };
    let sample = json!({ "out": speaker.check(r), "in": microphone.check(r) });
    r.sample("audio", sample);
    Ok(())
}

/// The three questions about the speaker or about the microphone.
struct Direction {
    output: bool,
    /// What Windows counts
    devices: u32,
    guid: FnGetAudioDeviceOutGuid,
    text: FnGetAudioDeviceOutGuidStr,
    wave_id: FnGetAudioDeviceOutWaveId,
}

impl Direction {
    fn check(&self, r: &mut Report) -> Value {
        const UNTOUCHED: u32 = 0xABCD;
        /// `OVR_AUDIO_MAX_DEVICE_STR_SIZE`
        const TEXT: usize = 128;
        let name = if self.output { "speaker" } else { "microphone" };
        let mut guid = Guid {
            data1: 7,
            ..Default::default()
        };
        let mut text = [u16::from(b'x'); TEXT + 8];
        let mut id = UNTOUCHED;
        let results = unsafe {
            [
                (self.guid)(&mut guid),
                (self.text)(text.as_mut_ptr()),
                (self.wave_id)(&mut id),
            ]
        };
        let own_guid = GUID {
            data1: guid.data1,
            data2: guid.data2,
            data3: guid.data3,
            data4: guid.data4,
        };
        let string = until_zero(&text);

        let ok = text[TEXT..].iter().all(|&c| c == u16::from(b'x')) && string.len() < TEXT;
        let expected = "at most 128 characters with the end";
        r.check(
            &format!("{name}: length of the text"),
            ok,
            expected,
            &string,
        );
        // Windows may count devices and still have no default one.
        if self.devices == 0 || results == [ERROR_AUDIO_DEVICE_NOT_FOUND; 3] {
            r.equal(
                &format!("{name}: no device"),
                (
                    [ERROR_AUDIO_DEVICE_NOT_FOUND; 3],
                    Guid::default(),
                    "",
                    UNTOUCHED,
                ),
                (results, guid, string.as_str(), id),
            );
        } else {
            r.equal(&format!("{name}: results"), [SUCCESS; 3], results);
            let ok = guid != Guid::default();
            r.check(&format!("{name}: GUID"), ok, "not zero", own_guid);
            let end = format!("{{{own_guid:?}}}");
            let ok = string.to_uppercase().ends_with(&end.to_uppercase());
            let expected = format!("ends with {end}");
            r.check(&format!("{name}: text"), ok, &expected, &string);
            let ok = id < self.devices || id == u32::MAX;
            let expected = format!("below {} or 4294967295", self.devices);
            r.check(&format!("{name}: wave id"), ok, &expected, id);
        }
        let has_device = results[2] == SUCCESS;
        json!({
            "devices": self.devices,
            "results": results,
            "guid": format!("{own_guid:?}"),
            "text": string,
            "wave_id": has_device.then_some(id),
            "name": has_device.then(|| wave_name(self.output, id)).flatten(),
        })
    }
}

fn small_answers(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let (session, nobody) = (game.session(), null_mut());
    unsafe {
        let color = |session| (api.get_hmd_color_desc)(session).color_space;
        r.equal("colour space", COLOR_SPACE_RIFT_CV1, color(session));
        r.equal(
            "colour space: NULL session",
            COLOR_SPACE_RIFT_CV1,
            color(nobody),
        );
        let set = |session, color_space| {
            (api.set_client_color_desc)(session, &HmdColorDesc { color_space })
        };
        for color_space in 0..=8 {
            let name = format!("set colour space {color_space}");
            r.equal(&name, SUCCESS, set(session, color_space));
        }
        for color_space in [-1, 9] {
            let name = format!("set colour space {color_space}");
            r.equal(&name, ERROR_INVALID_PARAMETER, set(session, color_space));
        }
        r.equal(
            "set colour space: NULL session",
            ERROR_INVALID_SESSION,
            set(nobody, 1),
        );
        let result = (api.set_client_color_desc)(session, null());
        r.equal("set colour space: NULL", ERROR_INVALID_PARAMETER, result);
        r.equal(
            "the headset's colour space stays",
            COLOR_SPACE_RIFT_CV1,
            color(session),
        );

        let result = (api.get_external_cameras)(nobody, null_mut(), null_mut());
        r.equal("cameras: NULL count", ERROR_INVALID_PARAMETER, result);
        let mut count = 5;
        let result = (api.get_external_cameras)(nobody, null_mut(), &mut count);
        r.equal("cameras: NULL session", ERROR_INVALID_SESSION, result);
        let mut count = 5;
        let result = (api.get_external_cameras)(session, null_mut(), &mut count);
        let expected = (ERROR_NO_EXTERNAL_CAMERA_INFO, 0);
        r.equal("cameras", expected, (result, count));

        let camera =
            |session, name: *const c_char| (api.set_external_camera)(session, name, null(), null());
        let long = c"12345678901234567890123456789012";
        let short = c"1234567890123456789012345678901";
        r.equal(
            "camera: NULL session",
            ERROR_INVALID_SESSION,
            camera(nobody, short.as_ptr()),
        );
        r.equal(
            "camera: NULL name",
            ERROR_INVALID_PARAMETER,
            camera(session, null()),
        );
        r.equal(
            "camera: name of 32 bytes",
            ERROR_EXTERNAL_CAMERA_NAME_WRONG_SIZE,
            camera(session, long.as_ptr()),
        );
        if r.allows("camera: name of 31 bytes") {
            r.equal(
                "camera: name of 31 bytes",
                ERROR_UNSUPPORTED,
                camera(session, short.as_ptr()),
            );
        }

        (api.clear_should_recenter)(session);
        let (result, status) = game.status();
        r.equal(
            "ShouldRecenter after ovr_ClearShouldRecenterFlag",
            (SUCCESS, 0),
            (result, status.should_recenter),
        );
        if r.allows("the calls that tell Meta about the game") {
            r.equal(
                "ovr_IdentifyClient, ovr_ReportClientInfo, ovr_ReportCompilerInfo",
                [SUCCESS; 3],
                [
                    (api.identify_client)(c"EngineName: OxiVR".as_ptr()),
                    (api.report_client_info)(0, 0, 0, 0, 0, 0),
                    (api.report_compiler_info)(0),
                ],
            );
        }
        // What the original wants to get here is not known.
        if r.allows("ovr_Lookup and ovr_QueryDistortion") {
            r.equal(
                "ovr_Lookup, ovr_QueryDistortion",
                [ERROR_UNSUPPORTED; 2],
                [api.lookup, api.query_distortion].map(|call| call(null_mut(), 0, null_mut())),
            );
        }

        let hybrid: [(&str, FnHybridFunction); 7] = [
            ("ovr_InitDesktopWindow", api.init_desktop_window),
            ("ovr_ShowDesktopWindow", api.show_desktop_window),
            ("ovr_HideDesktopWindow", api.hide_desktop_window),
            ("ovr_ShowKeyboard", api.show_keyboard),
            ("ovr_ShowAvatarHands", api.show_avatar_hands),
            ("ovr_EnableHybridRaycast", api.enable_hybrid_raycast),
            ("ovr_GetHybridInputFocus", api.get_hybrid_input_focus),
        ];
        for (name, function) in hybrid {
            r.equal(name, ERROR_SERVICE_ERROR, function(session));
        }
        let hands: [(&str, FnHandFunction); 4] = [
            ("ovr_GetCurrentHandInputState", api.get_hand_input_state),
            ("ovr_GetHandPose", api.get_hand_pose),
            ("ovr_GetHandSkeleton", api.get_hand_skeleton),
            ("ovr_GetHandMesh", api.get_hand_mesh),
        ];
        // Over Link the original supports them, and what it does with the NULL output is not known.
        if r.allows("the hand functions with a NULL output") {
            for (name, function) in hands {
                r.equal(name, ERROR_UNSUPPORTED, function(session, 0, null_mut()));
            }
        }
    }
    Ok(())
}
