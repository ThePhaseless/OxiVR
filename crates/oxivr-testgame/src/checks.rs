//! The automatic suites. Each check names the LibOVR rule it proves.

use std::ffi::{CStr, CString, c_char, c_void};
use std::io::Write;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Barrier, Mutex, OnceLock, PoisonError, mpsc};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use oxivr_core::abi::*;
use serde_json::json;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_SRV_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_DEPTH_STENCIL_VIEW_DESC, D3D11_DSV_DIMENSION_TEXTURE2D, D3D11_SHADER_RESOURCE_VIEW_DESC,
    D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_TEX2D_SRV, ID3D11Buffer, ID3D11Texture2D,
};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R32_FLOAT,
};
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_FLAGS, LoadLibraryA, LoadLibraryExA, LoadLibraryExW, LoadLibraryW,
};
use windows::Win32::System::Threading::{OpenEventW, SYNCHRONIZATION_SYNCHRONIZE, Sleep};
use windows::core::{HSTRING, Interface, PCSTR, w};

use crate::d3d11::{self, at, texture_desc};
use crate::graphics::{GREEN, Shape, Texture, ovr_luid, own};
use crate::libovr::{
    Api, Chain, Eyes, FILE_NAME, Game, Layer, Library, color, detect, guid, plain,
};
use crate::math::{compose, invert};
use crate::options::{Graphics, Options, Suite};
use crate::report::{self, Report};
use crate::{answers, controls, loss, picture, room, space, stencil};

/// `Err` ends a group of checks early and counts as a failure.
pub type Outcome = Result<(), String>;

/// A group of checks; it makes and ends its own sessions for the given minor version.
pub type Check = fn(&'static Api, u32, &mut Report) -> Outcome;

const SMALL: Sizei = Sizei { w: 256, h: 256 };

/// The Win32 function. `std::thread::sleep` has its own high-resolution timer, so it would hide a
/// missing `timeBeginPeriod(1)`.
pub fn sleep_ms(milliseconds: u32) {
    unsafe { Sleep(milliseconds) }
}

/// The groups of the suite `core` in the order in which they run.
pub fn groups(graphics: Graphics) -> Vec<(&'static str, Check)> {
    let checks: [(&str, Check); 19] = [
        ("init", init),
        ("log callback", log_callback),
        ("errors", errors),
        ("headset", headset),
        ("trackers", trackers),
        ("render description", render_description),
        ("sizes", sizes),
        ("status", status),
        ("destroy", destroy_with_live_textures),
        ("textures", textures),
        ("second device", second_device),
        ("another API", another_api),
        ("buffer access", buffer_access),
        ("layers", layers),
        ("stencil", stencil::check),
        ("device poses", device_poses),
        ("frames", frames),
        ("statistics", statistics),
        ("time", time),
    ];
    checks
        .into_iter()
        .chain(answers::GROUPS)
        .chain(controls::GROUPS)
        .chain(space::GROUPS)
        .chain(graphics.checks().iter().copied())
        .collect()
}

pub fn run(suite: Suite, options: &Options, library: &Library, report: &mut Report) {
    let (api, minor) = (library.api, options.minor);
    let limit = Duration::from_secs(options.seconds);
    let mut group = |name, outcome: &mut dyn FnMut(&mut Report) -> Outcome| {
        report.group = name;
        if let Err(text) = outcome(report) {
            report.check("runs to its end", false, "no error", text);
        }
    };
    match suite {
        Suite::Load => group("load", &mut |r| load(library, r)),
        Suite::Core => {
            for (name, check) in groups(api.graphics) {
                if options.group.as_deref().is_none_or(|only| only == name) {
                    group(name, &mut |r| check(api, minor, r));
                }
            }
        }
        Suite::Picture => {
            for (name, check) in picture::GROUPS {
                group(name, &mut |r| check(api, minor, r));
            }
        }
        Suite::Room => group("room", &mut |r| room::check(api, minor, limit, r)),
        Suite::StaleIndex => group("stale-index", &mut |r| stale_index(api, minor, r)),
        Suite::VisibleGated => {
            group("visible-gated", &mut |r| {
                visible_gated(api, minor, limit, r)
            });
        }
        Suite::AlwaysSending => {
            group("always-sending", &mut |r| {
                always_sending(api, minor, limit, r)
            });
        }
        Suite::NoHeadset => group("no-headset", &mut |r| no_headset(api, minor, r)),
        Suite::Follow => group("follow", &mut |r| {
            let report_file = options.report.as_deref().ok_or("no report file")?;
            follow(api, minor, limit, report_file, r)
        }),
        Suite::Vibrate => group("vibrate", &mut |r| controls::vibrate(api, minor, limit, r)),
        Suite::DisplayLost => {
            group("display-lost", &mut |r| {
                loss::display_lost(api, minor, limit, r)
            });
        }
        Suite::SessionLost => group("session-lost", &mut |r| loss::session_lost(api, minor, r)),
        Suite::RuntimeGone => group("runtime-gone", &mut |r| loss::runtime_gone(api, minor, r)),
        Suite::RuntimeGoneShutdown => {
            group("runtime-gone-shutdown", &mut |r| {
                loss::runtime_gone_shutdown(api, minor, r)
            });
        }
    }
}

// Suite `load`: the swap, without an OpenXR runtime

fn load(library: &Library, r: &mut Report) -> Outcome {
    // First, like a game that looks for a headset before it does anything else. The later calls
    // also prove that the handle of the call before could be closed.
    let connected = DetectResult {
        service_running: 1,
        hmd_connected: 1,
    };
    for timeout in [0, 100, 0] {
        let name = format!("detection compiled into the game, {timeout} ms");
        r.equal(&name, connected, detect(timeout));
    }
    let unknown = w!("OxiVRNoSuchEvent");
    let unknown = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, unknown) };
    let ok = unknown.is_err();
    r.check("another event is not there", ok, "an error", unknown);

    let api = library.api;
    let names = include_str!("../../../docs/eksporty-libovr.txt");
    // `libovr::open` has already found every name of this list.
    r.equal("number of functions", 129, names.lines().count());

    let wide = HSTRING::from(library.asked.as_path());
    // A folder outside the ANSI code page is garbled here. The swap looks only at the file name.
    let bytes = CString::new(library.asked.to_string_lossy().as_bytes())
        .map_err(|e| format!("path of the library: {e}"))?;
    let ansi = PCSTR(bytes.as_ptr().cast());
    let none = LOAD_LIBRARY_FLAGS(0);
    let same = |r: &mut Report, name: &str, got: windows::core::Result<HMODULE>| {
        let ok = got.as_ref().is_ok_and(|&module| module == library.module);
        r.check(name, ok, &format!("Ok({:?})", library.module), &got);
        if let Ok(module) = got {
            let _ = unsafe { FreeLibrary(module) };
        }
    };
    unsafe {
        same(r, "LoadLibraryW", LoadLibraryW(&wide));
        same(r, "LoadLibraryA", LoadLibraryA(ansi));
        same(r, "LoadLibraryExW", LoadLibraryExW(&wide, None, none));
        same(r, "LoadLibraryExA", LoadLibraryExA(ansi, None, none));

        let other = LoadLibraryW(w!("dxgi.dll"));
        let ok = other.as_ref().is_ok_and(|&module| module != library.module);
        r.check(
            "another library is not swapped",
            ok,
            "another module",
            &other,
        );
        let similar = library
            .asked
            .with_file_name(FILE_NAME.replace("64_1", "64_2"));
        let similar = LoadLibraryW(&HSTRING::from(similar.as_path()));
        let ok = similar
            .as_ref()
            .is_ok_and(|&module| module == library.module);
        r.check(
            "a similar name is not swapped",
            !ok,
            "not our module",
            &similar,
        );

        let version = (api.get_version_string)();
        r.check("version string", !version.is_null(), "not NULL", version);
        create_without_session(api, ERROR_NOT_INITIALIZED, r);
        r.equal(
            "NULL parameters",
            ERROR_LIB_VERSION,
            (api.initialize)(null()),
        );
    }
    Ok(())
}

/// `ovr_Create` that must fail: the code, and both outputs are zero.
pub fn create_without_session(api: &Api, expected: OvrResult, r: &mut Report) {
    let mut session: Session = std::ptr::dangling_mut::<u64>().cast();
    let mut luid = GraphicsLuid { bytes: [7; 8] };
    let result = unsafe { (api.create)(&mut session, &mut luid) };
    r.equal("ovr_Create", expected, result);
    r.equal("ovr_Create sets the session to NULL", null_mut(), session);
    r.equal("ovr_Create sets the LUID to 0", [0; 8], luid.bytes);
}

// Suite `core`

fn init(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let version = INIT_REQUEST_VERSION;
    let other = other_minor(minor);
    let init = |flags, minor| api.initialize_with(flags, minor);
    let unknown = (SUCCESS, "<unknown>".to_owned());
    r.equal("last error before any start", unknown, api.last_error());
    r.equal("no RequestVersion", ERROR_LIB_VERSION, init(0, minor));
    let (code, text) = api.last_error();
    let ok = code == ERROR_LIB_VERSION && !text.is_empty();
    let expected = "-3002 and a text";
    r.check("last error of a failed start", ok, expected, (code, text));
    r.equal("minor 211", ERROR_LIB_VERSION, init(version, 211));
    r.equal("first call", SUCCESS, init(version, minor));
    r.equal("same minor again", SUCCESS, init(version, minor));
    let again = unsafe { (api.initialize)(null()) };
    r.equal("NULL parameters when initialised", SUCCESS, again);
    r.equal(
        "another minor",
        ERROR_REINITIALIZATION,
        init(version, other),
    );
    // Nothing looks at the flags or the limit any more.
    r.equal(
        "no RequestVersion when initialised",
        SUCCESS,
        init(0, minor),
    );
    r.equal(
        "minor 211 when initialised",
        ERROR_REINITIALIZATION,
        init(version, 211),
    );
    unsafe { (api.shutdown)() };
    let ended = (SUCCESS, "ovr_Initialize".to_owned());
    r.equal("last error after the end", ended, api.last_error());
    // One shutdown ends any number of successful calls.
    create_without_session(api, ERROR_NOT_INITIALIZED, r);
    two_starts(api, [minor, other], r)
}

/// An SDK version that is not this one.
fn other_minor(minor: u32) -> u32 {
    if minor == 64 { 63 } else { 64 }
}

/// Some games start the library only to ask a few questions, and later once more to play.
fn two_starts(api: &'static Api, [first, second]: [u32; 2], r: &mut Report) -> Outcome {
    take_lines();
    let game = Game::start_with(api, &noting(INIT_FOCUS_AWARE, first, note, 1))?;
    let mut speaker = Guid::default();
    let found = unsafe { (api.get_audio_out_guid)(&mut speaker) };
    r.check(
        "first start: sound device",
        [SUCCESS, ERROR_AUDIO_DEVICE_NOT_FOUND].contains(&found),
        "0 or -2001",
        found,
    );
    r.equal("first start: headset", HMD_CV1, game.hmd.hmd_type);
    drop(game);
    check_user_data(r, "first start", &take_lines(), 1);

    let game = Game::start_with(api, &noting(INIT_MIXED_RENDERING, second, note, 2))?;
    let chain = game.chain(&color(SMALL))?;
    r.equal(
        "second start: a frame",
        Ok(SUCCESS),
        show_chain(&game, &chain),
    );
    r.equal("second start: stencil", SUCCESS, stencil_code(&game));
    drop(chain);
    drop(game);
    check_user_data(r, "second start", &take_lines(), 2);
    Ok(())
}

/// The code of a question for the size of a stencil.
pub fn stencil_code(game: &Game) -> OvrResult {
    let desc = FovStencilDesc {
        stencil_type: STENCIL_VISIBLE_AREA,
        flags: 0,
        eye: 0,
        fov: game.hmd.default_eye_fov[0],
        rotation: Quatf::IDENTITY,
    };
    let mut mesh = StencilMeshBuffer::default();
    unsafe { (game.api.get_fov_stencil)(game.session(), &desc, &mut mesh) }
}

/// One call of a log callback.
#[derive(Clone, Debug)]
struct Line {
    /// Tells which start gave the callback. A plain number, so a wrong one does no harm.
    user_data: usize,
    thread: ThreadId,
    level: i32,
    text: String,
}

static LINES: Mutex<Vec<Line>> = Mutex::new(Vec::new());

/// All lines since the last call of this function.
fn take_lines() -> Vec<Line> {
    std::mem::take(&mut *LINES.lock().unwrap_or_else(PoisonError::into_inner))
}

