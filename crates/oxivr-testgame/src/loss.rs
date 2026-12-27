//! The suites in which the headset or the whole runtime goes away during the game.
//!
//! A driver outside the process causes the loss of the suite `display-lost`. These lines on stderr
//! tell it where the suite is:
//!
//! - `loss 1: blocked`: a frame call waits. The driver takes the headset off.
//! - `loss 1: headset off`: the game knows it. The driver takes the headset away and ends the
//!   session with `LOSS_PENDING`.
//! - `loss 1: waiting for the headset`: the driver brings it back, but nobody wears it.
//! - `loss 1: put the headset on`
//! - `loss 2: blocked`: the driver takes the headset away and ends the session.
//! - `loss 2: no headset yet`: the driver brings it back.
//! - `loss 2: over`: the game has the focus again and sends frames until `ShouldQuit`.
//!
//! In the other suites a frame call fails without a driver.

use std::ptr::null_mut;
use std::time::{Duration, Instant};

use oxivr_core::abi::*;
use serde_json::{Value, json};

use crate::checks::{
    Outcome, Stats, create_without_session, refresh_period_ms, send_frames, sleep_ms, stencil_code,
};
use crate::graphics::Texture;
use crate::libovr::{Api, Chain, Eyes, Game, Layer, color};
use crate::report::Report;

/// For everything that the library must notice by itself.
const SOON: Duration = Duration::from_secs(5);
/// For everything that needs an answer of the driver or a runtime that comes back.
const PATIENCE: Duration = Duration::from_secs(10);

fn headset(session: Session, api: &Api) -> HmdDesc {
    unsafe { (api.get_hmd_desc)(session) }
}

/// The length of a chain and all its textures.
fn buffers(game: &Game, chain: &Chain) -> Result<Vec<Texture>, String> {
    let mut length = 0;
    let result =
        unsafe { (game.api.get_chain_length)(game.session(), chain.handle(), &mut length) };
    game.api.ok("ovr_GetTextureSwapChainLength", result)?;
    (0..length).map(|index| chain.texture(index)).collect()
}

/// What a loss must not change.
struct Before {
    /// Stands before the name of each check.
    name: &'static str,
    /// The frame that is begun.
    index: i64,
    head: Posef,
    hmd: HmdDesc,
    buffers: Vec<Texture>,
}

impl Before {
    fn read(name: &'static str, game: &Game, chain: &Chain, index: i64) -> Result<Self, String> {
        Ok(Self {
            name,
            index,
            head: game.tracking(0.0).head.pose,
            hmd: headset(game.session(), game.api),
            buffers: buffers(game, chain)?,
        })
    }
}

