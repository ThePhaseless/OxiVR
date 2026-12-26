//! Controllers: one pose action for both hands.
#![cfg(windows)]

use std::ptr;

use openxr_sys::{self as sys, Handle};

use crate::guard::Result;
use crate::session::{Link, Session};
use crate::xr::{Xr, check, fixed_name};

/// Exists once per `XrInstance`; `xrDestroyInstance` destroys it.
#[derive(Clone, Copy, Debug)]
pub struct Input {
    action_set: sys::ActionSet,
    hand_pose: sys::Action,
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
        check("xrCreateActionSet", unsafe {
            (xr.functions.create_action_set)(xr.instance, &info, &mut action_set)
        })?;

        let info = sys::ActionCreateInfo {
            ty: sys::ActionCreateInfo::TYPE,
            next: ptr::null(),
            action_name: fixed_name("hand_pose"),
            action_type: sys::ActionType::POSE_INPUT,
            count_subaction_paths: hands.len() as u32,
            subaction_paths: hands.as_ptr(),
            localized_action_name: fixed_name("Hand pose"),
        };
        let mut hand_pose = sys::Action::NULL;
        check("xrCreateAction", unsafe {
            (xr.functions.create_action)(action_set, &info, &mut hand_pose)
        })?;

        let bindings = [
            xr.path(c"/user/hand/left/input/aim/pose")?,
            xr.path(c"/user/hand/right/input/aim/pose")?,
        ]
        .map(|binding| sys::ActionSuggestedBinding {
            action: hand_pose,
            binding,
        });
        for profile in [
            c"/interaction_profiles/oculus/touch_controller",
            c"/interaction_profiles/khr/simple_controller",
        ] {
            let info = sys::InteractionProfileSuggestedBinding {
                ty: sys::InteractionProfileSuggestedBinding::TYPE,
                next: ptr::null(),
                interaction_profile: xr.path(profile)?,
                count_suggested_bindings: bindings.len() as u32,
                suggested_bindings: bindings.as_ptr(),
            };
            check("xrSuggestInteractionProfileBindings", unsafe {
                (xr.functions.suggest_interaction_profile_bindings)(xr.instance, &info)
            })?;
        }
        Ok(Self {
            action_set,
            hand_pose,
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
        check("xrAttachSessionActionSets", unsafe {
            (xr.functions.attach_session_action_sets)(session, &info)
        })?;
        let mut spaces = [sys::Space::NULL; 2];
        for (space, hand) in spaces.iter_mut().zip(self.hands) {
            let info = sys::ActionSpaceCreateInfo {
                ty: sys::ActionSpaceCreateInfo::TYPE,
                next: ptr::null(),
                action: self.hand_pose,
                subaction_path: hand,
                pose_in_action_space: sys::Posef::IDENTITY,
            };
            check("xrCreateActionSpace", unsafe {
                (xr.functions.create_action_space)(session, &info, space)
            })?;
        }
        Ok(spaces)
    }

    /// Reads the controllers; once per frame of a running session. A session without focus is not
    /// an error.
    pub fn sync(&self, xr: &Xr, session: sys::Session) -> Result<()> {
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
        check("xrSyncActions", unsafe {
            (xr.functions.sync_actions)(session, &info)
        })
    }
}

/// The one test whether a hand is there. A hand that is not there must not be located.
///
/// It needs both parts:
///
/// - Without focus OpenXR makes only action states inactive. The space of the hand may still be
///   located, because it depends only on the last `xrSyncActions`. LibOVR shows no hands without
///   input focus.
/// - `isActive` changes only in `xrSyncActions`, which only a running frame loop calls. A game
///   that stops sending frames without focus would keep an old "active". The tracker knows the
///   focus from the events.
pub fn hand_active(session: &Session, link: &Link, hand: usize) -> bool {
    if !session.tracker().has_focus() {
        return false;
    }
    let info = sys::ActionStateGetInfo {
        ty: sys::ActionStateGetInfo::TYPE,
        next: ptr::null(),
        action: session.input.hand_pose,
        subaction_path: session.input.hands[hand],
    };
    let mut state = sys::ActionStatePose {
        ty: sys::ActionStatePose::TYPE,
        next: ptr::null_mut(),
        is_active: sys::FALSE,
    };
    // A failed call is in the log and means "not there".
    let result = check("xrGetActionStatePose", unsafe {
        (session.xr.functions.get_action_state_pose)(link.session, &info, &mut state)
    });
    session.watch(result).is_ok() && state.is_active == sys::TRUE
}