unsafe extern "C" fn note(user_data: usize, level: i32, text: *const c_char) {
    let text = if text.is_null() {
        "NULL".into()
    } else {
        unsafe { CStr::from_ptr(text) }.to_string_lossy()
    };
    let line = Line {
        user_data,
        thread: std::thread::current().id(),
        level,
        text: text.into_owned(),
    };
    LINES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(line);
}

/// The library for [`note_and_ask`], which gets nothing but a number.
static ASKED: OnceLock<&'static Api> = OnceLock::new();

unsafe extern "C" fn note_and_ask(user_data: usize, level: i32, text: *const c_char) {
    unsafe { note(user_data, level, text) };
    if let Some(api) = ASKED.get() {
        unsafe { (api.get_hmd_desc)(null_mut()) };
    }
}

/// The parameters of a start with a log callback.
fn noting(flags: u32, minor: u32, callback: LogCallback, user_data: usize) -> InitParams {
    InitParams {
        flags: INIT_REQUEST_VERSION | flags,
        requested_minor: minor,
        log_callback: Some(callback),
        user_data,
        ..Default::default()
    }
}

/// The lines for the report. The measuring mode writes them down, and the log of Meta's library may
/// name files and devices of this PC, so there the texts are empty.
fn shown(r: &Report, lines: &[Line]) -> Vec<Line> {
    let mut lines = lines.to_vec();
    if r.gentle {
        lines.iter_mut().for_each(|line| line.text.clear());
    }
    lines
}

fn check_user_data(r: &mut Report, name: &str, lines: &[Line], user_data: usize) {
    r.check(
        &format!("{name}: its callback gets all lines"),
        !lines.is_empty() && lines.iter().all(|line| line.user_data == user_data),
        &format!("some lines, all with user data {user_data}"),
        shown(r, lines),
    );
}

fn log_callback(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    const TRACE: &CStr = c"OxiVR test game trace";
    // Makes an error and returns its text.
    let fail = || unsafe {
        (api.get_session_status)(null_mut(), &mut SessionStatus::default());
        api.last_error().1
    };

    take_lines();
    let game = Game::start_with(api, &noting(0, minor, note, 11))?;
    let error = fail();
    unsafe { (api.trace_message)(LOG_ERROR, TRACE.as_ptr()) };
    drop(game);
    // The end of the library has waited for the last line.
    let lines = take_lines();
    check_user_data(r, "a whole run", &lines, 11);
    let here = std::thread::current().id();
    let mut threads: Vec<_> = lines.iter().map(|line| line.thread).collect();
    threads.dedup();
    let ok = matches!(threads[..], [thread] if thread != here);
    let expected = format!("one thread that is not {here:?}");
    r.check("thread of the calls", ok, &expected, threads);
    let bad = |wrong: fn(&Line) -> bool| -> Vec<_> {
        lines.iter().filter(|line| wrong(line)).cloned().collect()
    };
    let levels = bad(|line| !(LOG_DEBUG..=LOG_ERROR).contains(&line.level));
    r.check("levels", levels.is_empty(), "0, 1 or 2", shown(r, &levels));
    let ends = bad(|line| line.text.ends_with(['\n', '\r']));
    r.check(
        "end of the texts",
        ends.is_empty(),
        "no line break",
        shown(r, &ends),
    );
    let ok = lines
        .iter()
        .any(|line| line.level == LOG_ERROR && line.text.contains(&error));
    let expected = format!("a line of level 2 with {error:?}");
    r.check("an error of the API", ok, &expected, shown(r, &lines));
    let trace = lines
        .iter()
        .any(|line| line.text.contains(&*TRACE.to_string_lossy()));
    r.equal("the text of ovr_TraceMessage arrives", false, trace);

    let game = Game::start(api, minor)?;
    fail();
    drop(game);
    let late = take_lines();
    let name = "lines after ovr_Shutdown and in a start without a callback";
    r.check(name, late.is_empty(), "none", shown(r, &late));

    // The second one fails in the same way, and its callback must hear of it too.
    for user_data in [12, 13] {
        let params = noting(0, 211, note, user_data);
        let result = unsafe { (api.initialize)(&params) };
        let lines = take_lines();
        let name = format!("failed start {}", user_data - 11);
        r.equal(&name, ERROR_LIB_VERSION, result);
        check_user_data(r, &name, &lines, user_data);
        let ok = lines.iter().any(|line| line.level == LOG_ERROR);
        let name = format!("{name}: its error comes before the call returns");
        r.check(&name, ok, "a line of level 2", shown(r, &lines));
    }

    if !r.allows("a callback that calls LibOVR") {
        return Ok(());
    }
    ASKED.get_or_init(|| api);
    let game = Game::start_with(api, &noting(0, minor, note_and_ask, 14))?;
    // Its callback may run while the library already ends.
    fail();
    drop(game);
    check_user_data(r, "a callback that calls LibOVR", &take_lines(), 14);
    Ok(())
}

fn errors(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let no_session = null_mut();
    unsafe {
        let both = (api.get_session_status)(no_session, null_mut());
        r.equal("NULL status, NULL session", ERROR_INVALID_PARAMETER, both);
        let mut status = SessionStatus {
            visible: 1,
            ..Default::default()
        };
        let result = (api.get_session_status)(no_session, &mut status);
        r.equal("NULL session", ERROR_INVALID_SESSION, result);
        r.equal("NULL session zeroes the status", 0, status.visible);

        r.equal("a good call", SUCCESS, game.status().0);
        let after = api.last_error().0;
        r.equal(
            "last error stays after a success",
            ERROR_INVALID_SESSION,
            after,
        );
        let elsewhere = std::thread::scope(|scope| {
            let thread = scope.spawn(|| {
                (api.get_session_status)(null_mut(), null_mut());
                api.last_error().0
            });
            thread.join().map_err(|_| "a thread panicked")
        })?;
        r.equal(
            "last error of another thread",
            ERROR_INVALID_PARAMETER,
            elsewhere,
        );
        let here = api.last_error().0;
        r.equal("last error of this thread", ERROR_INVALID_SESSION, here);

        // Over Link the original supports it, and what it does with the NULL output is not known.
        if r.allows("function without support") {
            let result = (api.get_hand_pose)(game.session(), 0, null_mut());
            r.equal("function without support", ERROR_UNSUPPORTED, result);
            let (code, text) = api.last_error();
            let ok = code == ERROR_UNSUPPORTED && text.contains("ovr_GetHandPose");
            r.check("its error text", ok, "-1009 and the function's name", text);
        }

        let trace = |length: usize| {
            let text = CString::new(vec![b'x'; length]).unwrap_or_default();
            (api.trace_message)(LOG_INFO, text.as_ptr())
        };
        r.equal("trace message of 1023 bytes", 1023, trace(1023));
        r.equal("trace message of 1024 bytes", -1, trace(1024));
        let odd = (api.trace_message)(7, c"level 7".as_ptr());
        r.equal("trace message of level 7", 7, odd);
        r.equal(
            "NULL trace message",
            -1,
            (api.trace_message)(LOG_INFO, null()),
        );

        let supported = |session, extension| {
            let mut value = -1;
            let result = (api.is_extension_supported)(session, extension, &mut value);
            (result, value)
        };
        let octilinear = supported(game.session(), EXTENSION_OCTILINEAR);
        r.equal("extension 0 is supported", (SUCCESS, 1), octilinear);
        let no_output = (api.is_extension_supported)(no_session, 1, null_mut());
        r.equal("extension: NULL output", ERROR_INVALID_PARAMETER, no_output);
        r.equal(
            "extension: NULL session",
            ERROR_INVALID_SESSION,
            supported(no_session, 1).0,
        );
        r.equal(
            "extension 1",
            ERROR_INVALID_PARAMETER,
            supported(game.session(), 1).0,
        );
        let enable = |session, extension| (api.enable_extension)(session, extension);
        r.equal(
            "enable extension 0",
            SUCCESS,
            enable(game.session(), EXTENSION_OCTILINEAR),
        );
        r.equal(
            "enable extension: NULL session",
            ERROR_INVALID_SESSION,
            enable(no_session, 1),
        );
        r.equal(
            "enable extension 1",
            ERROR_INVALID_PARAMETER,
            enable(game.session(), 1),
        );
    }

    create_without_session(api, ERROR_SERVICE_ERROR, r);
    std::thread::scope(|scope| {
        let thread = scope.spawn(|| create_without_session(api, ERROR_SERVICE_ERROR, r));
        thread.join().map_err(|_| "a thread panicked")
    })?;
    let result = game.status().0;
    r.equal("the first session after ovr_Create again", SUCCESS, result);

    std::mem::forget(game.chain(&color(SMALL))?);
    game.destroy();
    r.equal(
        "last error of ovr_Destroy with a living texture",
        ERROR_LEAKING_RESOURCES,
        api.last_error().0,
    );
    Ok(())
}

fn headset(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let result = api.initialize_with(INIT_REQUEST_VERSION, minor);
    api.ok("ovr_Initialize", result)?;
    let before = unsafe { (api.get_hmd_desc)(null_mut()) };
    // `Game::start` also proves that a device of the graphics API can be made on the named adapter.
    // Its `ovr_Initialize` is a second one, which changes nothing.
    let game = Game::start(api, minor)?;
    let hmd = &game.hmd;
    r.check(
        "description before the first session",
        before == *hmd,
        "the same as in the session",
        before,
    );
    let name = String::from_utf8_lossy(&hmd.product_name);
    r.equal("name", "Oculus Rift CV1", name.trim_end_matches('\0'));
    r.equal("type", HMD_CV1, hmd.hmd_type);
    let [left, right] = hmd.default_eye_fov;
    let mirrored = FovPort {
        left: left.right,
        right: left.left,
        ..left
    };
    r.equal("FOV is mirrored", mirrored, right);
    let positive = [left.up, left.down, left.left, left.right];
    let ok = positive.iter().all(|&tan| tan > 0.0 && tan.is_finite());
    r.check("FOV is not empty", ok, "positive numbers", left);
    r.equal("largest FOV", hmd.default_eye_fov, hmd.max_eye_fov);
    r.equal(
        "tracking caps",
        (0x70, 0x70),
        (hmd.available_tracking_caps, hmd.default_tracking_caps),
    );
    let size = hmd.resolution;
    r.check("resolution", size.w > 0 && size.h > 0, "not empty", size);
    r.check(
        "refresh rate",
        hmd.refresh_rate > 0.0,
        "positive",
        hmd.refresh_rate,
    );
    let same = unsafe { (api.get_hmd_desc)(null_mut()) };
    r.check(
        "NULL session gives the live session's headset",
        same == *hmd,
        "the same description",
        same,
    );
    let luid = game.gpu.luid();
    let luid = (luid.LowPart, luid.HighPart);
    r.check("adapter LUID", luid != (0, 0), "not zero", luid);
    let detected = unsafe { (api.detect)(0) };
    r.equal("detect: service", 1, detected.service_running);
    r.equal("detect: headset", 1, detected.hmd_connected);
    for (eye, fov) in hmd.default_eye_fov.into_iter().enumerate() {
        let desc = unsafe { (api.get_render_desc)(game.session(), eye as i32, fov) };
        r.equal(
            &format!("old render description keeps the FOV, eye {eye}"),
            fov,
            desc.fov,
        );
    }
    samples(&game, r)
}

/// Data that a driver outside the process compares with the runtime. Leaves the default origin.
fn samples(game: &Game, r: &mut Report) -> Outcome {
    let luid = game.gpu.luid();
    r.set(
        "adapter",
        json!({
            "name": game.gpu.adapter_name(),
            "luid": { "low": luid.LowPart, "high": luid.HighPart },
        }),
    );
    let head = |origin| {
        game.api
            .ok("ovr_SetTrackingOriginType", game.set_origin(origin))?;
        Ok::<_, String>(report::vector(game.tracking(0.0).head.pose.position))
    };
    let floor_level = head(TRACKING_ORIGIN_FLOOR_LEVEL)?;
    let eye_level = head(TRACKING_ORIGIN_EYE_LEVEL)?;
    r.sample(
        "head",
        json!({ "eye_level": eye_level, "floor_level": floor_level }),
    );
    let eyes = [0, 1].map(|eye| {
        let desc = game.render_desc(eye);
        let Recti { pos, size } = desc.viewport;
        json!({
            "fov": report::fov(game.hmd.default_eye_fov[eye]),
            "viewport": { "x": pos.x, "y": pos.y, "w": size.w, "h": size.h },
            "pixels_per_tan": [desc.pixels_per_tan.x, desc.pixels_per_tan.y],
            "pose": report::pose(desc.hmd_to_eye_pose),
        })
    });
    r.sample("eyes", json!(eyes));
    r.sample("refresh_rate", json!(game.hmd.refresh_rate));
    Ok(())
}

