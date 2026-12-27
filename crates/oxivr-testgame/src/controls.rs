//! Controller input and vibration: two groups of the suite `core`, and the suite `vibrate`.

use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use oxivr_core::abi::*;
use serde_json::json;

use crate::checks::{Check, Outcome, game_layer, sleep_ms};
use crate::libovr::{Api, Eyes, Game};
use crate::report::Report;

pub const GROUPS: [(&str, Check); 2] = [("controllers", controllers), ("vibration", vibration)];

/// Vibration samples that the library plays per second.
const SAMPLE_RATE: f64 = 320.0;
/// Free places of an empty sample queue.
const HOST_QUEUE: i32 = 256;
/// Samples that wait on the controller and take no place of the queue.
const CONTROLLER_QUEUE: i32 = 236;

/// One frame with the game's own `work` between begin and end. False: the game should leave.
fn frame(game: &Game, eyes: &Eyes, work: impl FnOnce() -> Outcome) -> Result<bool, String> {
    let index = game.begin_next()?;
    work()?;
    let layer = game_layer(game, eyes, game.predicted(index))?;
    game.api.ok("ovr_EndFrame", game.end(index, &[&layer]))?;
    let (result, status) = game.status();
    game.api.ok("ovr_GetSessionStatus", result)?;
    Ok(status.should_quit == 0)
}

/// Sends frames until the game may see input. SDKs before 1.17 have no status field for it, but in
/// every version the Remote is "not there" with focus, and has the code 0 without.
fn wait_for_focus(game: &Game, eyes: &Eyes) -> Outcome {
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(10) {
        frame(game, eyes, || Ok(()))?;
        if game.input(CONTROLLER_REMOTE).0 == SUCCESS_DEVICE_UNAVAILABLE {
            return Ok(());
        }
    }
    Err("the game got no input focus within 10 s".into())
}

/// Only the type and a time are set.
fn is_empty(state: &InputState, controller_type: u32) -> bool {
    let empty = InputState {
        time: state.time,
        controller_type: controller_type as i32,
        ..Default::default()
    };
    state.time > 0.0 && *state == empty
}

