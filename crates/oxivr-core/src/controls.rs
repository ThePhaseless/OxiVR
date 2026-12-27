//! Rules for `ovr_GetInputState`: buttons, touches, dead zones and the active controller.

use std::mem::offset_of;

use crate::abi::{self, InputState, OvrResult, Vector2f};

const STICK_DEAD_ZONE: f32 = 0.05;
const STICK_FULL: f32 = 0.975;
const TRIGGER_DEAD_ZONE: f32 = 0.025;
const TRIGGER_FULL: f32 = 0.95;
const PAD_STICK_DEAD_ZONE: f32 = 9000.0;
const PAD_TRIGGER_DEAD_ZONE: f32 = 30.0;

/// A trigger or a stick beyond this is used on purpose.
const STRONG: f32 = 0.5;
/// How long a touch must last to make a hand active, in seconds.
const TOUCH_TIME: f64 = 0.3;
/// How long a hand stays active after the last touch, in seconds.
const IDLE_TIME: f64 = 1.0;

/// `XINPUT_GAMEPAD_*` and the LibOVR button for it.
const PAD_BUTTONS: [(u16, u32); 14] = [
    (0x0001, abi::BUTTON_UP),
    (0x0002, abi::BUTTON_DOWN),
    (0x0004, abi::BUTTON_LEFT),
    (0x0008, abi::BUTTON_RIGHT),
    (0x0010, abi::BUTTON_ENTER),
    (0x0020, abi::BUTTON_BACK),
    (0x0040, abi::BUTTON_LTHUMB),
    (0x0080, abi::BUTTON_RTHUMB),
    (0x0100, abi::BUTTON_LSHOULDER),
    (0x0200, abi::BUTTON_RSHOULDER),
    (0x1000, abi::BUTTON_A),
    (0x2000, abi::BUTTON_B),
    (0x4000, abi::BUTTON_X),
    (0x8000, abi::BUTTON_Y),
];

/// How many bytes of `ovrInputState` a game of this version has.
pub fn state_size(minor: u32) -> usize {
    match minor {
        0..7 => offset_of!(InputState, index_trigger_no_deadzone),
        7..11 => offset_of!(InputState, index_trigger_raw),
        _ => size_of::<InputState>(),
    }
}

/// One Touch controller.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hand {
    pub connected: bool,
    pub located: bool,
    /// The inputs below were read with focus. Without it, "no finger is near" is not known.
    pub sensed: bool,
    /// X or A
    pub lower: bool,
    /// Y or B
    pub upper: bool,
    pub stick_click: bool,
    pub menu: bool,
    pub lower_touch: bool,
    pub upper_touch: bool,
    pub stick_touch: bool,
    pub rest_touch: bool,
    pub trigger_touch: bool,
    pub index_trigger: f32,
    pub hand_trigger: f32,
    pub stick: Vector2f,
}

impl Hand {
    fn stick(&self) -> Vector2f {
        Vector2f {
            x: finite(self.stick.x),
            y: finite(self.stick.y),
        }
    }

    fn buttons(&self, side: usize) -> u32 {
        let buttons = bits([
            (self.lower, abi::BUTTON_A),
            (self.upper, abi::BUTTON_B),
            (self.stick_click, abi::BUTTON_RTHUMB),
        ]);
        // On the right hand it is the system button, which games never see.
        let menu = bits([(self.menu && side == 0, abi::BUTTON_ENTER)]);
        for_side(buttons, side) | menu
    }

    /// What the fingers touch, in the bits of the right hand. A controller without touch sensors
    /// tells it by the inputs that are in use.
    fn touches(&self) -> u32 {
        bits([
            (self.lower || self.lower_touch, abi::TOUCH_A),
            (self.upper || self.upper_touch, abi::TOUCH_B),
            (
                self.stick_click
                    || self.stick_touch
                    || stick_dead_zone(self.stick()) != Vector2f::default(),
                abi::TOUCH_RTHUMB,
            ),
            (self.rest_touch, abi::TOUCH_RTHUMB_REST),
            (
                self.trigger_touch || finite(self.index_trigger) > 0.0,
                abi::TOUCH_RINDEX_TRIGGER,
            ),
        ])
    }

