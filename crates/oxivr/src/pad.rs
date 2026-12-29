//! The Xbox pad through XInput. OpenXR has a pad profile, but SteamVR is not known to serve it.
#![cfg(windows)]

use oxivr_core::controls::Pad;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD, XINPUT_STATE, XINPUT_VIBRATION, XInputGetState, XInputSetState, XUSER_MAX_COUNT,
};

use crate::debug;

/// Seconds between two questions for a new pad. XInput is slow for an empty slot.
const SEARCH_INTERVAL: f64 = 0.25;

/// Finds the pad and remembers its slot.
#[derive(Debug, Default)]
pub struct Pads {
    slot: Option<u32>,
    /// When a search asked last. `None`: never.
    searched: Option<f64>,
    /// The slot that the next search asks.
    next: u32,
}

impl Pads {
    pub fn read(&mut self, now: f64) -> Option<Pad> {
        self.read_with(now, ask)
    }

    fn read_with(&mut self, now: f64, mut ask: impl FnMut(u32) -> Option<Pad>) -> Option<Pad> {
        if let Some(slot) = self.slot {
            let pad = ask(slot);
            if pad.is_none() {
                self.slot = None;
            }
            return pad;
        }
        // Only the first search asks all slots at once.
        let slots = match self.searched {
            None => 0..XUSER_MAX_COUNT,
            Some(time) if now - time < SEARCH_INTERVAL => return None,
            Some(_) => {
                let slot = self.next;
                self.next = (slot + 1) % XUSER_MAX_COUNT;
                slot..slot + 1
            }
        };
        self.searched = Some(now);
        for slot in slots {
            if let Some(pad) = ask(slot) {
                self.slot = Some(slot);
                return Some(pad);
            }
        }
        None
    }

    /// Sets the speeds of the left and the right motor. They run until the next call.
    pub fn set(&self, [left, right]: [u16; 2]) {
        if let Some(slot) = self.slot {
            let vibration = XINPUT_VIBRATION {
                wLeftMotorSpeed: left,
                wRightMotorSpeed: right,
            };
            // It fails only for a pad that is gone, and the next `read` sees that.
            debug::outside(
                "XInputSetState",
                |code: &u32| *code as i32,
                || unsafe { XInputSetState(slot, &vibration) },
            );
        }
    }

    pub fn stop(&self) {
        self.set([0, 0]);
    }
}

fn ask(slot: u32) -> Option<Pad> {
    let mut state = XINPUT_STATE::default();
    let code = debug::outside(
        "XInputGetState",
        |code: &u32| *code as i32,
        || unsafe { XInputGetState(slot, &mut state) },
    );
    if code != ERROR_SUCCESS.0 {
        return None;
    }
    let XINPUT_GAMEPAD {
        wButtons,
        bLeftTrigger,
        bRightTrigger,
        sThumbLX,
        sThumbLY,
        sThumbRX,
        sThumbRY,
    } = state.Gamepad;
    Some(Pad {
        buttons: wButtons.0,
        triggers: [bLeftTrigger, bRightTrigger],
        sticks: [[sThumbLX, sThumbLY], [sThumbRX, sThumbRY]],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slots that one `read_with` asks while the pad is in the slot `there`.
    fn asked(pads: &mut Pads, now: f64, there: Option<u32>) -> Vec<u32> {
        let mut asked = Vec::new();
        let found = pads.read_with(now, |slot| {
            asked.push(slot);
            (there == Some(slot)).then(Pad::default)
        });
        assert_eq!(
            found.is_some(),
            there.is_some_and(|slot| asked.contains(&slot))
        );
        asked
    }

    #[test]
    fn empty_slots_are_asked_one_by_one() {
        let mut pads = Pads::default();
        assert_eq!(asked(&mut pads, 0.0, None), [0, 1, 2, 3]);
        assert_eq!(asked(&mut pads, 0.2, None), []);
        for (time, slot) in [(0.25, 0), (0.5, 1), (0.75, 2), (1.0, 3), (1.25, 0)] {
            assert_eq!(asked(&mut pads, time, None), [slot]);
            assert_eq!(asked(&mut pads, time + 0.2, None), []);
        }
    }

    #[test]
    fn only_the_slot_of_the_pad_is_asked() {
        let mut pads = Pads::default();
        assert_eq!(asked(&mut pads, 0.0, Some(2)), [0, 1, 2]);
        assert_eq!(asked(&mut pads, 0.01, Some(2)), [2]);
        // Unplugged, and then in another slot.
        assert_eq!(asked(&mut pads, 1.0, None), [2]);
        assert_eq!(asked(&mut pads, 1.01, Some(1)), [0]);
        assert_eq!(asked(&mut pads, 1.26, Some(1)), [1]);
        assert_eq!(asked(&mut pads, 1.27, Some(1)), [1]);
    }
}