/// Every call of a session that is lost for good. `gone`: the runtime went away, not only the
/// display. `chain` has a committed texture. Returns the status.
fn codes(
    game: &Game,
    chain: &Chain,
    before: Before,
    gone: bool,
    r: &mut Report,
) -> Result<SessionStatus, String> {
    let (api, session) = (game.api, game.session());
    let index = before.index;
    let name = |what: &str| format!("{}: {what}", before.name);

    let layer = chain.layer();
    let without_texture = EyeFovBody {
        color: [null_mut(); 2],
        ..chain.body()
    };
    let without_texture = Layer::new(game.minor, LAYER_EYE_FOV, without_texture);
    let size = Sizei { w: 256, h: 256 };
    let create = |change: fn(&mut TextureSwapChainDesc)| {
        let mut desc = color(size);
        change(&mut desc);
        game.try_chain(game.gpu.as_ref(), &desc).err()
    };
    let mirror = MirrorTextureDesc {
        format: FORMAT_R8G8B8A8_UNORM_SRGB,
        width: size.w,
        height: size.h,
        ..Default::default()
    };
    let mirror = game
        .gpu
        .create_mirror(api, session, &mirror, &mut null_mut(), true);
    // The list makes the calls in this order, and the frame stays begun all the time.
    for (what, expected, actual) in [
        ("wait", ERROR_DISPLAY_LOST, game.wait(index + 1)),
        (
            "begin while a frame is begun",
            ERROR_INVALID_OPERATION,
            game.begin(index + 1),
        ),
        (
            "end with a wrong index",
            ERROR_INVALID_OPERATION,
            game.end(index + 1, &[&layer]),
        ),
        (
            "end with a NULL texture",
            ERROR_INVALID_PARAMETER,
            game.end(index, &[&without_texture]),
        ),
        ("end", ERROR_DISPLAY_LOST, game.end(index, &[&layer])),
        ("end again", ERROR_DISPLAY_LOST, game.end(index, &[&layer])),
        (
            "ovr_SubmitFrame",
            ERROR_DISPLAY_LOST,
            game.submit1(index, &layer),
        ),
        (
            "ovr_SubmitFrame2",
            ERROR_DISPLAY_LOST,
            game.submit2(index, &layer),
        ),
        ("statistics", SUCCESS, Stats::read(game).result),
        ("stencil", SUCCESS, stencil_code(game)),
        ("boundary", SUCCESS_BOUNDARY_INVALID, unsafe {
            let mut size = Vector3f::default();
            (api.get_boundary_dimensions)(session, BOUNDARY_PLAY_AREA, &mut size)
        }),
    ] {
        r.equal(&name(what), expected, actual);
    }
    for (what, expected, refused) in [
        (
            "a texture with a bad description",
            ERROR_DISPLAY_LOST,
            create(|desc| desc.width = 0),
        ),
        (
            "a texture of type 3",
            ERROR_ACCESS_DENIED,
            create(|desc| desc.texture_type = 3),
        ),
        (
            "a texture of type 4",
            ERROR_ACCESS_DENIED,
            create(|desc| desc.texture_type = 4),
        ),
        ("a new mirror", ERROR_DISPLAY_LOST, mirror),
    ] {
        r.equal(&name(what), Some(expected), refused);
    }

    let first = chain.current_index()?;
    r.equal(&name("commit"), SUCCESS, chain.commit());
    let now = buffers(game, chain)?;
    let next = (first + 1) % (now.len() as i32).max(1);
    r.equal(
        &name("index after the commit"),
        Ok(next),
        chain.current_index(),
    );
    r.equal(&name("textures of the chain"), &before.buffers, &now);

    let tracking = game.tracking(0.0);
    r.equal(
        &name("last head pose, status 0"),
        (before.head, 0),
        (tracking.head.pose, tracking.status),
    );
    r.equal(&name("headset"), before.hmd, headset(session, api));

    create_without_session(api, ERROR_SERVICE_ERROR, r);
    // Its code is the last error now, so the next question shows that it leaves another one.
    let types = unsafe { (api.get_connected_controller_types)(session) };
    if gone {
        let actual = (types, api.last_error().0);
        r.equal(
            &name("no controller"),
            (0, ERROR_SERVICE_CONNECTION),
            actual,
        );
        let desc = unsafe { (api.get_haptics_desc)(session, CONTROLLER_LTOUCH as i32) };
        r.equal(&name("no vibration"), TouchHapticsDesc::default(), desc);
    }
    let mut pose = PoseStatef::default();
    let device = TRACKED_DEVICE_HMD;
    let posed = unsafe { (api.get_device_poses)(session, &device, 1, 0.0, &mut pose) };
    let (read, input) = game.input(CONTROLLER_TOUCH);
    let answers = [
        posed,
        read,
        game.vibrate(CONTROLLER_LTOUCH, 0.0, 0.0),
        game.submit_samples(CONTROLLER_LTOUCH, &[0]),
        game.vibration_state(CONTROLLER_LTOUCH).0,
    ];
    if gone {
        r.equal(
            &name("poses, input and vibration"),
            [ERROR_SERVICE_CONNECTION; 5],
            answers,
        );
        let identity = PoseStatef {
            pose: Posef::IDENTITY,
            ..Default::default()
        };
        r.equal(
            &name("empty pose and input"),
            (identity, InputState::default()),
            (pose, input),
        );
    } else {
        let ok = answers.iter().all(|&result| result >= 0);
        r.check(&name("poses, input and vibration"), ok, "no error", answers);
    }

    let error = api.last_error();
    let (result, status) = game.status();
    r.equal(
        &name("last error after a status call"),
        error,
        api.last_error(),
    );
    let expected = SessionStatus {
        visible: 1,
        present: if gone { 0 } else { status.present },
        mounted: status.present,
        display_lost: 1,
        ..Default::default()
    };
    r.equal(&name("status"), (SUCCESS, expected), (result, status));
    let expected = DetectResult {
        service_running: (!gone).into(),
        hmd_connected: status.present,
    };
    r.equal(&name("ovr_Detect"), expected, unsafe { (api.detect)(0) });
    Ok(status)
}