    /// The gestures that are made from missing touches, in the bits of the right hand.
    fn gestures(&self) -> u32 {
        const THUMB: u32 = abi::TOUCH_A | abi::TOUCH_B | abi::TOUCH_RTHUMB | abi::TOUCH_RTHUMB_REST;
        let touches = self.touches();
        bits([
            (
                self.sensed && touches & abi::TOUCH_RINDEX_TRIGGER == 0,
                abi::TOUCH_RINDEX_POINTING,
            ),
            (self.sensed && touches & THUMB == 0, abi::TOUCH_RTHUMB_UP),
        ])
    }

    /// One bit for each input that is used on purpose.
    fn strong(&self, side: usize) -> u32 {
        let stick = self.stick();
        // Bits that no button has.
        self.buttons(side)
            | bits([
                (finite(self.index_trigger) > STRONG, 1 << 24),
                (finite(self.hand_trigger) > STRONG, 1 << 25),
                (stick.x.hypot(stick.y) > STRONG, 1 << 26),
            ])
    }

    fn write(&self, side: usize, state: &mut InputState) {
        state.buttons |= self.buttons(side);
        state.touches |= for_side(self.touches() | self.gestures(), side);

        let index = finite(self.index_trigger);
        state.index_trigger[side] = trigger_dead_zone(index);
        state.index_trigger_no_deadzone[side] = index;
        state.index_trigger_raw[side] = index;

        let hand = finite(self.hand_trigger);
        state.hand_trigger[side] = trigger_dead_zone(hand);
        state.hand_trigger_no_deadzone[side] = hand;
        state.hand_trigger_raw[side] = hand;

        let stick = self.stick();
        state.thumbstick[side] = stick_dead_zone(stick);
        state.thumbstick_no_deadzone[side] = stick;
        state.thumbstick_raw[side] = stick;
    }
}

/// An Xbox pad as XInput gives it. Left comes first, and x before y.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    pub buttons: u16,
    pub triggers: [u8; 2],
    pub sticks: [[i16; 2]; 2],
}

impl Pad {
    fn write(&self, state: &mut InputState) {
        state.buttons = bits(PAD_BUTTONS.map(|(xinput, ovr)| (self.buttons & xinput != 0, ovr)));

        state.index_trigger = self.triggers.map(|v| {
            (f32::from(v) - PAD_TRIGGER_DEAD_ZONE).max(0.0) / (255.0 - PAD_TRIGGER_DEAD_ZONE)
        });
        state.index_trigger_raw = self.triggers.map(|v| f32::from(v) / 255.0);
        state.index_trigger_no_deadzone = state.index_trigger_raw;

        let sticks = |axis: fn(i16) -> f32| {
            self.sticks.map(|[x, y]| Vector2f {
                x: axis(x),
                y: axis(y),
            })
        };
        state.thumbstick = sticks(|v| {
            let v = f32::from(v);
            let beyond = (v.abs() - PAD_STICK_DEAD_ZONE).max(0.0);
            // -32768 is one step further out than 32767.
            (beyond / (32767.0 - PAD_STICK_DEAD_ZONE))
                .min(1.0)
                .copysign(v)
        });
        state.thumbstick_raw = sticks(|v| (f32::from(v) + 32768.0) / 32767.5 - 1.0);
        state.thumbstick_no_deadzone = state.thumbstick_raw;
    }
}

/// The last known state of all controllers.
#[derive(Clone, Debug)]
pub struct Controls {
    /// left, right
    pub hands: [Hand; 2],
    pub pad: Option<Pad>,
    active: Active,
}

impl Default for Controls {
    fn default() -> Self {
        Self::new()
    }
}

impl Controls {
    /// Both hands count as connected until OpenXR can tell, which needs focus. A game that sees
    /// no Touch controller at its start may stay in pad mode.
    pub fn new() -> Self {
        let hand = Hand {
            connected: true,
            ..Default::default()
        };
        Self {
            hands: [hand; 2],
            pad: None,
            active: Active::default(),
        }
    }

    /// Without focus nothing is known about the hands, except which were connected last.
    pub fn release_hands(&mut self) {
        self.hands = self.hands.map(|hand| Hand {
            connected: hand.connected,
            ..Default::default()
        });
    }

    /// Call it after each refresh.
    pub fn update_active(&mut self, now: f64) {
        self.active.update(&self.hands, self.pad.as_ref(), now);
    }

    /// The controller type that the player used last, 0 for none.
    pub fn active(&self) -> u32 {
        self.active.current
    }