fn trackers(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let session = game.session();
    unsafe {
        r.equal("count", 3, (api.get_tracker_count)(session));
        let expected = TrackerDesc {
            h_fov: 1.7453293,
            v_fov: 1.2217306,
            near: 0.4,
            far: 2.5,
        };
        r.equal(
            "description 0",
            expected,
            (api.get_tracker_desc)(session, 0),
        );
        let none = TrackerDesc::default();
        r.equal("description 4", none, (api.get_tracker_desc)(session, 4));
        // Position x and z, then orientation y and w: turned by 45, -45 and 135 degrees.
        let poses = [
            [-1.0, -1.0, 0.382683, 0.923880],
            [1.0, -1.0, -0.382683, 0.923880],
            [-1.0, 1.0, 0.923880, 0.382683],
        ];
        for (index, [x, z, qy, qw]) in poses.into_iter().enumerate() {
            let tracker = (api.get_tracker_pose)(session, index as u32);
            r.equal(
                &format!("flags {index}"),
                TRACKER_CONNECTED | TRACKER_POSE_TRACKED,
                tracker.flags,
            );
            let expected = [x, 0.0, z, 0.0, qy, 0.0, qw];
            let (p, q) = (tracker.pose.position, tracker.pose.orientation);
            let actual: [f32; 7] = [p.x, p.y, p.z, q.x, q.y, q.z, q.w];
            let ok = expected
                .iter()
                .zip(actual)
                .all(|(e, a)| (e - a).abs() < 1e-4);
            r.check(
                &format!("pose {index}"),
                ok,
                &format!("{expected:?}"),
                actual,
            );
            r.equal(
                &format!("leveled pose {index}"),
                tracker.pose,
                tracker.leveled_pose,
            );
        }

        let caps =
            TRACKING_CAP_ORIENTATION | TRACKING_CAP_MAG_YAW_CORRECTION | TRACKING_CAP_POSITION;
        let result = (api.configure_tracking)(session, caps, 0);
        r.equal("ovr_ConfigureTracking", SUCCESS, result);
        r.equal(
            "ovr_GetTrackingCaps",
            caps,
            (api.get_tracking_caps)(session),
        );

        let origin = || (api.get_tracking_origin_type)(session);
        r.equal("first origin", TRACKING_ORIGIN_EYE_LEVEL, origin());
        r.equal(
            "floor level",
            SUCCESS,
            game.set_origin(TRACKING_ORIGIN_FLOOR_LEVEL),
        );
        r.equal("origin type 2", ERROR_INVALID_PARAMETER, game.set_origin(2));
        r.equal(
            "the old origin stays",
            TRACKING_ORIGIN_FLOOR_LEVEL,
            origin(),
        );

        (api.set_enabled_caps)(session, 0xFFFF);
        r.equal("enabled caps", 0x3400, (api.get_enabled_caps)(session));
        let calibrated = game.tracking(0.0).calibrated_origin;
        r.equal("calibrated origin", Posef::IDENTITY, calibrated);
    }
    sensors(&game, r)
}

/// The sensors stand still in the room, whatever the origin is. Leaves another origin.
fn sensors(game: &Game, r: &mut Report) -> Outcome {
    let api = game.api;
    // The head and the sensors, all in one kind of origin.
    let look = |origin| -> Result<(Posef, [Posef; 3]), String> {
        api.ok("ovr_SetTrackingOriginType", game.set_origin(origin))?;
        let pose = |i| unsafe { (api.get_tracker_pose)(game.session(), i).pose };
        Ok((game.tracking(0.0).head.pose, [0, 1, 2].map(pose)))
    };
    let (eye_head, eye_level) = look(TRACKING_ORIGIN_EYE_LEVEL)?;
    let (floor_head, floor_level) = look(TRACKING_ORIGIN_FLOOR_LEVEL)?;
    r.sample(
        "sensors",
        json!({
            "eye_level": eye_level.map(report::pose),
            "floor_level": floor_level.map(report::pose),
        }),
    );
    let height = floor_head.position.y - eye_head.position.y;
    for (i, (low, high)) in eye_level.into_iter().zip(floor_level).enumerate() {
        let actual = high.position.y - low.position.y;
        r.check(
            &format!("sensor {i} is higher in the floor origin"),
            (actual - height).abs() < 0.02,
            &format!("{height} within 0.02, like the head"),
            actual,
        );
    }

    let recentered = unsafe { (api.recenter)(game.session()) };
    api.ok("ovr_RecenterTrackingOrigin", recentered)?;
    let (head, after) = look(TRACKING_ORIGIN_FLOOR_LEVEL)?;
    for (i, (before, after)) in floor_level.into_iter().zip(after).enumerate() {
        let before = compose(invert(floor_head), before);
        let after = compose(invert(head), after);
        // The player may move a little between the calls, and a sensor is up to 2.5 m away.
        let apart = compose(invert(before), after);
        let (p, q) = (apart.position, apart.orientation);
        let ok = p.x.hypot(p.y).hypot(p.z) < 0.05 && q.x.hypot(q.y).hypot(q.z) < 0.02;
        r.check(
            &format!("sensor {i} seen from the head after ovr_RecenterTrackingOrigin"),
            ok,
            &format!("{before:?}"),
            after,
        );
    }
    Ok(())
}

fn render_description(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let session = game.session();
    let fov = game.hmd.default_eye_fov;
    type Description = (i32, Recti, Vector2f);
    let new = |eye: i32| -> Description {
        let desc = unsafe { (api.get_render_desc2)(session, eye, fov[usize::from(eye != 0)]) };
        (desc.eye, desc.viewport, desc.pixels_per_tan)
    };
    let old = |eye: i32| -> Description {
        let desc = unsafe { (api.get_render_desc)(session, eye, fov[usize::from(eye != 0)]) };
        (desc.eye, desc.viewport, desc.pixels_per_tan)
    };
    let both: [(&str, &dyn Fn(i32) -> Description); 2] =
        [("ovr_GetRenderDesc2", &new), ("ovr_GetRenderDesc", &old)];
    for (name, describe) in both {
        let ((eye0, left, density), (eye1, right, density1)) = (describe(0), describe(1));
        r.equal(&format!("{name}: eye numbers"), (0, 1), (eye0, eye1));
        let ok = [left, right].iter().all(|v| v.size.w > 0 && v.size.h > 0);
        r.check(
            &format!("{name}: viewports"),
            ok,
            "not empty",
            (left, right),
        );
        r.equal(
            &format!("{name}: left starts at"),
            Vector2i::default(),
            left.pos,
        );
        let beside = Vector2i {
            x: left.size.w,
            y: 0,
        };
        r.equal(&format!("{name}: right starts at"), beside, right.pos);
        let ok = density.x > 0.0 && density.y > 0.0 && density == density1;
        let expected = "positive and equal for both eyes";
        r.check(
            &format!("{name}: pixels per tangent"),
            ok,
            expected,
            (density, density1),
        );
        // Any number except 0 means the right eye, and the number comes back.
        r.equal(&format!("{name}: eye 7"), (7, right, density1), describe(7));

        for (eye, fov) in fov.into_iter().enumerate() {
            let size = unsafe { (api.get_fov_texture_size)(session, eye as i32, fov, 1.0) };
            let w = (density.x * (fov.left + fov.right)).ceil() as i32;
            let h = (density.y * (fov.up + fov.down)).ceil() as i32;
            let ok = (size.w - w).abs() <= 1 && (size.h - h).abs() <= 1;
            let name = format!("{name}: texture size of eye {eye} fits");
            r.check(&name, ok, &format!("{w} x {h} within 1"), size);
        }
    }
    unsafe {
        let desc = (api.get_render_desc2)(null_mut(), 1, fov[1]);
        r.equal(
            "ovr_GetRenderDesc2: NULL session",
            EyeRenderDesc::default(),
            desc,
        );
        let desc = (api.get_render_desc)(null_mut(), 1, fov[1]);
        r.equal(
            "ovr_GetRenderDesc: NULL session",
            EyeRenderDescOld::default(),
            desc,
        );
        let size = (api.get_fov_texture_size)(null_mut(), 0, fov[0], 1.0);
        r.equal("texture size: NULL session", Sizei::default(), size);
    }
    Ok(())
}

/// Memory behind a struct that the library must not touch.
const GUARD: u8 = 0xAA;

/// Both sides of every threshold at which the SDK version changes an answer. It starts each version
/// itself, so one run for each graphics API is enough.
fn sizes(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    if minor != 64 {
        r.left_out("every version");
        return Ok(());
    }
    for minor in [
        3, 6, 7, 8, 9, 10, 11, 13, 14, 16, 17, 20, 21, 24, 25, 36, 37, 42, 43, 52, 53, 64,
    ] {
        let game = Game::start(api, minor)?;
        let expected = match minor {
            0..17 => 6,
            17..21 => 8,
            _ => 9,
        };
        let mut status = [GUARD; 32];
        let result =
            unsafe { (api.get_session_status)(game.session(), status.as_mut_ptr().cast()) };
        r.equal(&format!("status, minor {minor}"), SUCCESS, result);
        // Every field is 0 or 1, so a byte that was written is no guard byte.
        let written = status.iter().filter(|&&b| b != GUARD).count();
        let ok = written == expected && status[expected..].iter().all(|&b| b == GUARD);
        let name = format!("status size, minor {minor}");
        r.check(&name, ok, &expected.to_string(), written);

        let expected = match minor {
            0..7 => 0x34,
            7..11 => 0x54,
            _ => 0x78,
        };
        // Aligned like the struct.
        let mut input = [u64::from_ne_bytes([GUARD; 8]); 17];
        let touch = CONTROLLER_TOUCH as i32;
        let result =
            unsafe { (api.get_input_state)(game.session(), touch, input.as_mut_ptr().cast()) };
        r.equal(&format!("input, minor {minor}"), SUCCESS, result);
        // Behind the time all bytes are 0 or part of the type, because there is no focus yet.
        let bytes: Vec<u8> = input.iter().flat_map(|word| word.to_ne_bytes()).collect();
        let written = 8 + bytes[8..].iter().filter(|&&b| b != GUARD).count();
        let ok = written == expected && bytes[expected..].iter().all(|&b| b == GUARD);
        let name = format!("input size, minor {minor}");
        r.check(&name, ok, &expected.to_string(), written);

        let stats = Stats::read(&game);
        r.equal(&format!("statistics, minor {minor}"), SUCCESS, stats.result);
        r.check(
            &format!("statistics size, minor {minor}"),
            stats.exact_size,
            &format!("{} bytes", stats_size(minor)),
            stats,
        );
        version(&game, r)?;
    }
    Ok(())
}

/// What else depends on the SDK version in the original, or must not depend on it here.
fn version(game: &Game, r: &mut Report) -> Outcome {
    let (api, session, minor) = (game.api, game.session(), game.minor);
    let name = |what: &str| format!("{what}, minor {minor}");
    let product = String::from_utf8_lossy(&game.hmd.product_name);
    r.equal(
        &name("headset"),
        ("Oculus Rift CV1", HMD_CV1),
        (product.trim_end_matches('\0'), game.hmd.hmd_type),
    );
    let count = unsafe { (api.get_tracker_count)(session) };
    r.equal(&name("sensors"), 3, count);
    let haptics = unsafe { (api.get_haptics_desc)(session, CONTROLLER_LTOUCH as i32) };
    r.equal(
        &name("vibration samples per second"),
        320,
        haptics.sample_rate_hz,
    );
    let mut points = -1;
    let result = unsafe {
        (api.get_boundary_geometry)(session, BOUNDARY_PLAY_AREA, null_mut(), &mut points)
    };
    r.check(
        &name("boundary points"),
        result >= 0 && (0..=256).contains(&points),
        "a success and at most 256",
        (result, points),
    );

    let chain = game.chain(&color(SMALL))?;
    r.equal(&name("eye layer"), Ok(SUCCESS), show_chain(game, &chain));
    let index = game.begin_next()?;
    let cylinder = Layer::new(minor, LAYER_CYLINDER, cylinder_body(&chain));
    let expected = cylinder_result(minor);
    r.equal(&name("cylinder"), expected, game.end(index, &[&cylinder]));
    if expected < 0 {
        let result = game.end(index, &[&chain.layer()]);
        r.equal(&name("the same frame ends"), SUCCESS, result);
    }
    let result = api.initialize_with(INIT_REQUEST_VERSION, other_minor(minor));
    r.equal(&name("another version"), ERROR_REINITIALIZATION, result);
    Ok(())
}

