//! Controller input and vibration.
#![cfg(windows)]

use std::slice;

use oxivr_core::abi::{self, *};
use oxivr_core::controls::state_size;
use oxivr_core::haptics;

use crate::debug;
use crate::guard::{OvrError, Result, guard, guard_result};
use crate::input::{Controllers, controllers};
use crate::session::{self, find, need_runtime, requested_minor};
use crate::xr::now;

/// The most samples of one `ovr_SubmitControllerVibration`.
const MAX_SAMPLES: i32 = 256;

fn invalid_parameter(text: &'static str) -> OvrError {
    OvrError::new(ERROR_INVALID_PARAMETER, text)
}

const _: FnGetInputState = ovr_GetInputState;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetInputState(
    session: abi::Session,
    controller: i32,
    state: *mut InputState,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        if state.is_null() {
            return Err(invalid_parameter("ovr_GetInputState: the output is NULL"));
        }
        let write = |filled: &InputState| {
            // SAFETY: the struct of the game has this size.
            unsafe {
                state.cast::<u8>().copy_from_nonoverlapping(
                    (&raw const *filled).cast(),
                    state_size(requested_minor()),
                )
            }
        };
        need_runtime().inspect_err(|_| write(&InputState::default()))?;
        let time = now();
        let answer = session.with_link(|link| {
            let controllers = controllers(&session, link);
            let real = session.tracker().has_focus() || session.flags & INIT_INVISIBLE != 0;
            controllers.state.read(controller, real, time)
        });
        let filled = answer.as_ref().map_or(
            InputState {
                time,
                ..Default::default()
            },
            |(_, state)| *state,
        );
        write(&filled);
        let (result, _) = answer?;
        if debug::is_on() {
            note_state(controller, result, &filled);
        }
        if result < 0 {
            return Err(OvrError::new(
                result,
                "ovr_GetInputState: unknown controller type",
            ));
        }
        Ok(result)
    })
}

/// What `ovr_GetInputState` gave, for the debug mode.
fn note_state(controller: i32, result: OvrResult, state: &InputState) {
    let name = format!("ovr_GetInputState {controller:#x}");
    crate::changed!(
        name,
        "result {result}, type {:#x}, buttons {:#x}, touches {:#x}",
        state.controller_type,
        state.buttons,
        state.touches
    );
    if result < 0 {
        return;
    }
    for (hand, side) in ["left", "right"].into_iter().enumerate() {
        for (what, number) in [
            ("index_trigger", state.index_trigger[hand]),
            ("hand_trigger", state.hand_trigger[hand]),
            ("thumbstick x", state.thumbstick[hand].x),
            ("thumbstick y", state.thumbstick[hand].y),
        ] {
            debug::value(format!("{name} {side} {what}"), number);
        }
    }
}

const _: FnSetControllerVibration = ovr_SetControllerVibration;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SetControllerVibration(
    session: abi::Session,
    controller: i32,
    frequency: f32,
    amplitude: f32,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        if debug::is_on() {
            // Numbers, because a game may call this in every frame.
            let name = format!("ovr_SetControllerVibration {controller:#x}");
            debug::value(format!("{name} frequency"), frequency);
            debug::value(format!("{name} amplitude"), amplitude);
        }
        let asked = controller as u32;
        if asked & CONTROLLER_TOUCH == CONTROLLER_TOUCH {
            return Err(invalid_parameter(
                "ovr_SetControllerVibration: both hands in one call",
            ));
        }
        need_runtime()?;
        // The next `ovr_EndFrame` sends it.
        let mut controllers = session.controllers.lock().unwrap();
        if asked & CONTROLLER_LTOUCH != 0 {
            controllers.hands[0].constant.set(frequency, amplitude);
        }
        if asked & CONTROLLER_RTOUCH != 0 {
            controllers.hands[1].constant.set(frequency, amplitude);
        }
        if asked & CONTROLLER_XBOX != 0 {
            controllers.pad.constant.set(frequency, amplitude);
        }
        Ok(SUCCESS)
    })
}

/// The hand of a function that takes exactly one Touch controller.
fn one_hand(controller: i32) -> Result<usize> {
    match controller as u32 {
        CONTROLLER_LTOUCH => Ok(0),
        CONTROLLER_RTOUCH => Ok(1),
        _ => Err(invalid_parameter(
            "sample vibration needs exactly one Touch controller",
        )),
    }
}