/// The picture of a new session. `observe` gets the status after each frame.
fn picture<'a>(
    game: &'a Game,
    observe: impl FnMut(&SessionStatus),
    r: &mut Report,
) -> Result<Eyes<'a>, String> {
    let eyes = Eyes::new(game)?;
    let shown = send_frames(game, &eyes, 10, observe)?;
    r.equal("the picture starts", true, shown);
    Ok(eyes)
}

// Suite `display-lost`

/// Tells the driver where the suite is.
fn say(line: &str) {
    eprintln!("{line}");
}

/// The first status that `seen` takes.
fn status_when(
    game: &Game,
    what: &str,
    limit: Duration,
    seen: impl Fn(&SessionStatus) -> bool,
) -> Result<SessionStatus, String> {
    let begin = Instant::now();
    loop {
        let (result, status) = game.status();
        game.api.ok("ovr_GetSessionStatus", result)?;
        if seen(&status) {
            return Ok(status);
        }
        if begin.elapsed() > limit {
            return Err(format!("not within {limit:?}: {what}; got {status:?}"));
        }
        sleep_ms(refresh_period_ms(game));
    }
}

/// A frame is begun, the next one waited, and another thread waits for the one after it, when the
/// driver ends the session. `during` runs on this thread meanwhile and may see the loss first.
fn lose_display(
    name: &'static str,
    game: &Game,
    eyes: &Eyes,
    r: &mut Report,
    during: impl FnOnce(&mut Report) -> Outcome,
) -> Result<Before, String> {
    let index = game.begin_next()?;
    game.api.ok("ovr_WaitToBeginFrame", game.wait(index + 1))?;
    let before = Before::read(name, game, &eyes.chains[0], index)?;
    let (result, late) = std::thread::scope(|scope| {
        let waiter = scope.spawn(|| game.wait(index + 2));
        std::thread::sleep(Duration::from_millis(100));
        if waiter.is_finished() {
            return Err(format!("{name}: the third wait does not block"));
        }
        say(&format!("{name}: blocked"));
        during(r)?;
        let begin = Instant::now();
        let result = waiter.join().map_err(|_| "the wait thread panicked")?;
        Ok((result, begin.elapsed()))
    })?;
    r.equal(
        &format!("{name}: the blocked wait"),
        ERROR_DISPLAY_LOST,
        result,
    );
    let ended = format!("{name}: time until it ends");
    r.check(&ended, late < SOON, "below 5 s", late);
    Ok(before)
}

/// The headset is off when the display is lost, and nobody can tell the game that it is on again.
fn lose_while_off(game: &Game, r: &mut Report) -> Outcome {
    let off = status_when(game, "HmdMounted 0", SOON, |status| {
        status.mounted == 0 || status.display_lost != 0
    })?;
    r.equal(
        "loss 1: HmdPresent, HmdMounted and DisplayLost with the headset off",
        (1, 0, 0),
        (off.present, off.mounted, off.display_lost),
    );
    say("loss 1: headset off");
    let lost = status_when(game, "DisplayLost 1", PATIENCE, |status| {
        status.display_lost != 0
    })?;
    r.equal(
        "loss 1: HmdPresent and HmdMounted without a headset",
        (0, 0),
        (lost.present, lost.mounted),
    );
    Ok(())
}

/// Right after `ovr_Create`, before any frame.
fn check_first_time(name: &str, game: &Game, r: &mut Report) {
    let now = game.api.now();
    let ahead = game.predicted(0) - now;
    r.check(
        &format!("{name}: first predicted time of the new session"),
        (-0.05..=0.5).contains(&ahead),
        "from 0.05 s before to 0.5 s after now",
        ahead,
    );
}