fn cylinder_body(chain: &Chain) -> CylinderBody {
    CylinderBody {
        color: chain.handle(),
        viewport: chain.body().viewport[0],
        pose: Posef::IDENTITY,
        radius: 1.0,
        angle: 1.0,
        aspect: 1.0,
    }
}

/// The original does not know the short header with this type.
fn cylinder_result(minor: u32) -> OvrResult {
    if minor < 25 {
        ERROR_INVALID_PARAMETER
    } else {
        SUCCESS
    }
}

fn stats_size(minor: u32) -> usize {
    match minor {
        0..11 => 292,
        11..14 => 376,
        _ => 380,
    }
}

/// `ovr_GetPerfStats`, read with the layout of the requested SDK version.
#[derive(Debug)]
pub struct Stats {
    pub result: OvrResult,
    count: i32,
    dropped: u8,
    scale: f32,
    app_frames: [i32; 5],
    /// All bytes of the version's struct were written, and none behind it.
    exact_size: bool,
}

impl Stats {
    pub fn read(game: &Game) -> Self {
        // Aligned like the struct.
        let mut memory = [u32::from_ne_bytes([GUARD; 4]); 128];
        let result =
            unsafe { (game.api.get_perf_stats)(game.session(), memory.as_mut_ptr().cast()) };
        let guard = u32::from_ne_bytes([GUARD; 4]);
        let end = stats_size(game.minor) / 4;
        // SDKs before 1.11 have 56-byte frames, later ones 72 bytes.
        let frame = if game.minor < 11 { 14 } else { 18 };
        Self {
            result,
            count: memory[5 * frame] as i32,
            dropped: memory[5 * frame + 1].to_ne_bytes()[0],
            scale: f32::from_bits(memory[5 * frame + 2]),
            app_frames: std::array::from_fn(|i| memory[i * frame + 1] as i32),
            exact_size: memory[end - 1] != guard && memory[end..].iter().all(|&w| w == guard),
        }
    }

    fn is_sane(&self) -> bool {
        self.result == SUCCESS && (0..=5).contains(&self.count) && self.exact_size
    }
}

/// `IsVisible` over time: the first value and every change.
#[derive(Debug, Default)]
struct Visibility(Vec<(f64, Bool)>);

impl Visibility {
    fn note(&mut self, time: f64, visible: Bool) {
        if self.0.last().is_none_or(|&(_, last)| last != visible) {
            self.0.push((time, visible));
        }
    }

    fn sample(&self, r: &mut Report) {
        let list: Vec<_> = self
            .0
            .iter()
            .map(|(time, visible)| json!({ "time": time, "visible": visible }))
            .collect();
        r.sample("visible_changes", json!(list));
    }
}

#[derive(Debug, Default)]
struct Watched {
    visibility: Visibility,
    not_present: bool,
    errors: Vec<OvrResult>,
}

/// Calls `ovr_GetSessionStatus` in a loop until `stop`; sets `quit` when the game should leave.
fn watch_status(game: &Game, stop: &AtomicBool, quit: &AtomicBool) -> Watched {
    let mut seen = Watched::default();
    loop {
        // Not faster, because a runtime under test may log every call.
        for _ in 0..10 {
            let (result, status) = game.status();
            if result < 0 {
                seen.errors.push(result);
                return seen;
            }
            seen.visibility.note(game.api.now(), status.visible);
            seen.not_present |= status.present == 0;
            if status.should_quit != 0 {
                quit.store(true, Ordering::SeqCst);
            }
        }
        if stop.load(Ordering::SeqCst) {
            return seen;
        }
        sleep_ms(1);
    }
}

fn status(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let (_, first) = game.status();
    r.equal("visible before the first frame", 1, first.visible);
    r.equal("present before the first frame", 1, first.present);
    status_during_wait(&game, r)?;

    // Another thread reads the status while the session changes to the game's device. If it takes
    // an event away from the library's own state, the picture never starts.
    for cycle in 0..20 {
        game.destroy();
        game.recreate()?;
        let (stop, quit) = (AtomicBool::new(false), AtomicBool::new(false));
        let (started, seen) = std::thread::scope(|scope| {
            let watcher = scope.spawn(|| watch_status(&game, &stop, &quit));
            let started = start_picture(&game);
            stop.store(true, Ordering::SeqCst);
            (started, watcher.join())
        });
        let seen = seen.map_err(|_| "the status thread panicked")?;
        let shown = started?;
        r.equal(&format!("picture starts, cycle {cycle}"), true, shown);
        let ok = matches!(seen.visibility.0[..], [(_, 1)])
            && !seen.not_present
            && seen.errors.is_empty();
        let expected = "visible and present all the time";
        r.check(&format!("status, cycle {cycle}"), ok, expected, seen);
    }
    sample_start(&game, r)
}

/// How the status of a new session changes until the player sees it.
fn sample_start(game: &Game, r: &mut Report) -> Outcome {
    game.destroy();
    game.recreate()?;
    let begin = game.api.now();
    let since = || game.api.now() - begin;
    let mut changes = Vec::new();
    let mut last = None;
    let mut note = |status: &SessionStatus| {
        if last.replace(*status) != Some(*status) {
            changes.push(json!({
                "time": since(),
                "visible": status.visible,
                "present": status.present,
                "mounted": status.mounted,
                "input_focus": status.input_focus,
                "overlay_present": status.overlay_present,
            }));
        }
    };
    note(&game.status().1);
    let _first = game.chain(&color(SMALL))?;
    let first_texture = since();
    let mut first_frame = None;
    let eyes = Eyes::new(game)?;
    send_frames(game, &eyes, 90, |status| {
        first_frame.get_or_insert_with(since);
        note(status);
    })?;
    r.sample(
        "start",
        json!({ "first_texture": first_texture, "first_frame": first_frame, "status": changes }),
    );
    Ok(())
}

/// Sends at least 10 frames. True when the session then has the focus or lies under an overlay;
/// both mean that the player sees the game.
pub fn start_picture(game: &Game) -> Result<bool, String> {
    send_frames(game, &Eyes::new(game)?, 10, |_| ())
}

/// [`start_picture`] with another smallest number of frames. `observe` gets the status after each.
pub fn send_frames(
    game: &Game,
    eyes: &Eyes,
    least: usize,
    mut observe: impl FnMut(&SessionStatus),
) -> Result<bool, String> {
    let begin = Instant::now();
    for sent in 1.. {
        eyes.draw()?;
        let result = game.frame(&[&eyes.layer([Posef::IDENTITY; 2])])?;
        game.api.ok("ovr_EndFrame", result)?;
        let (_, status) = game.status();
        observe(&status);
        // SDKs before 1.17 have neither field.
        let shown = game.minor < 17 || status.input_focus != 0 || status.overlay_present != 0;
        if sent >= least && shown {
            return Ok(true);
        }
        if begin.elapsed() > Duration::from_secs(10) {
            break;
        }
    }
    Ok(false)
}

/// The status call must not wait for a thread that is blocked in `ovr_WaitToBeginFrame`.
fn status_during_wait(game: &Game, r: &mut Report) -> Outcome {
    let api = game.api;
    let _chain = game.chain(&color(SMALL))?;
    api.ok("ovr_WaitToBeginFrame", game.wait(1))?;
    let (waited, called) = std::thread::scope(|scope| {
        // The second wait blocks until frame 1 has begun, and that happens after the calls.
        let caller = scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(50));
            let begin = Instant::now();
            let good = (0..100).filter(|_| game.status().0 == SUCCESS).count();
            let time = begin.elapsed();
            (good, time, game.begin(1))
        });
        let waited = game.wait(2);
        (waited, caller.join())
    });
    let (good, time, begun) = called.map_err(|_| "the status thread panicked")?;
    r.equal(
        "results during a blocked wait",
        (100, SUCCESS, SUCCESS),
        (good, begun, waited),
    );
    let ok = time < Duration::from_secs(5);
    r.check(
        "time of 100 calls during a blocked wait",
        ok,
        "below 5 s",
        time,
    );
    api.ok("ovr_EndFrame", game.end(1, &[]))
}

fn destroy_with_live_textures(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let show = |game: &Game| -> Outcome {
        let eyes = Eyes::new(game)?;
        eyes.draw()?;
        let result = game.frame(&[&eyes.layer([Posef::IDENTITY; 2])])?;
        api.ok("ovr_EndFrame", result)
    };
    let mut game = Game::start(api, minor)?;
    for shutdown in [false, true] {
        let name = if shutdown {
            "ovr_Shutdown"
        } else {
            "ovr_Destroy"
        };
        let eyes = Eyes::new(&game)?;
        let depth = game.chain(&plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, SMALL))?;
        eyes.draw()?;
        let result = game.frame(&[&eyes.layer([Posef::IDENTITY; 2])])?;
        api.ok("ovr_EndFrame", result)?;
        eyes.draw()?;
        let (session, old) = (game.session(), eyes.chains[0].handle());
        // The game never destroys these.
        std::mem::forget((eyes, depth));

        if shutdown {
            game.shutdown();
        } else {
            game.destroy();
        }
        if r.allows(&format!("a destroyed texture after {name}")) {
            unsafe { (api.destroy_chain)(session, old) };
        }
        if shutdown {
            // First, because dropping a game shuts the library down.
            drop(game);
            game = Game::start(api, minor)?;
        } else {
            game.recreate()?;
        }
        let shown = show(&game);
        r.equal(
            &format!("a frame after {name} with live textures"),
            Ok(()),
            shown,
        );
    }
    Ok(())
}

/// Paints, commits and shows one texture. Returns the result of `ovr_EndFrame`.
fn show_chain(game: &Game, chain: &Chain) -> Result<OvrResult, String> {
    chain.paint(GREEN, None)?;
    game.frame(&[&chain.layer()])
}

fn textures(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    first_two_chains(&game, r)?;
    replace_last_chain(&game, r)?;

    let formats = [
        (FORMAT_R8G8B8A8_UNORM_SRGB, "R8G8B8A8_UNORM_SRGB"),
        (FORMAT_R8G8B8A8_UNORM, "R8G8B8A8_UNORM"),
        (FORMAT_B8G8R8A8_UNORM_SRGB, "B8G8R8A8_UNORM_SRGB"),
        (FORMAT_R16G16B16A16_FLOAT, "R16G16B16A16_FLOAT"),
    ];
    for (format, name) in formats {
        let desc = plain(format, TEXTURE_BIND_RENDER_TARGET, SMALL);
        if game.refused(r, name, &desc) {
            continue;
        }
        let shown = game
            .chain(&desc)
            .and_then(|chain| show_chain(&game, &chain));
        r.equal(name, Ok(SUCCESS), shown);
    }

    let base = color(SMALL);
    let mips = game.chain(&TextureSwapChainDesc { mips: 0, ..base })?;
    // `None` in an API that cannot report it.
    let shape = |chain: &Chain| -> Result<Option<Shape>, String> {
        Ok(game.gpu.shape(&chain.texture(-1)?, &chain.desc))
    };
    if let Some(shape) = shape(&mips)? {
        // 256, 128, ... 1
        r.equal("mips 0 give all levels", 9, shape.mips);
    }
    r.equal("frame with mips", Ok(SUCCESS), show_chain(&game, &mips));

    let array = TextureSwapChainDesc {
        array_size: 2,
        ..base
    };
    let array = game.chain(&array)?;
    if let Some(shape) = shape(&array)? {
        r.equal("array of 2", 2, shape.slices);
    }
    r.equal(
        "frame with an array",
        Ok(SUCCESS),
        show_chain(&game, &array),
    );

    let samples = TextureSwapChainDesc { samples: 4, ..base };
    let samples = game.chain(&samples)?;
    if let Some(shape) = shape(&samples)? {
        r.equal("4 samples", 4, shape.samples);
    }
    r.equal(
        "frame with 4 samples",
        Ok(SUCCESS),
        show_chain(&game, &samples),
    );

    let typeless = TextureSwapChainDesc {
        misc_flags: TEXTURE_MISC_DX_TYPELESS,
        ..base
    };
    if !game.refused(r, "DX_Typeless", &typeless) {
        let chain = game.chain(&typeless)?;
        if let Texture::D3D11(texture) = chain.texture(-1)? {
            let format = texture_desc(&texture).Format;
            r.equal("DX_Typeless", DXGI_FORMAT_R8G8B8A8_TYPELESS, format);
        }
        r.equal(
            "frame with DX_Typeless",
            Ok(SUCCESS),
            show_chain(&game, &chain),
        );
    }

    let d3d11 = own::<d3d11::Gpu>(game.gpu.as_ref());
    let depth = game.chain(&plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, SMALL))?;
    if let Some(gpu) = d3d11 {
        let texture = depth.texture(-1)?;
        let views = d3d11::texture(&texture).and_then(|texture| depth_views(gpu, texture));
        r.equal("depth and shader view", Ok(()), views);
    }
    refused_textures(&game, r);
    static_image(&game, r)?;

    let ring = game.chain(&base)?;
    if let Some(gpu) = d3d11 {
        // It must also work on a texture that nothing has touched yet.
        let texture = ring.texture(-1)?;
        let view = d3d11::texture(&texture).and_then(|texture| gpu.target_view(texture));
        r.equal("view with a NULL description", Ok(()), view.map(|_| ()));
    }
    let mut order = Vec::new();
    let begin = Instant::now();
    for _ in 0..4 {
        order.push(ring.current_index()?);
        // Also the check that commits without a frame between them do not block.
        api.ok("ovr_CommitTextureSwapChain", ring.commit())?;
    }
    r.equal("current index after each commit", vec![0, 1, 2, 0], order);
    let time = begin.elapsed();
    let ok = time < Duration::from_secs(1);
    r.check("4 commits without a frame", ok, "below 1 s", time);
    r.equal("frame after them", Ok(SUCCESS), show_chain(&game, &ring));

    if let Some(gpu) = d3d11 {
        let desc = TEXTURE_BIND_RENDER_TARGET | TEXTURE_BIND_UNORDERED_ACCESS;
        let chain = game.chain(&plain(FORMAT_R8G8B8A8_UNORM, desc, SMALL))?;
        let texture = chain.texture(-1)?;
        let mut view = None;
        let made = unsafe {
            gpu.device
                .CreateUnorderedAccessView(d3d11::texture(&texture)?, None, Some(&mut view))
        };
        r.equal(
            "unordered access view with a NULL description",
            Ok(()),
            made.map_err(at("CreateUnorderedAccessView")),
        );
        leftovers(&game, gpu, r)?;
    }
    Ok(())
}

