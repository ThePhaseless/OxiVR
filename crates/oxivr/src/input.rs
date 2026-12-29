//! Controllers: the OpenXR actions, one snapshot of all inputs, and vibration.
//!
//! `ovr_WaitToBeginFrame` takes the snapshot once per frame. A question of the game takes a new one
//! only when it is older than a frame, so a game that sends no frames still sees new input.
#![cfg(windows)]

use std::ffi::CString;
use std::ptr;
use std::sync::MutexGuard;

use openxr_sys::{self as sys, Handle};
use oxivr_core::abi::{ERROR_SERVICE_ERROR, LOG_INFO, Vector2f};
use oxivr_core::controls::{Controls, Hand};
use oxivr_core::haptics::{HandHaptics, PadPulse, Pulse};

use crate::guard::{OvrError, Result};
use crate::log;
use crate::pad::Pads;
use crate::session::{Link, Session};
use crate::xr::{Xr, call, fixed_name, now, raw_call};
use crate::{changed, debug};

/// `aim` is the point that the controller points from. LibOVR's hand lies this far behind it,
/// in metres.
const HAND_BEHIND_AIM: f32 = 0.055;

/// The type of an action and where its value goes.
#[derive(Clone, Copy)]
enum Kind {
    Pose,
    Haptic,
    Button(fn(&mut Hand) -> &mut bool),
    Axis(fn(&mut Hand) -> &mut f32),
    Stick,
}