fn controllers(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let (session, nobody) = (game.session(), null_mut());
    let connected = |session| unsafe { (api.get_connected_controller_types)(session) };

    // No texture exists yet, so the game has no focus.
    let types = connected(session);
    let both = types & CONTROLLER_TOUCH == CONTROLLER_TOUCH;
    r.check("both Touch right after ovr_Create", both, "3 is set", types);
    r.equal("connected: NULL session", 0, connected(nobody));

    let empty = |r: &mut Report, name: &str, asked, code, controller_type| {
        let (result, state) = game.input(asked);
        r.equal(&format!("{name}, type {asked:#x}"), code, result);
        let expected = format!("a time, type {controller_type} and zeros");
        let ok = is_empty(&state, controller_type);
        r.check(&format!("{name}, state {asked:#x}"), ok, &expected, state);
    };
    // The answer names the Touch controllers, whatever was asked for.
    for asked in [
        CONTROLLER_LTOUCH,
        CONTROLLER_RTOUCH,
        CONTROLLER_TOUCH,
        CONTROLLER_REMOTE,
        CONTROLLER_XBOX,
        0,
        7,
    ] {
        empty(r, "without focus", asked, SUCCESS, CONTROLLER_TOUCH);
    }
    let unavailable = SUCCESS_DEVICE_UNAVAILABLE;
    empty(r, "without focus", CONTROLLER_ACTIVE, unavailable, 0);

    unsafe {
        let touch = CONTROLLER_TOUCH as i32;
        let result = (api.get_input_state)(nobody, touch, null_mut());
        r.equal(
            "input: NULL session, NULL output",
            ERROR_INVALID_SESSION,
            result,
        );
        let before = InputState {
            time: -1.0,
            buttons: 7,
            ..Default::default()
        };
        let mut state = before;
        let result = (api.get_input_state)(nobody, touch, &mut state);
        r.equal("input: NULL session", ERROR_INVALID_SESSION, result);
        r.equal("input: NULL session leaves the output", before, state);
        let result = (api.get_input_state)(session, touch, null_mut());
        r.equal("input: NULL output", ERROR_INVALID_PARAMETER, result);

        let uncertainty = |session, hand| {
            let mut value = -1.0;
            let result = (api.get_position_uncertainty)(session, hand, &mut value);
            (result, value)
        };
        for (hand, code) in [(0, SUCCESS), (1, SUCCESS), (2, unavailable)] {
            let name = format!("position uncertainty, hand {hand}");
            r.equal(&name, (code, 0.0), uncertainty(session, hand));
        }
        r.equal(
            "position uncertainty: NULL session",
            ERROR_INVALID_SESSION,
            uncertainty(nobody, 0).0,
        );
        let result = (api.get_position_uncertainty)(session, 0, null_mut());
        r.equal(
            "position uncertainty: NULL output",
            ERROR_INVALID_PARAMETER,
            result,
        );
    }

    let eyes = Eyes::new(&game)?;
    wait_for_focus(&game, &eyes)?;
    let types = connected(session);
    empty(r, "with focus", CONTROLLER_REMOTE, unavailable, 0);
    for asked in [0, 7, 8, 0x13] {
        empty(r, "with focus", asked, ERROR_INVALID_PARAMETER, 0);
    }
    // `ovrControllerType_Object0` and `Object1`
    for asked in [0x20, 0x40] {
        empty(r, "with focus", asked, SUCCESS, asked);
    }
    for asked in [
        CONTROLLER_LTOUCH,
        CONTROLLER_RTOUCH,
        CONTROLLER_TOUCH,
        CONTROLLER_XBOX,
    ] {
        let there = asked & types;
        if there == 0 {
            empty(r, "with focus, not connected", asked, unavailable, 0);
            continue;
        }
        let (result, state) = game.input(asked);
        let name = format!("with focus, type {asked:#x}");
        r.equal(
            &name,
            (SUCCESS, there as i32),
            (result, state.controller_type),
        );
        r.check(&format!("{name}: time"), state.time > 0.0, "above 0", state);
        // The bits of the right hand are the lowest 8.
        let foreign = match asked {
            CONTROLLER_LTOUCH => 0xFF,
            CONTROLLER_RTOUCH => !0xFF,
            _ => continue,
        };
        let other = usize::from(asked == CONTROLLER_LTOUCH);
        let ok = (state.buttons | state.touches) & foreign == 0
            && state.index_trigger_raw[other] == 0.0
            && state.hand_trigger_raw[other] == 0.0
            && state.thumbstick_raw[other] == Vector2f::default();
        r.check(&format!("{name}: other hand"), ok, "zeros", state);
    }
    let (result, state) = game.input(CONTROLLER_ACTIVE);
    let active = state.controller_type as u32;
    let ok = match result {
        SUCCESS => active != 0 && active & !types == 0,
        SUCCESS_DEVICE_UNAVAILABLE => active == 0,
        _ => false,
    };
    r.check(
        "with focus, the active type",
        ok,
        "0 with a connected type, or 1002",
        (result, state),
    );
    Ok(())
}