/// Textures that are gone, whether shown or refused, hold nothing on the game's device. The caller
/// has other textures, so the session stays and really shows the frames.
fn leftovers(game: &Game, gpu: &d3d11::Gpu, r: &mut Report) -> Outcome {
    const ROUNDS: usize = 12;
    let mirror = MirrorTextureDesc {
        format: FORMAT_R8G8B8A8_UNORM_SRGB,
        width: SMALL.w,
        height: SMALL.h,
        ..Default::default()
    };
    let refused = TextureSwapChainDesc {
        mips: 10,
        ..color(SMALL)
    };
    let mut counts = Vec::new();
    for _ in 0..ROUNDS {
        let shown = game.chain(&color(SMALL))?;
        let depth = game.chain(&plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, SMALL))?;
        let mirror = game.mirror(&mirror, true)?;
        if game.try_chain(game.gpu.as_ref(), &refused).is_ok() {
            return Err("10 mips of 256 x 256 are not refused".into());
        }
        game.api.ok("ovr_EndFrame", show_chain(game, &shown)?)?;
        drop((shown, depth, mirror));
        // Direct3D 11 destroys objects late.
        unsafe {
            gpu.context.ClearState();
            gpu.context.Flush();
        }
        counts.push(picture::references((&gpu.device).into()));
    }
    // The first round may make things that stay.
    let rounds = ROUNDS - 2;
    r.check(
        "references to the device after each round of textures",
        (counts[ROUNDS - 1] as usize) < counts[1] as usize + rounds,
        &format!("less than {rounds} more from the second to the last"),
        counts,
    );
    Ok(())
}

/// Descriptions that must fail, each with the code of the original.
fn refused_textures(game: &Game, r: &mut Report) {
    let base = color(SMALL);
    let depth = plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, SMALL);
    let both = TEXTURE_BIND_RENDER_TARGET | TEXTURE_BIND_DEPTH_STENCIL;
    let width = |width| TextureSwapChainDesc { width, ..base };
    let height = |height| TextureSwapChainDesc { height, ..base };
    let samples = |samples| TextureSwapChainDesc { samples, ..base };
    let mips = |mips| TextureSwapChainDesc { mips, ..base };
    let array = |array_size| TextureSwapChainDesc { array_size, ..base };
    let bind = |desc, bind_flags| TextureSwapChainDesc { bind_flags, ..desc };
    let protected = TextureSwapChainDesc {
        misc_flags: TEXTURE_MISC_PROTECTED_CONTENT,
        ..base
    };
    // OpenGL rewrites the bind flags of depth formats, so these two rows are good there.
    let unless_gl = |code| (game.api.graphics != Graphics::OpenGl).then_some(code);
    // Sizes and counts with -3000 pass the library; CreateTexture2D refuses them.
    for (name, expected, desc) in [
        ("width 0", Some(ERROR_INVALID_PARAMETER), width(0)),
        ("height 0", Some(ERROR_INVALID_PARAMETER), height(0)),
        ("width -1", Some(ERROR_INITIALIZE), width(-1)),
        ("height -1", Some(ERROR_INITIALIZE), height(-1)),
        ("0 samples", Some(ERROR_INITIALIZE), samples(0)),
        ("-1 samples", Some(ERROR_INITIALIZE), samples(-1)),
        ("9 samples", Some(ERROR_INVALID_PARAMETER), samples(9)),
        ("-1 mips", Some(ERROR_INITIALIZE), mips(-1)),
        ("10 mips of 256 x 256", Some(ERROR_INITIALIZE), mips(10)),
        ("array of 0", Some(ERROR_INVALID_PARAMETER), array(0)),
        ("array of -1", Some(ERROR_INVALID_PARAMETER), array(-1)),
        ("array of 2049", Some(ERROR_INVALID_PARAMETER), array(2049)),
        (
            "protected content",
            Some(ERROR_CONTENT_PROTECTION_NOT_AVAILABLE),
            protected,
        ),
        (
            "colour format as render target and depth",
            Some(ERROR_INITIALIZE),
            bind(base, both),
        ),
        (
            "depth format as render target and depth",
            unless_gl(ERROR_INVALID_PARAMETER),
            bind(depth, both),
        ),
        (
            "depth format without the depth flag",
            unless_gl(ERROR_INITIALIZE),
            bind(depth, 0),
        ),
    ] {
        let refused = game.try_chain(game.gpu.as_ref(), &desc).err();
        r.equal(name, expected, refused);
    }
}

/// A static image has one texture, and no commit is possible after a frame has used it.
fn static_image(game: &Game, r: &mut Report) -> Outcome {
    let image = game.chain(&TextureSwapChainDesc {
        static_image: 1,
        ..color(SMALL)
    })?;
    image.paint(GREEN, None)?;
    r.equal("static image: index", Ok(0), image.current_index());
    r.equal(
        "static image: second commit before a frame",
        SUCCESS,
        image.commit(),
    );
    // The library drops frames until the runtime's session runs, and those do not use the image.
    let begin = Instant::now();
    let after = loop {
        let result = game.frame(&[&image.layer()])?;
        game.api.ok("ovr_EndFrame", result)?;
        let result = image.commit();
        if result != SUCCESS || begin.elapsed() > Duration::from_secs(10) {
            break result;
        }
    };
    r.equal(
        "static image: commit after a frame",
        ERROR_TEXTURE_SWAP_CHAIN_FULL,
        after,
    );
    r.equal(
        "static image: a frame after the refused commit",
        Ok(SUCCESS),
        game.frame(&[&image.layer()]),
    );
    Ok(())
}

/// All textures live on one device. When none is left, the next one may bring another device.
fn second_device(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let mut game = Game::start(api, minor)?;
    let Some(mut other) = game.gpu.second()? else {
        return Ok(());
    };
    let desc = color(SMALL);

    let chain = game.chain(&desc)?;
    r.equal(
        "refused while a texture lives",
        Some(ERROR_INVALID_PARAMETER),
        game.try_chain(other.as_ref(), &desc).err(),
    );
    r.equal(
        "the first device still works",
        Ok(SUCCESS),
        show_chain(&game, &chain),
    );
    drop(chain);
    r.equal(
        "wait and begin without a texture",
        (ERROR_NOT_INITIALIZED, ERROR_NOT_INITIALIZED),
        (game.wait(2), game.begin(2)),
    );

    std::mem::swap(&mut game.gpu, &mut other);
    game.gpu.attach(api, game.session())?;
    let chain = game.chain(&desc)?;
    r.equal(
        "a frame from the second device",
        Ok(SUCCESS),
        show_chain(&game, &chain),
    );
    r.equal("its picture starts", Ok(true), start_picture(&game));
    r.equal(
        "then the first device is refused",
        Some(ERROR_INVALID_PARAMETER),
        game.try_chain(other.as_ref(), &desc).err(),
    );
    Ok(())
}

/// All textures belong to one graphics API too. When none is left, the next one may bring another.
fn another_api(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let mut game = Game::start(api, minor)?;
    let (session, desc) = (game.session(), color(SMALL));
    let other = match api.graphics {
        Graphics::D3D11 => Graphics::D3D12,
        _ => Graphics::D3D11,
    };
    let mut other = other.open(api, session, ovr_luid(game.gpu.luid()))?;

    let chain = game.chain(&desc)?;
    r.equal(
        "refused while a texture lives",
        Some(ERROR_INVALID_PARAMETER),
        game.try_chain(other.as_ref(), &desc).err(),
    );
    let handle = chain.handle();
    let from_dx = || unsafe {
        let iid = guid(&ID3D11Texture2D::IID);
        (api.get_chain_buffer)(session, handle, 0, iid, &mut null_mut())
    };
    let from_gl = || unsafe { (api.get_chain_buffer_gl)(session, handle, 0, &mut 0) };
    let from_vk = || unsafe { (api.get_chain_buffer_vk)(session, handle, 0, &mut 0) };
    let calls: [(&str, &dyn Fn() -> OvrResult); 3] =
        [("DX", &from_dx), ("GL", &from_gl), ("Vk", &from_vk)];
    for (suffix, call) in calls {
        let name = format!("its texture from ovr_GetTextureSwapChainBuffer{suffix}");
        if suffix != api.graphics.suffix() && r.allows(&name) {
            r.equal(&name, ERROR_INVALID_PARAMETER, call());
        }
    }
    r.equal(
        "the first API still works",
        Ok(SUCCESS),
        show_chain(&game, &chain),
    );
    drop(chain);

    for name in ["a frame from the other API", "then one from the first API"] {
        std::mem::swap(&mut game.gpu, &mut other);
        game.gpu.attach(api, session)?;
        let chain = game.chain(&desc)?;
        r.equal(name, Ok(SUCCESS), show_chain(&game, &chain));
    }
    Ok(())
}

/// The first texture changes the session to the game's device; here two threads ask for it.
fn first_two_chains(game: &Game, r: &mut Report) -> Outcome {
    let barrier = Barrier::new(2);
    let make = || {
        barrier.wait();
        game.chain(&color(SMALL))
    };
    let (one, two) = std::thread::scope(|scope| {
        let other = scope.spawn(|| {
            let entered = game.gpu.enter_thread();
            // Also after an error, because the first thread waits here.
            let chain = make();
            entered?;
            game.gpu.leave_thread()?;
            chain
        });
        (make(), other.join())
    });
    let two = two.map_err(|_| "a thread panicked")?;
    let results = [one.as_ref().err(), two.as_ref().err()];
    r.equal("first two textures on two threads", [None; 2], results);
    for chain in [one?, two?] {
        r.equal(
            "frame with each of them",
            Ok(SUCCESS),
            show_chain(game, &chain),
        );
    }
    Ok(())
}

/// Without a texture the library lets go of the game's device; here another thread already makes
/// the next texture on it.
fn replace_last_chain(game: &Game, r: &mut Report) -> Outcome {
    for _ in 0..10 {
        let old = game.chain(&color(SMALL))?;
        // It also submits everything, so the other thread does not use the queue of the game.
        game.api.ok("ovr_EndFrame", show_chain(game, &old)?)?;
        let barrier = Barrier::new(2);
        let (new, ended) = std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                let entered = game.gpu.enter_thread();
                // Also after an error, because the first thread waits here.
                barrier.wait();
                drop(old);
                entered?;
                game.gpu.leave_thread()
            });
            barrier.wait();
            (game.chain(&color(SMALL)), other.join())
        });
        ended.map_err(|_| "a thread panicked")??;
        if let Err(error) = new {
            r.equal("new texture while the last one goes", Ok(()), Err(error));
            return Ok(());
        }
    }
    r.equal(
        "new texture while the last one goes",
        Ok(()),
        Ok::<_, String>(()),
    );
    Ok(())
}