    /// The bits of `ovr_GetConnectedControllerTypes`.
    pub fn connected(&self) -> u32 {
        self.connected_hands() | bits([(self.pad.is_some(), abi::CONTROLLER_XBOX)])
    }

    fn connected_hands(&self) -> u32 {
        hand_mask(self.hands.map(|hand| hand.connected))
    }

    /// `ovr_GetInputState`. `real` says that the game may see input: it has focus or is invisible.
    pub fn read(&self, asked: i32, real: bool, now: f64) -> (OvrResult, InputState) {
        let mut state = InputState {
            time: now,
            ..Default::default()
        };
        let mut asked = asked as u32;
        if asked == abi::CONTROLLER_ACTIVE {
            asked = self.active();
            if asked == 0 {
                return (abi::SUCCESS_DEVICE_UNAVAILABLE, state);
            }
        }

        let hands = self.connected_hands();
        if !real {
            // Any type is right here, also one that does not exist.
            state.controller_type = if hands != 0 { hands } else { asked } as i32;
            return (abi::SUCCESS, state);
        }

        let found = match asked {
            abi::CONTROLLER_LTOUCH..=abi::CONTROLLER_TOUCH => {
                for (side, hand) in self.hands.iter().enumerate() {
                    if asked & hands & (1 << side) != 0 {
                        hand.write(side, &mut state);
                    }
                }
                asked & hands
            }
            abi::CONTROLLER_XBOX => {
                if let Some(pad) = &self.pad {
                    pad.write(&mut state);
                }
                asked & self.connected()
            }
            abi::CONTROLLER_REMOTE => 0,
            // `ovrControllerType_Object0` and `Object1` have no input.
            0x20 | 0x40 => asked,
            _ => return (abi::ERROR_INVALID_PARAMETER, state),
        };
        if found == 0 {
            return (abi::SUCCESS_DEVICE_UNAVAILABLE, state);
        }
        state.controller_type = found as i32;
        (abi::SUCCESS, state)
    }
}

/// Which controller the player uses.
#[derive(Clone, Debug, Default)]
struct Active {
    hands: [ActiveHand; 2],
    pad_buttons: u16,
    /// 0, a mask of hands, or the pad
    current: u32,
}

#[derive(Clone, Copy, Debug, Default)]
struct ActiveHand {
    active: bool,
    touched_since: Option<f64>,
    last_touched: f64,
    /// `Hand::strong` of the last update
    strong: u32,
}

impl Active {
    fn update(&mut self, hands: &[Hand; 2], pad: Option<&Pad>, now: f64) {
        let pad_buttons = pad.map_or(0, |pad| pad.buttons);
        if pad_buttons & !self.pad_buttons != 0 {
            self.current = abi::CONTROLLER_XBOX;
        }
        self.pad_buttons = pad_buttons;

        let mut used = false;
        for (side, hand) in hands.iter().enumerate() {
            used |= self.hands[side].update(hand, side, now);
        }

        // Hands that only go idle never take over from the pad.
        if used || self.current != abi::CONTROLLER_XBOX || pad.is_none() {
            self.current = hand_mask(self.hands.map(|hand| hand.active));
        }
    }
}

impl ActiveHand {
    /// True when the player starts to use the hand, or uses an input of it anew.
    fn update(&mut self, hand: &Hand, side: usize, now: f64) -> bool {
        if !hand.connected {
            *self = Self::default();
            return false;
        }
        let strong = hand.strong(side);
        let pressed = strong & !self.strong != 0;
        self.strong = strong;

        // The grip and the menu button have no touch bit, but they need a finger too.
        if strong != 0 || hand.touches() != 0 {
            self.last_touched = now;
            let since = *self.touched_since.get_or_insert(now);
            let started = !self.active && (strong != 0 || now - since >= TOUCH_TIME);
            self.active |= started;
            started || pressed
        } else {
            self.touched_since = None;
            self.active &= now - self.last_touched < IDLE_TIME;
            false
        }
    }
}

fn bits<const N: usize>(flags: [(bool, u32); N]) -> u32 {
    flags
        .into_iter()
        .filter(|(set, _)| *set)
        .fold(0, |bits, (_, bit)| bits | bit)
}

fn hand_mask([left, right]: [bool; 2]) -> u32 {
    bits([
        (left, abi::CONTROLLER_LTOUCH),
        (right, abi::CONTROLLER_RTOUCH),
    ])
}