struct Action {
    name: &'static str,
    label: &'static str,
    kind: Kind,
    /// Paths below `/user/hand/left` and `/user/hand/right`; an empty one has no binding.
    touch: [&'static str; 2],
    simple: [&'static str; 2],
}

const fn action(
    name: &'static str,
    label: &'static str,
    kind: Kind,
    touch: [&'static str; 2],
    simple: [&'static str; 2],
) -> Action {
    Action {
        name,
        label,
        kind,
        touch,
        simple,
    }
}

const NONE: [&str; 2] = [""; 2];

const SIDES: [&str; 2] = ["left", "right"];

const HAND_POSE: usize = 0;
const HAPTIC: usize = 1;
const INDEX_TRIGGER: usize = 2;

#[rustfmt::skip]
const ACTIONS: [Action; 14] = [
    action("hand_pose", "Hand pose", Kind::Pose,
        ["/input/aim/pose"; 2], ["/input/aim/pose"; 2]),
    action("haptic", "Vibration", Kind::Haptic,
        ["/output/haptic"; 2], ["/output/haptic"; 2]),
    action("index_trigger", "Index trigger", Kind::Axis(|hand| &mut hand.index_trigger),
        ["/input/trigger/value"; 2], ["/input/select/click"; 2]),
    action("hand_trigger", "Hand trigger", Kind::Axis(|hand| &mut hand.hand_trigger),
        ["/input/squeeze/value"; 2], NONE),
    action("thumbstick", "Thumbstick", Kind::Stick,
        ["/input/thumbstick"; 2], NONE),
    action("thumbstick_click", "Thumbstick press", Kind::Button(|hand| &mut hand.stick_click),
        ["/input/thumbstick/click"; 2], NONE),
    action("thumbstick_touch", "Thumbstick touch", Kind::Button(|hand| &mut hand.stick_touch),
        ["/input/thumbstick/touch"; 2], NONE),
    action("lower", "Button X or A", Kind::Button(|hand| &mut hand.lower),
        ["/input/x/click", "/input/a/click"], NONE),
    action("lower_touch", "Button X or A touch", Kind::Button(|hand| &mut hand.lower_touch),
        ["/input/x/touch", "/input/a/touch"], NONE),
    action("upper", "Button Y or B", Kind::Button(|hand| &mut hand.upper),
        ["/input/y/click", "/input/b/click"], NONE),
    action("upper_touch", "Button Y or B touch", Kind::Button(|hand| &mut hand.upper_touch),
        ["/input/y/touch", "/input/b/touch"], NONE),
    action("menu", "Menu", Kind::Button(|hand| &mut hand.menu),
        ["/input/menu/click", ""], ["/input/menu/click"; 2]),
    action("trigger_touch", "Index trigger touch", Kind::Button(|hand| &mut hand.trigger_touch),
        ["/input/trigger/touch"; 2], NONE),
    action("thumbrest_touch", "Thumb rest touch", Kind::Button(|hand| &mut hand.rest_touch),
        ["/input/thumbrest/touch"; 2], NONE),
];

/// Exists once per `XrInstance`; `xrDestroyInstance` destroys it.
#[derive(Clone, Copy, Debug)]
pub struct Input {
    action_set: sys::ActionSet,
    /// In the order of `ACTIONS`.
    actions: [sys::Action; ACTIONS.len()],
    /// `/user/hand/left` and `/user/hand/right`
    hands: [sys::Path; 2],
}

impl Input {
    /// Call it directly after `xrCreateInstance`. OpenXR refuses new actions and bindings for good
    /// once the action set was attached to any session, also to one that is already destroyed.
    pub fn create(xr: &Xr) -> Result<Self> {
        let hands = [xr.path(c"/user/hand/left")?, xr.path(c"/user/hand/right")?];

        let info = sys::ActionSetCreateInfo {
            ty: sys::ActionSetCreateInfo::TYPE,
            next: ptr::null(),
            action_set_name: fixed_name("game"),
            localized_action_set_name: fixed_name("Game"),
            priority: 0,
        };
        let mut action_set = sys::ActionSet::NULL;
        call("xrCreateActionSet", || unsafe {
            (xr.functions.create_action_set)(xr.instance, &info, &mut action_set)
        })?;

        let mut actions = [sys::Action::NULL; ACTIONS.len()];
        for (out, action) in actions.iter_mut().zip(&ACTIONS) {
            let info = sys::ActionCreateInfo {
                ty: sys::ActionCreateInfo::TYPE,
                next: ptr::null(),
                action_name: fixed_name(action.name),
                action_type: match action.kind {
                    Kind::Pose => sys::ActionType::POSE_INPUT,
                    Kind::Haptic => sys::ActionType::VIBRATION_OUTPUT,
                    Kind::Button(_) => sys::ActionType::BOOLEAN_INPUT,
                    Kind::Axis(_) => sys::ActionType::FLOAT_INPUT,
                    Kind::Stick => sys::ActionType::VECTOR2F_INPUT,
                },
                count_subaction_paths: hands.len() as u32,
                subaction_paths: hands.as_ptr(),
                localized_action_name: fixed_name(action.label),
            };
            call("xrCreateAction", || unsafe {
                (xr.functions.create_action)(action_set, &info, out)
            })?;
        }

        for (profile, paths) in [
            (
                c"/interaction_profiles/oculus/touch_controller",
                ACTIONS.map(|action| action.touch),
            ),
            (
                c"/interaction_profiles/khr/simple_controller",
                ACTIONS.map(|action| action.simple),
            ),
        ] {
            let mut bindings = Vec::new();
            for (&action, paths) in actions.iter().zip(paths) {
                for (hand, path) in SIDES.into_iter().zip(paths) {
                    if path.is_empty() {
                        continue;
                    }
                    let path = CString::new(format!("/user/hand/{hand}{path}"))
                        .map_err(|e| OvrError::new(ERROR_SERVICE_ERROR, e.to_string()))?;
                    bindings.push(sys::ActionSuggestedBinding {
                        action,
                        binding: xr.path(&path)?,
                    });
                }
            }
            let info = sys::InteractionProfileSuggestedBinding {
                ty: sys::InteractionProfileSuggestedBinding::TYPE,
                next: ptr::null(),
                interaction_profile: xr.path(profile)?,
                count_suggested_bindings: bindings.len() as u32,
                suggested_bindings: bindings.as_ptr(),
            };
            call("xrSuggestInteractionProfileBindings", || unsafe {
                (xr.functions.suggest_interaction_profile_bindings)(xr.instance, &info)
            })?;
        }
        Ok(Self {
            action_set,
            actions,
            hands,
        })
    }

    /// The part that each new session needs once. Returns the spaces of both hands.
    pub fn attach(&self, xr: &Xr, session: sys::Session) -> Result<[sys::Space; 2]> {
        let info = sys::SessionActionSetsAttachInfo {
            ty: sys::SessionActionSetsAttachInfo::TYPE,
            next: ptr::null(),
            count_action_sets: 1,
            action_sets: &self.action_set,
        };
        call("xrAttachSessionActionSets", || unsafe {
            (xr.functions.attach_session_action_sets)(session, &info)
        })?;
        // OpenXR then also gives the velocity of the moved point.
        let mut hand_in_aim = sys::Posef::IDENTITY;
        hand_in_aim.position.z = HAND_BEHIND_AIM;
        let mut spaces = [sys::Space::NULL; 2];
        for (space, hand) in spaces.iter_mut().zip(self.hands) {
            let info = sys::ActionSpaceCreateInfo {
                ty: sys::ActionSpaceCreateInfo::TYPE,
                next: ptr::null(),
                action: self.actions[HAND_POSE],
                subaction_path: hand,
                pose_in_action_space: hand_in_aim,
            };
            call("xrCreateActionSpace", || unsafe {
                (xr.functions.create_action_space)(session, &info, space)
            })?;
        }
        Ok(spaces)
    }

    /// Asks the runtime for the new state of all actions. `false`: the session has no focus.
    fn sync(&self, xr: &Xr, session: sys::Session) -> Result<bool> {
        let active = sys::ActiveActionSet {
            action_set: self.action_set,
            subaction_path: sys::Path::NULL,
        };
        let info = sys::ActionsSyncInfo {
            ty: sys::ActionsSyncInfo::TYPE,
            next: ptr::null(),
            count_active_action_sets: 1,
            active_action_sets: &active,
        };
        let result = call("xrSyncActions", || unsafe {
            (xr.functions.sync_actions)(session, &info)
        })?;
        Ok(result == sys::Result::SUCCESS)
    }

    /// Reads one action of one hand after `sync` into its field. The result is `isActive`.
    fn read(
        &self,
        xr: &Xr,
        session: sys::Session,
        side: usize,
        index: usize,
        hand: &mut Hand,
    ) -> Result<bool> {
        let info = sys::ActionStateGetInfo {
            ty: sys::ActionStateGetInfo::TYPE,
            next: ptr::null(),
            action: self.actions[index],
            subaction_path: self.hands[side],
        };
        let zero = sys::Time::from_nanos(0);
        let active = match ACTIONS[index].kind {
            // It has no state.
            Kind::Haptic => sys::FALSE,
            Kind::Pose => {
                let mut state = sys::ActionStatePose {
                    ty: sys::ActionStatePose::TYPE,
                    next: ptr::null_mut(),
                    is_active: sys::FALSE,
                };
                call("xrGetActionStatePose", || unsafe {
                    (xr.functions.get_action_state_pose)(session, &info, &mut state)
                })?;
                state.is_active
            }
            Kind::Button(field) => {
                let mut state = sys::ActionStateBoolean {
                    ty: sys::ActionStateBoolean::TYPE,
                    next: ptr::null_mut(),
                    current_state: sys::FALSE,
                    changed_since_last_sync: sys::FALSE,
                    last_change_time: zero,
                    is_active: sys::FALSE,
                };
                call("xrGetActionStateBoolean", || unsafe {
                    (xr.functions.get_action_state_boolean)(session, &info, &mut state)
                })?;
                *field(hand) = state.current_state == sys::TRUE;
                state.is_active
            }
            Kind::Axis(field) => {
                let mut state = sys::ActionStateFloat {
                    ty: sys::ActionStateFloat::TYPE,
                    next: ptr::null_mut(),
                    current_state: 0.0,
                    changed_since_last_sync: sys::FALSE,
                    last_change_time: zero,
                    is_active: sys::FALSE,
                };
                call("xrGetActionStateFloat", || unsafe {
                    (xr.functions.get_action_state_float)(session, &info, &mut state)
                })?;
                *field(hand) = state.current_state;
                state.is_active
            }
            Kind::Stick => {
                let mut state = sys::ActionStateVector2f {
                    ty: sys::ActionStateVector2f::TYPE,
                    next: ptr::null_mut(),
                    current_state: Default::default(),
                    changed_since_last_sync: sys::FALSE,
                    last_change_time: zero,
                    is_active: sys::FALSE,
                };
                call("xrGetActionStateVector2f", || unsafe {
                    (xr.functions.get_action_state_vector2f)(session, &info, &mut state)
                })?;
                hand.stick = Vector2f {
                    x: state.current_state.x,
                    y: state.current_state.y,
                };
                state.is_active
            }
        };
        Ok(active == sys::TRUE)
    }

    fn play(&self, xr: &Xr, session: sys::Session, side: usize, pulse: Pulse) -> Result<()> {
        let info = sys::HapticActionInfo {
            ty: sys::HapticActionInfo::TYPE,
            next: ptr::null(),
            action: self.actions[HAPTIC],
            subaction_path: self.hands[side],
        };
        match pulse {
            Pulse::Stop => call("xrStopHapticFeedback", || unsafe {
                (xr.functions.stop_haptic_feedback)(session, &info)
            })
            .map(drop),
            Pulse::Play {
                amplitude,
                frequency,
                seconds,
            } => {
                if debug::is_on() {
                    let side = SIDES[side];
                    debug::value(format!("xrApplyHapticFeedback {side} amplitude"), amplitude);
                }
                let vibration = sys::HapticVibration {
                    ty: sys::HapticVibration::TYPE,
                    next: ptr::null(),
                    duration: sys::Duration::from_nanos((seconds * 1e9).round() as i64),
                    frequency,
                    amplitude,
                };
                call("xrApplyHapticFeedback", || unsafe {
                    (xr.functions.apply_haptic_feedback)(
                        session,
                        &info,
                        (&raw const vibration).cast(),
                    )
                })
                .map(drop)
            }
        }
    }

    /// The interaction profiles of both hands, for the debug mode. An error is only a text, because
    /// the game must not hear of a question that is not its own.
    pub fn profiles(&self, xr: &Xr, session: sys::Session) -> [String; 2] {
        self.hands.map(|hand| {
            let mut state = sys::InteractionProfileState {
                ty: sys::InteractionProfileState::TYPE,
                next: ptr::null_mut(),
                interaction_profile: sys::Path::NULL,
            };
            let result = raw_call("xrGetCurrentInteractionProfile", || unsafe {
                (xr.functions.get_current_interaction_profile)(session, hand, &mut state)
            });
            if result.into_raw() < 0 {
                return format!("{result:?}");
            }
            xr.path_text(state.interaction_profile)
        })
    }
}

/// What the runtime says about one hand, for the debug mode.
fn note_hand(side: &str, hand: &Hand, active: &[bool; ACTIONS.len()]) {
    let names: Vec<_> = ACTIONS
        .iter()
        .zip(active)
        .filter_map(|(action, &active)| active.then_some(action.name))
        .collect();
    // These may change in every frame.
    let digital = Hand {
        index_trigger: 0.0,
        hand_trigger: 0.0,
        stick: Vector2f::default(),
        ..*hand
    };
    let name = format!("xrGetActionState {side}");
    changed!(name, "active {names:?}, {digital:?}");
    for (what, value) in [
        ("index_trigger", hand.index_trigger),
        ("hand_trigger", hand.hand_trigger),
        ("thumbstick x", hand.stick.x),
        ("thumbstick y", hand.stick.y),
    ] {
        debug::value(format!("{name} {what}"), value);
    }
}

/// The snapshot of all controllers and their vibration.
#[derive(Default)]
pub struct Controllers {
    pub state: Controls,
    pub hands: [HandHaptics; 2],
    pub pad: PadPulse,
    pads: Pads,
    /// When the snapshot was taken, in LibOVR seconds.
    synced: f64,
}

impl Controllers {
    /// The one test whether a hand can be located. One that cannot must not be.
    ///
    /// The focus counts too: without it the space of a hand may still be located, because that
    /// depends only on the last `xrSyncActions`, but LibOVR shows no hands without input focus.
    pub fn located(&self, session: &Session) -> [bool; 2] {
        let focus = session.tracker().has_focus();
        self.state.hands.map(|hand| focus && hand.located)
    }

    /// The motors of the pad run until somebody stops them, so every path that the game calls
    /// often comes here.
    pub fn end_pad_pulse(&mut self, now: f64) {
        if self.pad.expired(now) {
            self.pads.stop();
        }
    }

    pub fn stop_haptics(&mut self) {
        self.hands = Default::default();
        if self.pad.reset() {
            self.pads.stop();
        }
    }

    pub fn focus_lost(&mut self) {
        self.state.release_hands();
        self.stop_haptics();
    }

    fn refresh(&mut self, session: &Session, link: &Link) {
        let now = now();
        self.synced = now;
        let before = self.state.connected();

        // A statement of its own, so its lock ends before `watch` may need it.
        let focus = session.tracker().has_focus();
        // Every error is in the log and means "no input".
        let synced = focus
            && session
                .watch(session.input.sync(&session.xr, link.session))
                .unwrap_or(false);
        changed!("xrSyncActions", "focus {focus}, synced {synced}");
        if synced {
            for (side, out) in self.state.hands.iter_mut().enumerate() {
                let mut hand = Hand {
                    sensed: true,
                    ..Default::default()
                };
                let mut active = [false; ACTIONS.len()];
                for (index, active) in active.iter_mut().enumerate() {
                    let result =
                        session
                            .input
                            .read(&session.xr, link.session, side, index, &mut hand);
                    *active = session.watch(result).unwrap_or(false);
                }
                hand.located = active[HAND_POSE];
                hand.connected = active[HAND_POSE] || active[INDEX_TRIGGER];
                *out = hand;
                if debug::is_on() {
                    note_hand(SIDES[side], &hand, &active);
                }
            }
        } else {
            self.state.release_hands();
        }

        self.state.pad = self.pads.read(now);
        self.end_pad_pulse(now);
        self.state.update_active(now);

        let connected = self.state.connected();
        if connected != before {
            log::write(
                LOG_INFO,
                &format!("connected controllers: {before:#x} -> {connected:#x}"),
            );
        }
    }
}

/// Takes a new snapshot.
pub fn refresh(session: &Session, link: &Link) {
    session.controllers.lock().unwrap().refresh(session, link);
}

/// The snapshot, not older than one frame.
pub fn controllers<'a>(session: &'a Session, link: &Link) -> MutexGuard<'a, Controllers> {
    let mut controllers = session.controllers.lock().unwrap();
    if now() - controllers.synced >= session.info.period {
        controllers.refresh(session, link);
    }
    controllers
}

/// Sends the vibration for the frame that has just ended. `period` is the length of a frame.
pub fn vibrate(session: &Session, link: &Link, period: f64) {
    let mut controllers = session.controllers.lock().unwrap();
    // The runtime ends the vibration of a session without focus by itself.
    if !session.tracker().has_focus() {
        controllers.stop_haptics();
        return;
    }
    let now = now();
    for (side, hand) in controllers.hands.iter_mut().enumerate() {
        if let Some(pulse) = hand.next(now, period) {
            // The error is in the log; a lost pulse must not stop the game.
            let _ = session.watch(session.input.play(&session.xr, link.session, side, pulse));
        }
    }
    if let Some(motors) = controllers.pad.due(now) {
        controllers.pads.set(motors);
    }
    controllers.end_pad_pulse(now);
}