/// A depth texture without `DX_Typeless`: both views name their format.
fn depth_views(gpu: &d3d11::Gpu, texture: &ID3D11Texture2D) -> Outcome {
    let depth = D3D11_DEPTH_STENCIL_VIEW_DESC {
        Format: DXGI_FORMAT_D32_FLOAT,
        ViewDimension: D3D11_DSV_DIMENSION_TEXTURE2D,
        ..Default::default()
    };
    let shader = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_FLOAT,
        ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
            },
        },
    };
    let (mut depth_view, mut shader_view) = (None, None);
    unsafe {
        gpu.device
            .CreateDepthStencilView(texture, Some(&depth), Some(&mut depth_view))
            .map_err(at("CreateDepthStencilView"))?;
        gpu.device
            .CreateShaderResourceView(texture, Some(&shader), Some(&mut shader_view))
            .map_err(at("CreateShaderResourceView"))
    }
}

fn buffer_access(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    // The result, and whether the output is something else than NULL or 0.
    const INVALID: (OvrResult, bool) = (ERROR_INVALID_PARAMETER, false);
    let game = Game::start(api, minor)?;
    let (session, nobody) = (game.session(), null_mut());
    let chain = game.chain(&color(SMALL))?;
    let good = chain.handle();

    for commits in 0..=3 {
        let same = chain.texture(-1)? == chain.texture(chain.current_index()?)?;
        let name = format!("index -1 is the current texture after {commits} commits");
        r.equal(&name, true, same);
        api.ok("ovr_CommitTextureSwapChain", chain.commit())?;
    }
    let mut length = 0;
    let result = unsafe { (api.get_chain_length)(session, good, &mut length) };
    r.equal("length", (SUCCESS, 3), (result, length));
    let textures = [chain.texture(0)?, chain.texture(1)?, chain.texture(2)?];
    let is_new = |&i: &usize| !textures[..i].contains(&textures[i]);
    r.equal("different textures", 3, (0..3).filter(is_new).count());

    // For calls that must fail: the output holds something else before.
    let from_dx = |session, chain, index, iid| {
        let mut output: *mut c_void = std::ptr::dangling_mut::<u64>().cast();
        let result = unsafe { (api.get_chain_buffer)(session, chain, index, iid, &mut output) };
        (result, !output.is_null())
    };
    let iid = match &textures[0] {
        Texture::D3D11(_) => Some(guid(&ID3D11Texture2D::IID)),
        Texture::D3D12(_) => Some(guid(&ID3D12Resource::IID)),
        Texture::OpenGl(_) | Texture::Vulkan(_) => None,
    };
    let buffer = |session, chain, index| match iid {
        Some(iid) => from_dx(session, chain, index, iid),
        None => {
            let (result, texture) = game.gpu.chain_buffer(api, session, chain, index);
            (result, texture.is_some())
        }
    };
    r.equal("index = length", INVALID, buffer(session, good, length));
    r.equal("index -2", INVALID, buffer(session, good, -2));
    if iid.is_some() {
        let wrong = guid(&ID3D11Buffer::IID);
        r.equal("wrong IID", INVALID, from_dx(session, good, 0, wrong));
    }
    r.equal("buffer: NULL chain", INVALID, buffer(nobody, null_mut(), 0));
    let no_session = (ERROR_INVALID_SESSION, false);
    r.equal("buffer: NULL session", no_session, buffer(nobody, good, 0));
    let no_output = unsafe {
        match (&textures[0], iid) {
            (Texture::OpenGl(_), _) => (api.get_chain_buffer_gl)(nobody, null_mut(), 0, null_mut()),
            (_, Some(iid)) => (api.get_chain_buffer)(nobody, null_mut(), 0, iid, null_mut()),
            _ => (api.get_chain_buffer_vk)(nobody, null_mut(), 0, null_mut()),
        }
    };
    r.equal("buffer: NULL output", ERROR_INVALID_PARAMETER, no_output);

    let mut desc = TextureSwapChainDesc::default();
    let result = unsafe { (api.get_chain_desc)(session, good, &mut desc) };
    r.equal("description", (SUCCESS, color(SMALL)), (result, desc));

    // The same checks for the three other questions about a chain.
    type Ask<'a> = &'a dyn Fn(Session, SwapChain, bool) -> OvrResult;
    let ask_length: Ask = &|session, chain, output| {
        let mut value = 0;
        let output = if output { &raw mut value } else { null_mut() };
        unsafe { (api.get_chain_length)(session, chain, output) }
    };
    let ask_index: Ask = &|session, chain, output| {
        let mut value = 0;
        let output = if output { &raw mut value } else { null_mut() };
        unsafe { (api.get_chain_index)(session, chain, output) }
    };
    let ask_desc: Ask = &|session, chain, output| {
        let mut value = TextureSwapChainDesc::default();
        let output = if output { &raw mut value } else { null_mut() };
        unsafe { (api.get_chain_desc)(session, chain, output) }
    };
    let questions = [
        ("length", ask_length),
        ("current index", ask_index),
        ("description", ask_desc),
    ];
    for (name, ask) in questions {
        let results = [
            ask(nobody, null_mut(), false),
            ask(nobody, null_mut(), true),
            ask(nobody, good, true),
        ];
        let expected = [
            ERROR_INVALID_PARAMETER,
            ERROR_INVALID_PARAMETER,
            ERROR_INVALID_SESSION,
        ];
        r.equal(
            &format!("{name}: NULL output, NULL chain, NULL session"),
            expected,
            results,
        );
    }

    if r.allows("every call with a destroyed chain") {
        let gone = game.chain(&color(SMALL))?;
        let old = gone.handle();
        drop(gone);
        r.equal("buffer: destroyed chain", INVALID, buffer(session, old, 0));
        for (name, ask) in questions {
            let name = format!("{name}: destroyed chain");
            r.equal(&name, ERROR_INVALID_PARAMETER, ask(session, old, true));
        }
        let commit = unsafe { (api.commit_chain)(session, old) };
        r.equal("commit: destroyed chain", ERROR_INVALID_PARAMETER, commit);
    }

    r.equal(
        "a normal frame after all errors",
        Ok(SUCCESS),
        show_chain(&game, &chain),
    );
    Ok(())
}

fn layers(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let chain = game.chain(&color(SMALL))?;
    chain.paint(GREEN, None)?;
    let empty = game.chain(&color(SMALL))?;
    let depth = game.chain(&plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, SMALL))?;
    api.ok("ovr_CommitTextureSwapChain", depth.commit())?;

    // Ends one frame with the layers. After an error the same frame must still end normally.
    let mut show_all = |name: &str, expected: OvrResult, layers: &[&Layer]| -> Outcome {
        let index = game.begin_next()?;
        r.equal(name, expected, game.end(index, layers));
        if expected < 0 {
            let name = format!("{name}, then the same frame ends");
            r.equal(&name, SUCCESS, game.end(index, &[&chain.layer()]));
        }
        Ok(())
    };
    let mut show = |name: &str, expected, layer: &Layer| show_all(name, expected, &[layer]);
    let body = chain.body();
    let eye_fov = |body| Layer::new(minor, LAYER_EYE_FOV, body);
    let eye_fov_depth = |left| {
        let body = EyeFovDepthBody {
            eye_fov: body,
            depth: [left, null_mut()],
            projection: Default::default(),
        };
        Layer::new(minor, LAYER_EYE_FOV_DEPTH, body)
    };
    show("one texture for both eyes", SUCCESS, &chain.layer())?;
    show(
        "texture without a commit",
        ERROR_TEXTURE_SWAP_CHAIN_INVALID,
        &empty.layer(),
    )?;
    let no_left = EyeFovBody {
        color: [null_mut(), chain.handle()],
        ..body
    };
    show(
        "no left texture",
        ERROR_INVALID_PARAMETER,
        &eye_fov(no_left),
    )?;
    let no_right = EyeFovBody {
        color: [chain.handle(), null_mut()],
        ..body
    };
    show(
        "no right texture uses the left one",
        SUCCESS,
        &eye_fov(no_right),
    )?;
    show(
        "depth layer without a depth texture",
        ERROR_INVALID_PARAMETER,
        &eye_fov_depth(null_mut()),
    )?;
    show("depth layer", SUCCESS, &eye_fov_depth(depth.handle()))?;
    let no_depth = game.chain(&plain(FORMAT_D32_FLOAT, TEXTURE_BIND_DEPTH_STENCIL, SMALL))?;
    show(
        "depth texture without a commit",
        ERROR_TEXTURE_SWAP_CHAIN_INVALID,
        &eye_fov_depth(no_depth.handle()),
    )?;
    // No viewport is an error; these two show nothing.
    let nothing = EyeFovBody {
        viewport: Default::default(),
        ..body
    };
    show("viewport 0 x 0", SUCCESS, &eye_fov(nothing))?;
    let mut outside = body;
    for viewport in &mut outside.viewport {
        viewport.pos = Vector2i { x: 1000, y: -1000 };
    }
    show("viewport outside the texture", SUCCESS, &eye_fov(outside))?;
    let no_pose = EyeFovBody {
        render_pose: Default::default(),
        ..body
    };
    show("render pose of zeros", SUCCESS, &eye_fov(no_pose))?;
    show("the frame after it", SUCCESS, &chain.layer())?;
    let unknown = Layer::new(minor, 4, body);
    show("layer type 4", ERROR_INVALID_PARAMETER, &unknown)?;

    let ahead = Posef {
        position: Vector3f {
            z: -1.0,
            ..Default::default()
        },
        ..Posef::IDENTITY
    };
    let quad = QuadBody {
        color: chain.handle(),
        viewport: body.viewport[0],
        pose: ahead,
        size: Vector2f { x: 1.0, y: 1.0 },
    };
    show("quad", SUCCESS, &Layer::new(minor, LAYER_QUAD, quad))?;
    let direct = DirectBody {
        color: body.color,
        viewport: body.viewport,
    };
    show(
        "layer type 6",
        SUCCESS,
        &Layer::new(minor, LAYER_DIRECT, direct),
    )?;

    let cylinder = cylinder_body(&chain);
    let layer = |body| Layer::new(minor, LAYER_CYLINDER, body);
    show("cylinder", cylinder_result(minor), &layer(cylinder))?;
    for bad in [0.0, -1.0, f32::NAN] {
        let (radius, angle, aspect) = (bad, bad, bad);
        for (name, body) in [
            ("radius", CylinderBody { radius, ..cylinder }),
            ("angle", CylinderBody { angle, ..cylinder }),
            ("aspect", CylinderBody { aspect, ..cylinder }),
        ] {
            let name = format!("cylinder with {name} {bad}");
            show(&name, ERROR_INVALID_PARAMETER, &layer(body))?;
        }
    }
    let angle = std::f32::consts::TAU;
    let full = layer(CylinderBody { angle, ..cylinder });
    show("cylinder with angle 2 pi", ERROR_INVALID_PARAMETER, &full)?;

    let faces = game.chain(&TextureSwapChainDesc {
        texture_type: TEXTURE_CUBE,
        array_size: 6,
        ..color(SMALL)
    })?;
    api.ok("ovr_CommitTextureSwapChain", faces.commit())?;
    let cube = CubeBody {
        orientation: Quatf::IDENTITY,
        color: faces.handle(),
    };
    let layer = || Layer::new(minor, LAYER_CUBE, cube);
    show("cube", SUCCESS, &layer())?;
    show(
        "cube with the bottom-left flag",
        ERROR_INVALID_PARAMETER,
        &layer().with_flags(LAYER_FLAG_BOTTOM_LEFT),
    )?;
    show_all(
        "a first layer without a commit wins over a bad second one",
        ERROR_TEXTURE_SWAP_CHAIN_INVALID,
        &[&empty.layer(), &unknown],
    )?;

    r.equal("no layers", Ok(SUCCESS), game.frame(&[]));
    let null_list =
        |index, count| unsafe { (api.end_frame)(game.session(), index, null(), null(), count) };
    let index = game.begin_next()?;
    r.equal("NULL list with count 0", SUCCESS, null_list(index, 0));
    if r.allows("NULL list with count 1") {
        let index = game.begin_next()?;
        r.equal(
            "NULL list with count 1",
            ERROR_INVALID_PARAMETER,
            null_list(index, 1),
        );
        let result = game.end(index, &[&chain.layer()]);
        r.equal(
            "NULL list with count 1, then the same frame ends",
            SUCCESS,
            result,
        );
    }

    drop((chain, empty, depth, no_depth, faces));
    drop(game);
    let old = Game::start(api, 20)?;
    let chain = old.chain(&color(SMALL))?;
    r.equal(
        "8-byte layer header, minor 20",
        Ok(SUCCESS),
        show_chain(&old, &chain),
    );
    Ok(())
}