/// The left hand has the bits of the right one, 8 places higher.
fn for_side(right: u32, side: usize) -> u32 {
    if side == 0 { right << 8 } else { right }
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

fn trigger_dead_zone(value: f32) -> f32 {
    ((value - TRIGGER_DEAD_ZONE) / (TRIGGER_FULL - TRIGGER_DEAD_ZONE)).clamp(0.0, 1.0)
}

/// Each axis is limited, but not the length: a corner stays a corner, as in the original.
fn stick_dead_zone(stick: Vector2f) -> Vector2f {
    let length = stick.x.hypot(stick.y);
    if length < STICK_DEAD_ZONE {
        return Vector2f::default();
    }
    let used = length.min(STICK_FULL) / STICK_FULL;
    let scale = (used - STICK_DEAD_ZONE) / (1.0 - STICK_DEAD_ZONE) / used;
    Vector2f {
        x: (stick.x * scale).clamp(-1.0, 1.0),
        y: (stick.y * scale).clamp(-1.0, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIVE: i32 = abi::CONTROLLER_ACTIVE as i32;
    const XBOX: i32 = abi::CONTROLLER_XBOX as i32;

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} is not {b}");
    }

    fn v2(x: f32, y: f32) -> Vector2f {
        Vector2f { x, y }
    }

    /// Both hands as they are after a read with focus and without a finger on them.
    fn sensed() -> Controls {
        let mut c = Controls::new();
        for hand in &mut c.hands {
            hand.sensed = true;
            hand.located = true;
        }
        c
    }

    /// The answer when only the time may be set.
    fn only_time(result: OvrResult, answer: (OvrResult, InputState)) {
        let time = InputState {
            time: 7.0,
            ..Default::default()
        };
        assert_eq!(answer, (result, time));
    }

    #[test]
    fn stick_dead_zone() {
        for (raw, expected) in [
            ((0.0, 0.0), (0.0, 0.0)),
            ((0.04, 0.0), (0.0, 0.0)),
            ((0.05, 0.0), (0.0013, 0.0)),
            ((0.5, 0.0), (0.475, 0.0)),
            ((0.3, -0.4), (0.285, -0.38)),
            ((0.975, 0.0), (0.975, 0.0)),
            ((1.0, 0.0), (1.0, 0.0)),
            ((0.8, 0.8), (0.8, 0.8)),
            ((f32::NAN, 0.5), (0.0, 0.475)),
        ] {
            let mut c = sensed();
            c.hands[1].stick = v2(raw.0, raw.1);
            let state = c.read(2, true, 0.0).1;
            near(state.thumbstick[1].x, expected.0);
            near(state.thumbstick[1].y, expected.1);
            let raw = v2(finite(raw.0), finite(raw.1));
            assert_eq!(state.thumbstick_raw[1], raw);
            assert_eq!(state.thumbstick_no_deadzone[1], raw);
        }
    }

    #[test]
    fn trigger_dead_zone() {
        for (raw, expected) in [
            (0.0, 0.0),
            (0.02, 0.0),
            (0.025, 0.0),
            (0.5, 0.5135),
            (0.7, 0.7297),
            (0.95, 1.0),
            (1.0, 1.0),
            (f32::INFINITY, 0.0),
        ] {
            let mut c = sensed();
            c.hands[0].index_trigger = raw;
            c.hands[1].hand_trigger = raw;
            let state = c.read(3, true, 0.0).1;
            near(state.index_trigger[0], expected);
            near(state.hand_trigger[1], expected);
            assert_eq!(state.index_trigger_raw, [finite(raw), 0.0]);
            assert_eq!(state.index_trigger_no_deadzone, [finite(raw), 0.0]);
            assert_eq!(state.hand_trigger_raw, [0.0, finite(raw)]);
            assert_eq!(state.hand_trigger_no_deadzone, [0.0, finite(raw)]);
        }
    }

    #[test]
    fn pad_axes() {
        for (value, dead, raw) in [
            (0, 0.0, 0.0),
            (8999, 0.0, 0.2746),
            (-8999, 0.0, -0.2746),
            (20000, 0.4628, 0.6104),
            (32767, 1.0, 1.0),
            (-32768, -1.0, -1.0),
        ] {
            let mut c = Controls::new();
            c.pad = Some(Pad {
                sticks: [[value, 0], [0, value]],
                ..Default::default()
            });
            let (result, state) = c.read(XBOX, true, 0.0);
            assert_eq!((result, state.controller_type), (abi::SUCCESS, XBOX));
            near(state.thumbstick[0].x, dead);
            near(state.thumbstick[1].y, dead);
            near(state.thumbstick_raw[0].x, raw);
            near(state.thumbstick_no_deadzone[1].y, raw);
            assert!(state.thumbstick[0].x.abs() <= 1.0);
        }
        let mut c = Controls::new();
        c.pad = Some(Pad {
            triggers: [30, 255],
            ..Default::default()
        });
        let state = c.read(XBOX, true, 0.0).1;
        assert_eq!(state.index_trigger, [0.0, 1.0]);
        near(state.index_trigger_raw[0], 30.0 / 255.0);
        near(state.index_trigger_no_deadzone[1], 1.0);
        c.pad = Some(Pad {
            triggers: [29, 75],
            ..Default::default()
        });
        assert_eq!(c.read(XBOX, true, 0.0).1.index_trigger, [0.0, 0.2]);
    }

    #[test]
    fn every_pad_button() {
        for (xinput, ovr) in [
            (0x0001, 0x1_0000),
            (0x0002, 0x2_0000),
            (0x0004, 0x4_0000),
            (0x0008, 0x8_0000),
            (0x0010, 0x10_0000),
            (0x0020, 0x20_0000),
            (0x0040, 0x400),
            (0x0080, 0x4),
            (0x0100, 0x800),
            (0x0200, 0x8),
            (0x1000, 0x1),
            (0x2000, 0x2),
            (0x4000, 0x100),
            (0x8000, 0x200),
        ] {
            let mut c = Controls::new();
            c.pad = Some(Pad {
                buttons: xinput,
                ..Default::default()
            });
            let state = c.read(XBOX, true, 0.0).1;
            assert_eq!((state.buttons, state.touches), (ovr, 0), "{xinput:#x}");
        }
    }

    #[test]
    fn every_hand_input_alone() {
        type Set = fn(&mut Hand);
        const POINTING: u32 = abi::TOUCH_RINDEX_POINTING;
        const THUMB_UP: u32 = abi::TOUCH_RTHUMB_UP;
        // As the right hand has them: buttons, touches.
        let inputs: [(Set, u32, u32); 14] = [
            (|_| (), 0, POINTING | THUMB_UP),
            (|h| h.lower = true, 1, 1 | POINTING),
            (|h| h.upper = true, 2, 2 | POINTING),
            (|h| h.stick_click = true, 4, 4 | POINTING),
            (|h| h.lower_touch = true, 0, 1 | POINTING),
            (|h| h.upper_touch = true, 0, 2 | POINTING),
            (|h| h.stick_touch = true, 0, 4 | POINTING),
            (|h| h.rest_touch = true, 0, 8 | POINTING),
            (|h| h.trigger_touch = true, 0, 0x10 | THUMB_UP),
            (|h| h.index_trigger = 1.0, 0, 0x10 | THUMB_UP),
            (|h| h.index_trigger = f32::NAN, 0, POINTING | THUMB_UP),
            (|h| h.hand_trigger = 1.0, 0, POINTING | THUMB_UP),
            (|h| h.stick = v2(0.0, -0.1), 0, 4 | POINTING),
            (|h| h.stick = v2(0.04, 0.0), 0, POINTING | THUMB_UP),
        ];
        for (index, (set, buttons, touches)) in inputs.into_iter().enumerate() {
            for (side, shift) in [(0, 8), (1, 0)] {
                let mut c = sensed();
                set(&mut c.hands[side]);
                let state = c.read(1 << side, true, 0.0).1;
                assert_eq!(state.buttons, buttons << shift, "input {index}");
                assert_eq!(state.touches, touches << shift, "input {index}");
            }
        }

        let mut c = sensed();
        c.hands[0].menu = true;
        assert_eq!(c.read(3, true, 0.0).1.buttons, abi::BUTTON_ENTER);
        // The right one is the system button, which games never see.
        c.hands[1].menu = true;
        assert_eq!(c.read(2, true, 0.0).1.buttons, 0);
    }

    #[test]
    fn only_the_asked_and_connected_hands_answer() {
        let mut c = sensed();
        for hand in &mut c.hands {
            hand.lower = true;
            hand.index_trigger = 1.0;
            hand.hand_trigger = 1.0;
            hand.stick = v2(1.0, 0.0);
        }
        let left = c.read(1, true, 7.0);
        assert_eq!((left.0, left.1.controller_type), (abi::SUCCESS, 1));
        assert_eq!((left.1.time, left.1.buttons), (7.0, abi::BUTTON_X));
        assert_eq!(left.1.index_trigger, [1.0, 0.0]);
        assert_eq!(left.1.hand_trigger_raw, [1.0, 0.0]);
        assert_eq!(left.1.thumbstick[1], v2(0.0, 0.0));
        assert_eq!(c.read(3, true, 7.0).1.controller_type, 3);

        c.hands[1].connected = false;
        assert_eq!(c.read(3, true, 7.0), left);
        only_time(abi::SUCCESS_DEVICE_UNAVAILABLE, c.read(2, true, 7.0));
        c.hands[0].connected = false;
        only_time(abi::SUCCESS_DEVICE_UNAVAILABLE, c.read(3, true, 7.0));
    }

    #[test]
    fn types() {
        let c = sensed();
        for asked in [0, 5, 7, 8, 0x13, 0x60, 0x80, -2] {
            only_time(abi::ERROR_INVALID_PARAMETER, c.read(asked, true, 7.0));
        }
        for asked in [4, XBOX, ACTIVE] {
            only_time(abi::SUCCESS_DEVICE_UNAVAILABLE, c.read(asked, true, 7.0));
        }
        for asked in [0x20, 0x40] {
            let state = InputState {
                time: 7.0,
                controller_type: asked,
                ..Default::default()
            };
            assert_eq!(c.read(asked, true, 7.0), (abi::SUCCESS, state));
        }
    }

    #[test]
    fn without_focus() {
        let mut c = sensed();
        c.hands[1].lower = true;
        c.pad = Some(Pad {
            buttons: 0x1000,
            ..Default::default()
        });
        let empty = |controller_type| {
            let state = InputState {
                time: 7.0,
                controller_type,
                ..Default::default()
            };
            (abi::SUCCESS, state)
        };
        for asked in [0, 1, 3, 4, 7, XBOX] {
            assert_eq!(c.read(asked, false, 7.0), empty(3));
        }
        only_time(abi::SUCCESS_DEVICE_UNAVAILABLE, c.read(ACTIVE, false, 7.0));
        c.hands[0].connected = false;
        assert_eq!(c.read(1, false, 7.0), empty(2));
        c.hands[1].connected = false;
        assert_eq!(c.read(4, false, 7.0), empty(4));
    }

    #[test]
    fn hands_without_data_make_no_gestures() {
        let empty = |c: &Controls| {
            let (result, state) = c.read(3, true, 0.0);
            assert_eq!((result, state.controller_type), (abi::SUCCESS, 3));
            assert_eq!((state.buttons, state.touches), (0, 0));
        };
        let mut c = Controls::new();
        empty(&c);

        c = sensed();
        assert_eq!(c.read(3, true, 0.0).1.touches, 0x6060);
        c.hands[0].lower = true;
        c.pad = Some(Pad {
            buttons: 0x1000,
            ..Default::default()
        });
        c.release_hands();
        empty(&c);
        assert!(!c.hands[0].located);
        assert_eq!(c.read(XBOX, true, 0.0).1.buttons, abi::BUTTON_A);
        assert_eq!(c.connected(), 0x13);

        // It does not bring a missing hand back.
        c.hands[0].connected = false;
        c.release_hands();
        assert_eq!(c.connected(), 0x12);
    }

    #[test]
    fn touch_makes_a_hand_active() {
        let mut c = sensed();
        c.update_active(0.0);
        assert_eq!(c.active(), 0);
        c.hands[0].rest_touch = true;
        c.update_active(1.0);
        c.update_active(1.25);
        assert_eq!(c.active(), 0);
        c.update_active(1.3125);
        assert_eq!(c.active(), 1);
        assert_eq!(c.read(ACTIVE, true, 0.0).1.controller_type, 1);

        c.hands[0].rest_touch = false;
        c.update_active(2.25);
        assert_eq!(c.active(), 1);
        c.update_active(2.3125);
        assert_eq!(c.active(), 0);

        // An interrupted touch starts again.
        c.hands[0].rest_touch = true;
        c.update_active(3.0);
        c.hands[0].rest_touch = false;
        c.update_active(3.2);
        c.hands[0].rest_touch = true;
        c.update_active(3.4);
        assert_eq!(c.active(), 0);
    }

    #[test]
    fn strong_input_makes_a_hand_active_at_once() {
        type Set = fn(&mut Hand);
        let inputs: [Set; 5] = [
            |h| h.lower = true,
            |h| h.menu = true,
            |h| h.index_trigger = 0.6,
            |h| h.hand_trigger = 0.6,
            |h| h.stick = v2(0.0, -0.6),
        ];
        for set in inputs {
            let mut c = sensed();
            set(&mut c.hands[0]);
            // Held, it keeps the hand active, also when no finger is felt.
            for now in [0.0, 1.0, 2.0, 3.0] {
                c.update_active(now);
                assert_eq!(c.active(), 1);
            }
            c.hands[0].connected = false;
            c.update_active(3.01);
            assert_eq!(c.active(), 0);
        }
        let mut c = sensed();
        c.hands[0].hand_trigger = 0.5;
        c.update_active(0.0);
        assert_eq!(c.active(), 0);
    }

    /// Both hands are active, the left one is put down at 0 s and the right one at 0.2 s.
    fn put_down() -> Controls {
        let mut c = sensed();
        c.hands[0].lower = true;
        c.hands[1].lower = true;
        c.update_active(0.0);
        assert_eq!(c.active(), 3);
        c.hands[0].lower = false;
        c.update_active(0.2);
        c.hands[1].lower = false;
        c.update_active(0.4);
        assert_eq!(c.active(), 3);
        c
    }

    #[test]
    fn idle_hands_do_not_take_over_from_the_pad() {
        let mut c = put_down();
        c.pad = Some(Pad::default());
        c.update_active(0.45);
        assert_eq!(c.active(), 3, "a pad without a button is not active");
        c.pad = Some(Pad {
            buttons: 0x1000,
            ..Default::default()
        });
        for now in [0.5, 0.9, 1.05, 1.15, 1.25, 2.0] {
            c.update_active(now);
            assert_eq!(c.active(), abi::CONTROLLER_XBOX, "at {now}");
        }
        c.hands[1].lower = true;
        c.update_active(2.1);
        assert_eq!(c.active(), 2);
        c.update_active(2.2);
        assert_eq!(c.active(), 2, "a held pad button is not a new one");
    }

    #[test]
    fn idle_hands_leave_one_by_one() {
        let mut c = put_down();
        for (now, active) in [(0.95, 3), (1.05, 2), (1.15, 2), (1.25, 0)] {
            c.update_active(now);
            assert_eq!(c.active(), active, "at {now}");
        }
    }

    #[test]
    fn held_trigger_does_not_take_over_from_the_pad() {
        let mut c = sensed();
        c.hands[1].index_trigger = 1.0;
        c.update_active(0.0);
        assert_eq!(c.active(), 2);
        c.pad = Some(Pad {
            buttons: 0x1000,
            ..Default::default()
        });
        for now in [0.1, 0.5, 2.0] {
            c.update_active(now);
            assert_eq!(c.active(), abi::CONTROLLER_XBOX);
        }
        // Pulled again, it does.
        c.hands[1].index_trigger = 0.3;
        c.update_active(2.1);
        assert_eq!(c.active(), abi::CONTROLLER_XBOX);
        c.hands[1].index_trigger = 0.8;
        c.update_active(2.2);
        assert_eq!(c.active(), 2);
    }

    #[test]
    fn missing_pad_gives_way_to_the_active_hands() {
        for (held, expected) in [(true, 2), (false, 0)] {
            let mut c = sensed();
            c.hands[1].lower = held;
            c.update_active(0.0);
            c.pad = Some(Pad {
                buttons: 0x1000,
                ..Default::default()
            });
            c.update_active(0.1);
            assert_eq!(c.active(), abi::CONTROLLER_XBOX);
            c.pad = None;
            c.update_active(0.2);
            assert_eq!(c.active(), expected);
        }
    }

    #[test]
    fn sizes() {
        for (minor, size) in [
            (0, 0x34),
            (6, 0x34),
            (7, 0x54),
            (10, 0x54),
            (11, 0x78),
            (64, 0x78),
        ] {
            assert_eq!(state_size(minor), size, "minor {minor}");
        }
    }
}