fn frame(game: &Game, eyes: &Eyes) -> Result<SessionStatus, String> {
    eyes.draw()?;
    let result = game.frame(&[&eyes.layer([Posef::IDENTITY; 2])])?;
    game.api.ok("ovr_EndFrame", result)?;
    let (result, status) = game.status();
    game.api.ok("ovr_GetSessionStatus", result)?;
    Ok(status)
}

/// Sends frames until everything is as before the loss. Returns the entry of the sample
/// `sessions`.
fn check_normal(name: &str, game: &Game, eyes: &Eyes, r: &mut Report) -> Result<Value, String> {
    let normal = SessionStatus {
        visible: 1,
        present: 1,
        mounted: 1,
        input_focus: 1,
        ..Default::default()
    };
    let begin = Instant::now();
    let last = loop {
        let status = frame(game, eyes)?;
        if status == normal || begin.elapsed() > PATIENCE {
            break status;
        }
    };
    r.equal(&format!("{name}: status of the new session"), normal, last);
    let hmd = headset(game.session(), game.api);
    Ok(json!({
        "refresh_rate": hmd.refresh_rate,
        "resolution": [hmd.resolution.w, hmd.resolution.h],
    }))
}

pub fn display_lost(api: &'static Api, minor: u32, limit: Duration, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let begin = (api.now(), Instant::now());

    let name = "loss 1";
    let eyes = picture(&game, |_| (), r)?;
    let before = lose_display(name, &game, &eyes, r, |r| lose_while_off(&game, r))?;
    codes(&game, &eyes.chains[0], before, false, r)?;
    say("loss 1: waiting for the headset");
    let back = status_when(&game, "HmdPresent 1", PATIENCE, |status| {
        status.present != 0
    })?;
    r.equal(
        "loss 1: HmdMounted and DisplayLost when the headset is back",
        (1, 1),
        (back.mounted, back.display_lost),
    );
    drop(eyes);
    game.destroy();
    game.recreate()?;
    check_first_time(name, &game, r);
    let mut mounted = None;
    let observe = |status: &SessionStatus| {
        if status.overlay_present != 0 {
            mounted.get_or_insert(status.mounted);
        }
    };
    let eyes = picture(&game, observe, r)?;
    r.equal(
        "loss 1: HmdMounted of the new session while the headset is off",
        Some(0),
        mounted,
    );
    say("loss 1: put the headset on");
    let first = check_normal(name, &game, &eyes, r)?;

    let name = "loss 2";
    // This thread makes no call, so the blocked one must find the loss by itself.
    let before = lose_display(name, &game, &eyes, r, |_| Ok(()))?;
    codes(&game, &eyes.chains[0], before, false, r)?;
    // The game never destroys these.
    std::mem::forget(eyes);
    game.destroy();
    let waiting = Instant::now();
    let mut refused = 0;
    while let Err(text) = game.recreate() {
        if api.last_error().0 != ERROR_NO_HMD || waiting.elapsed() > PATIENCE {
            return Err(format!("{name}: {text}"));
        }
        refused += 1;
        if refused == 1 {
            let hmd = headset(null_mut(), api);
            r.equal("loss 2: no headset", HmdDesc::default(), hmd);
            say("loss 2: no headset yet");
        }
        sleep_ms(refresh_period_ms(&game));
    }
    r.check(
        "loss 2: ovr_Create without a headset",
        refused > 0,
        "refused at least once",
        refused,
    );
    check_first_time(name, &game, r);
    let eyes = picture(&game, |_| (), r)?;
    let second = check_normal(name, &game, &eyes, r)?;
    r.sample("sessions", json!([first, second]));
    say("loss 2: over");

    let mut ended_by = "time_limit";
    while begin.1.elapsed() < limit {
        if frame(&game, &eyes)?.should_quit != 0 {
            ended_by = "should_quit";
            break;
        }
    }
    r.set("ended_by", json!(ended_by));
    let end = (api.now(), Instant::now());
    let (own, passed) = (end.0 - begin.0, (end.1 - begin.1).as_secs_f64());
    r.check(
        "the clock runs on through both losses",
        (own - passed).abs() < 0.01,
        &format!("{passed} s within 0.01"),
        own,
    );
    Ok(())
}