fn device_poses(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    // Before everything else, because the library has no earlier pose to compare with yet.
    let first = game.tracking(0.0);
    let get = |types: &[i32]| {
        // Not the identity, so the test sees that the library fills every entry.
        let mut poses = [PoseStatef::default(); 8];
        let result = unsafe {
            let count = types.len() as i32;
            (api.get_device_poses)(
                game.session(),
                types.as_ptr(),
                count,
                0.0,
                poses.as_mut_ptr(),
            )
        };
        (result, poses)
    };
    let head = TRACKED_DEVICE_HMD;
    let is_near = |a: Posef, b: Posef| {
        let (p, q) = (a.position, b.position);
        (p.x - q.x).hypot(p.y - q.y).hypot(p.z - q.z) < 0.01
    };
    let has_head = |poses: &[PoseStatef; 8]| {
        let pose = poses[0].pose;
        let q = pose.orientation;
        let turn = q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w;
        is_near(pose, game.tracking(0.0).head.pose) && (turn - 1.0).abs() < 0.01
    };
    let [hand, other_hand] = first.hands;
    let types = [head, TRACKED_DEVICE_LTOUCH, TRACKED_DEVICE_RTOUCH];
    let (_, poses) = get(&types);
    for (call, states) in [
        ("ovr_GetTrackingState", [first.head, hand, other_hand]),
        ("ovr_GetDevicePoses", [poses[0], poses[1], poses[2]]),
    ] {
        let moves = states.map(|state| {
            [
                state.angular_velocity,
                state.linear_velocity,
                state.angular_acceleration,
                state.linear_acceleration,
            ]
        });
        let ok = moves
            .iter()
            .flatten()
            .all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite());
        let name = format!("velocities and accelerations of the first {call}");
        r.check(&name, ok, "finite", moves);
    }
    let same = "the head pose of ovr_GetTrackingState";

    // A little ahead, so that both calls get exactly this time.
    let time = api.now() + 0.1;
    let plain = game.tracking(time);
    // The struct is not public, so there is more room than it can need.
    let mut sensors = [0u64; 64];
    let data = sensors.as_mut_ptr().cast();
    let with_data =
        unsafe { (api.get_tracking_state_with_sensor_data)(game.session(), time, 0, data) };
    let states = |s: &TrackingState| [s.head, s.hands[0], s.hands[1]];
    let ok = (plain.status, plain.hand_status) == (with_data.status, with_data.hand_status)
        && states(&plain)
            .iter()
            .zip(&states(&with_data))
            .all(|(a, b)| a.time == b.time && is_near(a.pose, b.pose));
    r.check(
        "ovr_GetTrackingStateWithSensorData",
        ok,
        &format!("the answer of ovr_GetTrackingState, {plain:?}"),
        with_data,
    );

    // No texture exists yet.
    let (result, poses) = get(&[head]);
    r.equal("head before the first texture", SUCCESS, result);
    r.check("its pose", has_head(&poses), same, poses[0].pose);

    let types = [head];
    let no_output =
        unsafe { (api.get_device_poses)(game.session(), types.as_ptr(), 1, 0.0, null_mut()) };
    r.equal("NULL output", ERROR_INVALID_PARAMETER, no_output);
    r.equal("no device", ERROR_INVALID_PARAMETER, get(&[]).0);
    r.equal("8 devices", ERROR_INVALID_PARAMETER, get(&[head; 8]).0);

    let (result, poses) = get(&[head, TRACKED_DEVICE_OBJECT0]);
    r.equal("head and an object", SUCCESS_DEVICE_UNAVAILABLE, result);
    r.check(
        "head beside an object",
        has_head(&poses),
        same,
        poses[0].pose,
    );
    r.equal("pose of the object", Posef::IDENTITY, poses[1].pose);
    let (result, poses) = get(&[head, 0x8]);
    r.equal("head and an unknown type", ERROR_INVALID_PARAMETER, result);
    r.check(
        "head beside an unknown type",
        has_head(&poses),
        same,
        poses[0].pose,
    );
    Ok(())
}

fn frames(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    r.equal(
        "wait and begin before the first chain",
        (ERROR_NOT_INITIALIZED, ERROR_NOT_INITIALIZED),
        (game.wait(1), game.begin(1)),
    );
    let eyes = Eyes::new(&game)?;
    let layer = eyes.layer([Posef::IDENTITY; 2]);

    eyes.draw()?;
    let index = game.begin_next()?;
    r.equal("double begin", ERROR_INVALID_OPERATION, game.begin(index));
    let wrong = game.end(index + 1, &[&layer]);
    r.equal("end with a wrong index", ERROR_INVALID_OPERATION, wrong);
    r.equal(
        "then with the right one",
        SUCCESS,
        game.end(index, &[&layer]),
    );

    let index = index + 1;
    let (early, waited, begun) = std::thread::scope(|scope| {
        let beginner = scope.spawn(|| game.begin(index));
        std::thread::sleep(Duration::from_millis(100));
        let early = beginner.is_finished();
        (early, game.wait(index), beginner.join())
    });
    let begun = begun.map_err(|_| "the begin thread panicked")?;
    r.equal("begin before wait blocks", false, early);
    r.equal(
        "then wait and begin succeed",
        (SUCCESS, SUCCESS),
        (waited, begun),
    );
    api.ok("ovr_EndFrame", game.end(index, &[&layer]))?;

    let mut times = Vec::new();
    let indices: Vec<i64> = (index + 1..=index + 90).collect();
    let result = split_frames(&game, &eyes, &indices, || times.push(api.now()));
    r.equal("90 frames with wait on another thread", Ok(()), result);
    r.sample("frame_times", json!(times));
    drop(eyes);

    game.destroy();
    game.recreate()?;
    let eyes = Eyes::new(&game)?;
    let submitted = (1..=90).try_for_each(|index| {
        eyes.draw()?;
        let layer = eyes.layer([Posef::IDENTITY; 2]);
        api.ok("ovr_SubmitFrame2", game.submit2(index, &layer))
    });
    r.equal("90 frames with ovr_SubmitFrame2", Ok(()), submitted);
    let layer = eyes.layer([Posef::IDENTITY; 2]);
    let old =
        (91..=95).try_for_each(|index| api.ok("ovr_SubmitFrame", game.submit1(index, &layer)));
    r.equal("5 frames with ovr_SubmitFrame", Ok(()), old);
    drop(eyes);

    // The original frees the session under the waiting thread.
    if r.allows("destroy ends a blocked wait") {
        destroy_during_wait(&game, r)?;
    }
    Ok(())
}

/// Waits on one thread; begins, draws and ends on this one, which also calls `after_end`.
fn split_frames(game: &Game, eyes: &Eyes, indices: &[i64], mut after_end: impl FnMut()) -> Outcome {
    let api = game.api;
    std::thread::scope(|scope| {
        let waiter = scope.spawn(|| {
            indices
                .iter()
                .try_for_each(|&index| api.ok("ovr_WaitToBeginFrame", game.wait(index)))
        });
        let sent = indices.iter().try_for_each(|&index| {
            api.ok("ovr_BeginFrame", game.begin(index))?;
            eyes.draw()?;
            let result = game.end(index, &[&eyes.layer([Posef::IDENTITY; 2])]);
            after_end();
            api.ok("ovr_EndFrame", result)
        });
        waiter
            .join()
            .map_err(|_| "the wait thread panicked")?
            .and(sent)
    })
}

fn destroy_during_wait(game: &Game, r: &mut Report) -> Outcome {
    game.destroy();
    game.recreate()?;
    // The game leaves its texture alive as well.
    std::mem::forget(game.chain(&color(SMALL))?);
    game.api.ok("ovr_WaitToBeginFrame", game.wait(1))?;
    let waited = std::thread::scope(|scope| {
        // Frame 1 never begins, so this wait blocks.
        let waiter = scope.spawn(|| game.wait(2));
        std::thread::sleep(Duration::from_millis(100));
        let blocked = !waiter.is_finished();
        game.destroy();
        waiter.join().map(|result| (blocked, result))
    });
    let waited = waited.map_err(|_| "the wait thread panicked")?;
    r.equal(
        "destroy ends a blocked wait",
        (true, ERROR_DISPLAY_LOST),
        waited,
    );
    game.recreate()?;
    let chain = game.chain(&color(SMALL))?;
    r.equal(
        "the next session works",
        Ok(SUCCESS),
        show_chain(game, &chain),
    );
    Ok(())
}

fn statistics(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let chain = game.chain(&color(SMALL))?;
    let show = |count: usize| -> Outcome {
        (0..count).try_for_each(|_| api.ok("ovr_EndFrame", show_chain(&game, &chain)?))
    };
    show(3)?;
    let stats = Stats::read(&game);
    let ok = stats.is_sane() && stats.count > 0;
    r.check("after 3 frames", ok, "count 1..=5", &stats);
    r.equal("scale", 1.0, stats.scale);
    let second = Stats::read(&game);
    r.equal("second read", (SUCCESS, 0), (second.result, second.count));
    show(8)?;
    let stats = Stats::read(&game);
    let actual = (stats.result, stats.count, stats.dropped);
    r.equal("after 8 frames", (SUCCESS, 5, 1), actual);
    let ok = stats.app_frames.windows(2).all(|pair| pair[0] > pair[1]);
    r.check(
        "newest first",
        ok,
        "falling frame numbers",
        stats.app_frames,
    );
    let before = stats.app_frames[0];
    let reset = |session| unsafe { (api.reset_perf_stats)(session) };
    r.equal(
        "ovr_ResetPerfStats: NULL session, good",
        [ERROR_INVALID_SESSION, SUCCESS],
        [reset(null_mut()), reset(game.session())],
    );
    show(1)?;
    let stats = Stats::read(&game);
    let ok = stats.is_sane() && stats.count > 0 && (1..before).contains(&stats.app_frames[0]);
    r.check(
        "the counters start again",
        ok,
        &format!("a frame number from 1 to below {before}"),
        &stats,
    );
    // The original looks at the pointer only for SDK 1.14 and later.
    if minor >= 14 || r.allows("NULL statistics") {
        let null = unsafe { (api.get_perf_stats)(game.session(), null_mut()) };
        r.equal("NULL statistics", ERROR_INVALID_PARAMETER, null);
    }
    Ok(())
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(f64::NAN)
}

/// Median time in ms of 50 calls of the Win32 function `Sleep(1)`.
fn median_sleep() -> f64 {
    let measure = |_| {
        let begin = Instant::now();
        sleep_ms(1);
        begin.elapsed().as_secs_f64() * 1000.0
    };
    median((0..50).map(measure).collect())
}

fn time(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let clocks = || (api.now(), Instant::now());
    let (before, begin) = clocks();
    r.sample("sleep_before_ms", json!(median_sleep()));
    let (after, end) = clocks();
    let (own, passed) = (after - before, (end - begin).as_secs_f64());
    r.check(
        "the clock runs on without a frame",
        (own - passed).abs() < 0.01,
        &format!("{passed} s within 0.01"),
        own,
    );
    let chain = game.chain(&color(SMALL))?;
    let after = median_sleep();
    r.check(
        "Sleep(1) after the first texture",
        after < 5.0,
        "median below 5 ms",
        after,
    );

    let index = game.begin_next()?;
    let base = game.predicted(index);
    let period = game.predicted(index + 1) - base;
    r.check(
        "display times rise",
        period > 0.0,
        "a positive period",
        period,
    );
    r.equal(
        "index 0 is the next frame",
        game.predicted(index + 1),
        game.predicted(0),
    );
    for ahead in [-3, 2, 1000] {
        let expected = base + ahead as f64 * period;
        let actual = game.predicted(index + ahead);
        let ok = (actual - expected).abs() < 1e-5;
        r.check(
            &format!("display time {ahead} frames ahead"),
            ok,
            &expected.to_string(),
            actual,
        );
    }
    api.ok("ovr_EndFrame", game.end(index, &[]))?;

    // Both times must come from the same clock. A runtime may return late from its wait, so a
    // small past value is allowed. XRMimic cannot show a forgotten clock conversion, because its
    // time is the performance counter; the check has its full value only on a real runtime.
    let mut ahead = Vec::new();
    for _ in 0..90 {
        let index = game.begin_next()?;
        ahead.push(game.predicted(index) - api.now());
        chain.paint(GREEN, None)?;
        api.ok("ovr_EndFrame", game.end(index, &[&chain.layer()]))?;
    }
    let ahead = median(ahead);
    let ok = (-0.05..=0.2).contains(&ahead);
    r.check(
        "display time minus now",
        ok,
        "median from -0.05 to 0.2 s",
        ahead,
    );

    let before = api.now();
    let head = game.tracking(before + 10.0).head.time;
    let after = api.now();
    let ok = (before + 0.249..=after + 0.251).contains(&head);
    let expected = "at most 0.25 s ahead";
    r.check(
        "pose request 10 s ahead",
        ok,
        expected,
        (head - before, head - after),
    );
    Ok(())
}