/// Runs `body` when the hand can vibrate, else the answer is "not available". Also for a game
/// with `ovrInit_Invisible`, because OpenXR plays nothing without focus.
fn with_haptics(
    session: &session::Session,
    hand: usize,
    body: impl FnOnce(&mut Controllers) -> OvrResult,
) -> Result<OvrResult> {
    session.with_link(|link| {
        let mut controllers = controllers(session, link);
        if session.tracker().has_focus() && controllers.state.hands[hand].connected {
            body(&mut controllers)
        } else {
            SUCCESS_DEVICE_UNAVAILABLE
        }
    })
}

const _: FnSubmitControllerVibration = ovr_SubmitControllerVibration;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_SubmitControllerVibration(
    session: abi::Session,
    controller: i32,
    buffer: *const HapticsBuffer,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        let hand = one_hand(controller)?;
        // SAFETY: see the contract in `exports`.
        let buffer = unsafe { buffer.as_ref() }
            .filter(|buffer| !buffer.samples.is_null())
            .ok_or_else(|| invalid_parameter("ovr_SubmitControllerVibration: no samples"))?;
        if buffer.count > MAX_SAMPLES {
            return Err(invalid_parameter(
                "ovr_SubmitControllerVibration: more than 256 samples",
            ));
        }
        let count = buffer.count.max(0) as usize;
        // SAFETY: the game vouches for the count, and each sample is one byte.
        let samples: &[u8] = unsafe { slice::from_raw_parts(buffer.samples.cast(), count) };
        if debug::is_on() {
            let name = |what| format!("ovr_SubmitControllerVibration {controller:#x} {what}");
            debug::value(name("samples"), count as f32);
            for strength in [samples.iter().min(), samples.iter().max()]
                .into_iter()
                .flatten()
            {
                debug::value(name("strength"), f32::from(*strength));
            }
        }
        need_runtime()?;
        with_haptics(&session, hand, |controllers| {
            if samples.is_empty() {
                return SUCCESS_DEVICE_UNAVAILABLE;
            }
            if controllers.hands[hand].submit(samples, now()) {
                SUCCESS
            } else {
                SUCCESS_DEVICE_UNAVAILABLE
            }
        })
    })
}

const _: FnGetControllerVibrationState = ovr_GetControllerVibrationState;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetControllerVibrationState(
    session: abi::Session,
    controller: i32,
    state: *mut HapticsPlaybackState,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        let hand = one_hand(controller)?;
        // SAFETY: see the contract in `exports`.
        let state = unsafe { state.as_mut() }.ok_or_else(|| {
            invalid_parameter("ovr_GetControllerVibrationState: the output is NULL")
        })?;
        *state = HapticsPlaybackState::default();
        need_runtime()?;
        with_haptics(&session, hand, |controllers| {
            *state = controllers.hands[hand].state(now());
            SUCCESS
        })
    })
}

const _: FnGetControllerPositionUncertainty = ovr_GetControllerPositionUncertainty;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetControllerPositionUncertainty(
    session: abi::Session,
    hand: i32,
    uncertainty: *mut f64,
) -> OvrResult {
    guard_result(|| {
        let session = find(session)?;
        // SAFETY: see the contract in `exports`.
        let uncertainty = unsafe { uncertainty.as_mut() }.ok_or_else(|| {
            invalid_parameter("ovr_GetControllerPositionUncertainty: the output is NULL")
        })?;
        // OpenXR has no number for it.
        *uncertainty = 0.0;
        session.with_link(|link| {
            let hands = controllers(&session, link).state.hands;
            let hand = usize::try_from(hand).ok().and_then(|hand| hands.get(hand));
            if hand.is_some_and(|hand| hand.connected) {
                SUCCESS
            } else {
                SUCCESS_DEVICE_UNAVAILABLE
            }
        })
    })
}

const _: FnGetTouchHapticsDesc = ovr_GetTouchHapticsDesc;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ovr_GetTouchHapticsDesc(
    session: abi::Session,
    controller: i32,
) -> TouchHapticsDesc {
    guard(TouchHapticsDesc::default(), || {
        find(session)?;
        need_runtime()?;
        Ok(haptics::desc(controller))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haptics_desc_needs_a_session() {
        let desc = unsafe { ovr_GetTouchHapticsDesc(std::ptr::null_mut(), 1) };
        assert_eq!(desc, TouchHapticsDesc::default());
    }
}