// The suites that lose the session or the runtime inside a frame call

/// Waits for each frame while the one before is still begun, until a call fails. Only that wait can
/// be the first to fail, so a frame is always left begun. No other call here reads events.
fn play_until_lost<'a>(
    game: &'a Game,
    gone: bool,
    r: &mut Report,
) -> Result<(Eyes<'a>, SessionStatus), String> {
    let api = game.api;
    let eyes = picture(game, |_| (), r)?;
    let mut index = game.begin_next()?;
    let begin = Instant::now();
    let (before, code) = loop {
        let before = Before::read("after the loss", game, &eyes.chains[0], index)?;
        let result = game.wait(index + 1);
        if result < 0 {
            break (before, result);
        }
        if begin.elapsed() > PATIENCE {
            return Err(format!("no call failed within {PATIENCE:?}"));
        }
        eyes.draw()?;
        let result = game.end(index, &[&eyes.layer([Posef::IDENTITY; 2])]);
        api.ok("ovr_EndFrame", result)?;
        index += 1;
        api.ok("ovr_BeginFrame", game.begin(index))?;
    };
    r.sample("first_code", json!(code));
    let status = codes(game, &eyes.chains[0], before, gone, r)?;
    Ok((eyes, status))
}

/// `ovr_Initialize` until the runtime is back. Leaves the library initialised.
fn wait_for_runtime(api: &Api, minor: u32, pause_ms: u32, r: &mut Report) -> Outcome {
    let begin = Instant::now();
    let mut refused = Vec::new();
    loop {
        let result = api.initialize_with(INIT_REQUEST_VERSION, minor);
        if result == SUCCESS {
            break;
        }
        let (code, text) = api.last_error();
        refused.push((result, code, !text.is_empty()));
        if begin.elapsed() > PATIENCE {
            return Err(format!("no runtime within {PATIENCE:?}: {code}, {text}"));
        }
        sleep_ms(pause_ms);
    }
    let down = (ERROR_SERVICE_CONNECTION, ERROR_SERVICE_CONNECTION, true);
    r.check(
        "ovr_Initialize while the runtime is down",
        !refused.is_empty() && refused.iter().all(|&answer| answer == down),
        "at least one failure, each with -3003 and a text",
        refused,
    );
    Ok(())
}

/// A whole new run in the same process.
fn play_again(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let _eyes = picture(&game, |_| (), r)?;
    r.equal("stencil of the new session", SUCCESS, stencil_code(&game));
    Ok(())
}

/// The game ends everything with `ovr_Shutdown` alone. Returns the time between two tries.
fn lose_and_shut_down(
    api: &'static Api,
    minor: u32,
    gone: bool,
    r: &mut Report,
) -> Result<u32, String> {
    let game = Game::start(api, minor)?;
    let (eyes, status) = play_until_lost(&game, gone, r)?;
    if !gone {
        r.equal("the headset is still there", 1, status.present);
    }
    std::mem::forget(eyes);
    game.shutdown();
    Ok(refresh_period_ms(&game))
}

pub fn session_lost(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    lose_and_shut_down(api, minor, false, r)?;
    play_again(api, minor, r)
}

pub fn runtime_gone(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let (eyes, _) = play_until_lost(&game, true, r)?;
    drop(eyes);
    game.destroy();
    for _ in 0..2 {
        create_without_session(api, ERROR_SERVICE_ERROR, r);
    }
    let hmd = headset(null_mut(), api);
    r.equal("no headset without a runtime", HmdDesc::default(), hmd);
    let pause = refresh_period_ms(&game);
    // This is `ovr_Shutdown`.
    drop(game);
    wait_for_runtime(api, minor, pause, r)?;
    play_again(api, minor, r)
}

pub fn runtime_gone_shutdown(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let pause = lose_and_shut_down(api, minor, true, r)?;
    wait_for_runtime(api, minor, pause, r)?;
    play_again(api, minor, r)
}