fn vibration(api: &'static Api, minor: u32, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let (session, nobody) = (game.session(), null_mut());
    let (left, right) = (CONTROLLER_LTOUCH, CONTROLLER_RTOUCH);
    let unavailable = SUCCESS_DEVICE_UNAVAILABLE;
    // What needs exactly one hand, and gets something else.
    let not_one_hand = [
        0,
        CONTROLLER_TOUCH,
        CONTROLLER_REMOTE,
        CONTROLLER_XBOX,
        CONTROLLER_XBOX | left,
    ];

    let desc =
        |session, controller: u32| unsafe { (api.get_haptics_desc)(session, controller as i32) };
    let touch = TouchHapticsDesc {
        sample_rate_hz: SAMPLE_RATE as i32,
        sample_size_bytes: 1,
        queue_min_size: 6,
        submit_min_samples: 1,
        submit_max_samples: HOST_QUEUE,
        submit_optimal_samples: 20,
    };
    let nothing = TouchHapticsDesc::default();
    for controller in [left, right] {
        let name = format!("description, type {controller:#x}");
        r.equal(&name, touch, desc(session, controller));
    }
    for controller in not_one_hand {
        let name = format!("description, type {controller:#x}");
        r.equal(&name, nothing, desc(session, controller));
    }
    r.equal("description: NULL session", nothing, desc(nobody, left));

    // Zeros, so nobody feels these.
    for controller in [left, right, CONTROLLER_XBOX, CONTROLLER_REMOTE, 0] {
        let name = format!("constant, type {controller:#x}");
        r.equal(&name, SUCCESS, game.vibrate(controller, 0.0, 0.0));
    }
    for controller in [CONTROLLER_TOUCH, CONTROLLER_TOUCH | CONTROLLER_XBOX] {
        let name = format!("constant, type {controller:#x}");
        let result = game.vibrate(controller, 0.0, 0.0);
        r.equal(&name, ERROR_INVALID_PARAMETER, result);
    }
    let result = unsafe { (api.set_vibration)(nobody, CONTROLLER_TOUCH as i32, 0.0, 0.0) };
    r.equal("constant: NULL session", ERROR_INVALID_SESSION, result);

    let silence = [0; 257];
    for controller in not_one_hand {
        let name = format!("samples, type {controller:#x}");
        let result = game.submit_samples(controller, &silence[..1]);
        r.equal(&name, ERROR_INVALID_PARAMETER, result);
        let (result, _) = game.vibration_state(controller);
        let name = format!("queue, type {controller:#x}");
        r.equal(&name, ERROR_INVALID_PARAMETER, result);
    }
    unsafe {
        let result = (api.submit_vibration)(nobody, 0, null());
        r.equal(
            "samples: NULL session comes first",
            ERROR_INVALID_SESSION,
            result,
        );
        let result = (api.submit_vibration)(session, 1, null());
        r.equal("samples: NULL buffer", ERROR_INVALID_PARAMETER, result);
        let buffer = HapticsBuffer {
            samples: null(),
            count: 1,
            submit_mode: 0,
        };
        let result = (api.submit_vibration)(session, 1, &buffer);
        r.equal("samples: NULL samples", ERROR_INVALID_PARAMETER, result);
        let result = (api.get_vibration_state)(nobody, 0, null_mut());
        r.equal(
            "queue: NULL session comes first",
            ERROR_INVALID_SESSION,
            result,
        );
        let result = (api.get_vibration_state)(session, 1, null_mut());
        r.equal("queue: NULL output", ERROR_INVALID_PARAMETER, result);
    }
    let result = game.submit_samples(left, &silence);
    r.equal("257 samples", ERROR_INVALID_PARAMETER, result);

    let no_queue = (unavailable, HapticsPlaybackState::default());
    for controller in [left, right] {
        let name = format!("without focus, samples for {controller:#x}");
        let result = game.submit_samples(controller, &silence[..1]);
        r.equal(&name, unavailable, result);
        let name = format!("without focus, queue of {controller:#x}");
        r.equal(&name, no_queue, game.vibration_state(controller));
    }

    let eyes = Eyes::new(&game)?;
    wait_for_focus(&game, &eyes)?;
    let types = unsafe { (api.get_connected_controller_types)(session) };
    let mut connected = None;
    for controller in [left, right] {
        if types & controller != 0 {
            connected = connected.or(Some(controller));
            continue;
        }
        let name = format!("not connected, samples for {controller:#x}");
        let result = game.submit_samples(controller, &silence[..1]);
        r.equal(&name, unavailable, result);
        let name = format!("not connected, queue of {controller:#x}");
        r.equal(&name, no_queue, game.vibration_state(controller));
    }
    match connected {
        Some(hand) => sample_queue(&game, &eyes, hand, r),
        None => {
            r.needs_human("sample queue", "a connected Touch controller", "none");
            Ok(())
        }
    }
}