// The other suites

/// The frame order of Dance Central VR, whose frame index sometimes goes backwards.
fn stale_index(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    samples(&game, r)?;
    let eyes = Eyes::new(&game)?;
    let mut indices = vec![1, 2, 3];
    indices.extend(4..=13);
    indices.extend([4, 15, 16, 4, 4]);
    let mut bad = Vec::new();
    let mut times = Vec::new();
    let result = split_frames(&game, &eyes, &indices, || {
        let stats = Stats::read(&game);
        if !stats.is_sane() {
            bad.push(stats);
        }
        times.push(game.predicted(4));
    });
    r.equal("all frames", Ok(()), result);
    r.check(
        "statistics after each frame",
        bad.is_empty(),
        "count 0..=5",
        bad,
    );
    let ok = times.len() == indices.len() && times.iter().all(|time| time.is_finite());
    r.check("display time of the stale index", ok, "finite", times);
    Ok(())
}

/// Poses, picture and layer of one frame of a normal game.
pub fn game_layer(game: &Game, eyes: &Eyes, time: f64) -> Result<Layer, String> {
    eyes.draw()?;
    let head = game.tracking(time).head.pose;
    Ok(eyes.layer(game.eye_poses(head)))
}

pub fn refresh_period_ms(game: &Game) -> u32 {
    (1000.0 / game.hmd.refresh_rate.clamp(1.0, 1000.0)) as u32
}

/// A game that sends frames only while `IsVisible` and `HmdMounted` are 1.
fn visible_gated(api: &'static Api, minor: u32, limit: Duration, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    samples(&game, r)?;
    let eyes = Eyes::new(&game)?;
    let begin = Instant::now();
    let mut visibility = Visibility::default();
    let mut times = Vec::new();
    let mut ended_by = "time_limit";
    let mut step = || -> Result<bool, String> {
        let (result, status) = game.status();
        api.ok("ovr_GetSessionStatus", result)?;
        visibility.note(api.now(), status.visible);
        if status.should_quit != 0 {
            ended_by = "should_quit";
            return Ok(false);
        }
        if status.visible == 0 || status.mounted == 0 {
            sleep_ms(refresh_period_ms(&game));
            return Ok(true);
        }
        let index = times.len() as i64;
        let layer = game_layer(&game, &eyes, game.predicted(index))?;
        api.ok("ovr_SubmitFrame2", game.submit2(index, &layer))?;
        times.push(api.now());
        Ok(true)
    };
    let result = loop {
        match step() {
            Ok(true) if begin.elapsed() < limit => {}
            other => break other.map(|_| ()),
        }
    };
    finish(
        r,
        &visibility,
        &times,
        if result.is_ok() { ended_by } else { "done" },
    );
    r.equal("no call fails", Ok(()), result);
    r.check(
        "submitted frames",
        times.len() >= 100,
        "at least 100",
        times.len(),
    );
    Ok(())
}

/// What every suite with an open end writes.
fn finish(r: &mut Report, visibility: &Visibility, times: &[f64], ended_by: &str) {
    visibility.sample(r);
    r.sample("frame_times", json!(times));
    r.set("ended_by", json!(ended_by));
}

/// A game that sends frames also when nobody sees it, with three threads.
fn always_sending(api: &'static Api, minor: u32, limit: Duration, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    samples(&game, r)?;
    let eyes = Eyes::new(&game)?;
    let begin = Instant::now();
    let mut times = Vec::new();
    let (stop, quit) = (AtomicBool::new(false), AtomicBool::new(false));
    let last = AtomicBool::new(false);
    let (waits, waited) = mpsc::channel();
    let (sent, wait_thread, seen) = std::thread::scope(|scope| {
        let watcher = scope.spawn(|| watch_status(&game, &stop, &quit));
        let waiter = scope.spawn(|| {
            let waits = waits;
            for index in 1.. {
                api.ok("ovr_WaitToBeginFrame", game.wait(index))?;
                if last.load(Ordering::SeqCst) || waits.send(index).is_err() {
                    break;
                }
            }
            Ok::<(), String>(())
        });
        let mut send = || -> Outcome {
            // Ends without an error when the wait thread failed; that thread has the error.
            while let Ok(index) = waited.recv() {
                // Set before the last begin. That begin lets the current wait go, and the wait
                // thread then sees it and starts no other wait, which nothing would let go.
                if quit.load(Ordering::SeqCst) || begin.elapsed() >= limit {
                    last.store(true, Ordering::SeqCst);
                }
                api.ok("ovr_BeginFrame", game.begin(index))?;
                let layer = game_layer(&game, &eyes, game.predicted(index))?;
                api.ok("ovr_EndFrame", game.end(index, &[&layer]))?;
                times.push(api.now());
                if last.load(Ordering::SeqCst) {
                    break;
                }
            }
            Ok(())
        };
        let sent = send();
        drop(waited);
        stop.store(true, Ordering::SeqCst);
        let seen = watcher.join();
        // After an error nothing may let the wait thread go, so the session ends first.
        if sent.is_err() {
            game.destroy();
        }
        (sent, waiter.join(), seen)
    });
    let wait_thread = wait_thread.map_err(|_| "the wait thread panicked")?;
    let seen = seen.map_err(|_| "the status thread panicked")?;
    let good = sent.is_ok() && wait_thread.is_ok();
    let ended_by = match quit.load(Ordering::SeqCst) {
        true if good => "should_quit",
        false if good => "time_limit",
        _ => "done",
    };
    finish(r, &seen.visibility, &times, ended_by);
    r.equal("begin and end never fail", Ok(()), sent);
    r.equal("wait never fails", Ok(()), wait_thread);
    r.equal("status never fails", Vec::new(), seen.errors);
    r.check("sent frames", !times.is_empty(), "at least 1", times.len());
    Ok(())
}

fn no_headset(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let result = api.initialize_with(INIT_REQUEST_VERSION, minor);
    r.equal("ovr_Initialize", SUCCESS, result);
    unsafe {
        for wait in [0, 300] {
            let begin = Instant::now();
            let detected = (api.detect)(wait);
            let time = begin.elapsed();
            r.equal("detect: service", 1, detected.service_running);
            r.equal("detect: headset", 0, detected.hmd_connected);
            let limit = Duration::from_millis(300);
            let (ok, expected) = match wait {
                0 => (time < limit, "at once"),
                _ => (time >= limit, "at least 300 ms"),
            };
            r.check(&format!("detect: time for {wait} ms"), ok, expected, time);
        }
        let hmd = (api.get_hmd_desc)(null_mut());
        r.equal("ovr_GetHmdDesc", HmdDesc::default(), hmd);
        create_without_session(api, ERROR_NO_HMD, r);
        (api.shutdown)();
    }
    Ok(())
}

/// Writes what the game sees in each frame, for a driver outside the process. One JSON line per
/// frame in `<report file>.frames.jsonl`, written before the frame ends:
///
/// - `frame`, `time` (predicted display time), `status {visible, present, mounted, display_lost,
///   should_quit, should_recenter, input_focus, overlay_present, depth_requested}`
/// - `head` and `hands [left, right]`: a pose state and `status` bits
/// - `device_poses {result, poses [left hand, right hand]}`, `controllers`
/// - `input {left, right, touch, remote, xbox, active}`: the answer of `ovr_GetInputState` for each
///   of these types: `result`, `time`, `type`, `buttons`, `touches`, and as `[left, right]`
///   `index_trigger`, `hand_trigger` and `thumbstick` (`[x, y]` per hand), each also with
///   `_no_deadzone` and `_raw`
/// - `eyes [{fov, pose}; 2]`: the FOV and the render pose of the layer
///
/// A pose state is `{pose {orientation [x, y, z, w], position [x, y, z]}, linear_velocity,
/// angular_velocity, time}`.
fn follow(
    api: &'static Api,
    minor: u32,
    limit: Duration,
    report_file: &Path,
    r: &mut Report,
) -> Outcome {
    let mut name = report_file.as_os_str().to_owned();
    name.push(".frames.jsonl");
    let mut file = std::fs::File::create(&name).map_err(|e| format!("{name:?}: {e}"))?;

    let game = Game::start(api, minor)?;
    samples(&game, r)?;
    let origin = game.set_origin(TRACKING_ORIGIN_FLOOR_LEVEL);
    api.ok("ovr_SetTrackingOriginType", origin)?;
    let eyes = Eyes::new(&game)?;
    let begin = Instant::now();
    let mut visibility = Visibility::default();
    let mut times = Vec::new();
    let mut ended_by = "time_limit";
    let mut step = || -> Result<bool, String> {
        let index = game.begin_next()?;
        let (result, status) = game.status();
        api.ok("ovr_GetSessionStatus", result)?;
        visibility.note(api.now(), status.visible);

        let time = game.predicted(index);
        let tracking = game.tracking(time);
        let types = [TRACKED_DEVICE_LTOUCH, TRACKED_DEVICE_RTOUCH];
        let mut devices = [PoseStatef::default(); 2];
        let (result, controllers) = unsafe {
            let session = game.session();
            (
                (api.get_device_poses)(session, types.as_ptr(), 2, time, devices.as_mut_ptr()),
                (api.get_connected_controller_types)(session),
            )
        };
        api.ok("ovr_GetDevicePoses", result)?;
        let input = |controller| {
            let (result, state) = game.input(controller);
            report::input_state(result, &state)
        };
        let render_poses = game.eye_poses(tracking.head.pose);

        let tracked = |state: &PoseStatef, status: u32| {
            let mut value = report::pose_state(state);
            value["status"] = json!(status);
            value
        };
        let hands = [0, 1].map(|i| tracked(&tracking.hands[i], tracking.hand_status[i]));
        let eye_views = [0, 1].map(|eye| {
            json!({
                "fov": report::fov(game.hmd.default_eye_fov[eye]),
                "pose": report::pose(render_poses[eye]),
            })
        });
        let poses = devices.each_ref().map(report::pose_state);
        let line = json!({
            "frame": index,
            "time": time,
            "status": {
                "visible": status.visible,
                "present": status.present,
                "mounted": status.mounted,
                "display_lost": status.display_lost,
                "should_quit": status.should_quit,
                "should_recenter": status.should_recenter,
                "input_focus": status.input_focus,
                "overlay_present": status.overlay_present,
                "depth_requested": status.depth_requested,
            },
            "head": tracked(&tracking.head, tracking.status),
            "hands": hands,
            "device_poses": { "result": result, "poses": poses },
            "controllers": controllers,
            "input": {
                "left": input(CONTROLLER_LTOUCH),
                "right": input(CONTROLLER_RTOUCH),
                "touch": input(CONTROLLER_TOUCH),
                "remote": input(CONTROLLER_REMOTE),
                "xbox": input(CONTROLLER_XBOX),
                "active": input(CONTROLLER_ACTIVE),
            },
            "eyes": eye_views,
        });
        // One write per line and no buffer of our own, so the driver sees it before the end call.
        file.write_all(format!("{line}\n").as_bytes())
            .map_err(|e| format!("{name:?}: {e}"))?;

        eyes.draw()?;
        let result = game.end(index, &[&eyes.layer(render_poses)]);
        api.ok("ovr_EndFrame", result)?;
        times.push(api.now());
        if status.should_quit != 0 {
            ended_by = "should_quit";
        }
        Ok(status.should_quit == 0)
    };
    let result = loop {
        match step() {
            Ok(true) if begin.elapsed() < limit => {}
            other => break other.map(|_| ()),
        }
    };
    finish(
        r,
        &visibility,
        &times,
        if result.is_ok() { ended_by } else { "done" },
    );
    r.equal("no call fails", Ok(()), result);
    r.check("sent frames", !times.is_empty(), "at least 1", times.len());
    Ok(())
}