/// The queue of a connected hand, only with silent samples.
fn sample_queue(game: &Game, eyes: &Eyes, hand: u32, r: &mut Report) -> Outcome {
    let now = || game.api.now();
    let silence = [0; HOST_QUEUE as usize];
    let empty = HapticsPlaybackState {
        remaining: HOST_QUEUE,
        queued: 0,
    };
    r.equal("empty queue", (SUCCESS, empty), game.vibration_state(hand));
    let result = game.submit_samples(hand, &[]);
    r.equal("no samples", SUCCESS_DEVICE_UNAVAILABLE, result);

    // The clock of the queue starts between these two times.
    let earliest = now();
    let result = game.submit_samples(hand, &silence);
    let latest = now();
    r.equal("256 samples", SUCCESS, result);

    let slack = 4.0 + SAMPLE_RATE / f64::from(game.hmd.refresh_rate.max(1.0));
    let runs_by_the_clock = |total: i32| {
        let before = now();
        let (result, state) = game.vibration_state(hand);
        let after = now();
        let least = f64::from(total) - (after - earliest) * SAMPLE_RATE - slack;
        let most = f64::from(total) - (before - latest) * SAMPLE_RATE + slack;
        let waiting = (state.queued - CONTROLLER_QUEUE).max(0);
        let ok = result == SUCCESS
            && state.queued >= 0
            && (least..=most.max(0.0)).contains(&f64::from(state.queued))
            && state.remaining == HOST_QUEUE - waiting;
        if ok {
            Ok(())
        } else {
            Err(format!("{result} {state:?}, not {least}..={most} samples"))
        }
    };
    r.equal("queue after 256 samples", Ok(()), runs_by_the_clock(256));
    let result = game.submit_samples(hand, &silence[..CONTROLLER_QUEUE as usize]);
    r.equal("236 samples more", SUCCESS, result);
    let total = HOST_QUEUE + CONTROLLER_QUEUE;
    r.equal("queue after 492 samples", Ok(()), runs_by_the_clock(total));
    let result = game.submit_samples(hand, &silence);
    r.equal("no room", SUCCESS_DEVICE_UNAVAILABLE, result);
    let kept = runs_by_the_clock(total);
    r.equal("a refused buffer changes nothing", Ok(()), kept);

    let mut clock = Ok(());
    while clock.is_ok() && now() - latest < f64::from(total) / SAMPLE_RATE + 0.1 {
        frame(game, eyes, || Ok(()))?;
        clock = runs_by_the_clock(total);
    }
    r.equal("320 samples per second until it is dry", Ok(()), clock);
    r.equal("dry queue", (SUCCESS, empty), game.vibration_state(hand));

    let result = game.submit_samples(hand, &silence);
    r.equal("256 samples after a dry queue", SUCCESS, result);
    game.api
        .ok("ovr_SetControllerVibration", game.vibrate(hand, 0.0, 0.0))?;
    frame(game, eyes, || Ok(()))?;
    r.equal(
        "a constant value empties the queue",
        (SUCCESS, empty),
        game.vibration_state(hand),
    );
    Ok(())
}

/// Vibration that a driver outside the process compares with the simulator's history. The sample
/// `vibration` has the times of each phase. The left hand gets constant values, the right hand
/// samples.
pub fn vibrate(api: &'static Api, minor: u32, limit: Duration, r: &mut Report) -> Outcome {
    let game = Game::start(api, minor)?;
    let eyes = Eyes::new(&game)?;
    let begin = Instant::now();
    wait_for_focus(&game, &eyes)?;

    let left = |frequency, amplitude| {
        let result = game.vibrate(CONTROLLER_LTOUCH, frequency, amplitude);
        api.ok("ovr_SetControllerVibration", result)
    };
    let right = |samples: &[u8]| match game.submit_samples(CONTROLLER_RTOUCH, samples) {
        SUCCESS => Ok(()),
        result => Err(format!("ovr_SubmitControllerVibration returned {result}")),
    };
    // `first` belongs to the first frame and `each` to every one. Returns the begin and the end.
    let phase = |seconds: f64, first: &dyn Fn() -> Outcome, each: &dyn Fn() -> Outcome| {
        let start = api.now();
        let mut go_on = frame(&game, &eyes, || first().and_then(|()| each()))?;
        while go_on && api.now() - start < seconds {
            go_on = frame(&game, &eyes, each)?;
        }
        if go_on {
            Ok([start, api.now()])
        } else {
            Err("ShouldQuit came before the last phase".to_owned())
        }
    };
    let nothing = || Ok(());

    let once = phase(3.0, &|| left(1.0, 0.5), &nothing)?;
    let repeated = phase(2.5, &nothing, &|| left(1.0, 0.25))?;
    let stop = phase(0.1, &|| left(1.0, 0.0), &nothing)?;
    // A slow frame with a tick that is over before the frame ends.
    let slow_tick = || {
        right(&[255; 3])?;
        sleep_ms(10);
        Ok(())
    };
    let tick = phase(0.5, &slow_tick, &nothing)?;
    let samples = [vec![255; 128], vec![0; 64], vec![128; 64]].concat();
    let clip = phase(1.0, &|| right(&samples), &nothing)?;
    r.sample(
        "vibration",
        json!({ "once": once, "repeated": repeated, "stop": stop, "tick": tick, "clip": clip }),
    );

    let mut go_on = true;
    while go_on && begin.elapsed() < limit {
        go_on = frame(&game, &eyes, || Ok(()))?;
    }
    let ended_by = if go_on { "time_limit" } else { "should_quit" };
    r.set("ended_by", json!(ended_by));
    r.equal("no call fails", SUCCESS, SUCCESS);
    Ok(())
}
