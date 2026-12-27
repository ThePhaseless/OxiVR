//! The OpenXR session state as the DLL sees it, and what a game may know about it.
//!
//! `is_visible` is more than "the picture is visible". Many games send frames only while LibOVR
//! says `IsVisible`, and an OpenXR session becomes visible only after it got frames. So the answer
//! is yes for as long as the session still needs frames to start.

use crate::abi::SessionStatus;

/// `XrSessionState`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Idle,
    Ready,
    Synchronized,
    Visible,
    Focused,
    Stopping,
    LossPending,
    Exiting,
}

/// Each `ovr_Create` gets a new one; it outlives the change from probe to game session.
#[derive(Debug)]
pub struct SessionTracker {
    /// Raw session handle, 0 = none.
    current: u64,
    state: SessionState,
    running: bool,
    /// The session was visible since its last `Ready`.
    reached_visible: bool,
    frame_accepted: bool,
    invisible: bool,
    lost: bool,
    /// `is_visible` at the moment of the loss.
    visible_at_loss: bool,
    /// The headset is on somebody's head, as far as the runtime said.
    worn: bool,
    should_quit: bool,
}

impl SessionTracker {
    /// `invisible`: the game started with `ovrInit_Invisible`.
    pub fn new(invisible: bool) -> Self {
        Self {
            current: 0,
            state: SessionState::Idle,
            running: false,
            reached_visible: false,
            frame_accepted: false,
            invisible,
            lost: false,
            visible_at_loss: false,
            worn: true,
            should_quit: false,
        }
    }

    /// Handle 0 means that no session exists.
    pub fn replace_session(&mut self, handle: u64) {
        self.current = handle;
        self.state = SessionState::Idle;
        self.running = false;
        self.reached_visible = false;
    }

    /// Events of a session that was replaced may still come.
    pub fn is_current(&self, handle: u64) -> bool {
        handle == self.current
    }

    pub fn on_event(&mut self, handle: u64, state: SessionState) {
        if !self.is_current(handle) {
            return;
        }
        if state == SessionState::LossPending {
            // Before the new state is stored, because it reads the old one.
            self.set_lost();
        }
        self.state = state;
        match state {
            SessionState::Ready => {
                self.reached_visible = false;
                // What was known belongs to the time before the stop, and OpenXR counts an unknown
                // user as present. The event after `xrBeginSession` tells the truth.
                self.worn = true;
            }
            SessionState::Visible | SessionState::Focused => self.reached_visible = true,
            // Final: a loss may follow, and the player still wants the game to end.
            SessionState::Exiting => self.should_quit = true,
            _ => {}
        }
    }

    /// The caller must call `xrBeginSession`.
    pub fn must_begin(&self) -> bool {
        self.state == SessionState::Ready && !self.running && !self.lost
    }

    /// The caller must call `xrEndSession`.
    pub fn must_end(&self) -> bool {
        self.state == SessionState::Stopping && self.running && !self.lost
    }

    /// `xrBeginSession` succeeded.
    pub fn begun(&mut self) {
        self.running = true;
    }

    /// `xrEndSession` was called; a failed call ends the session too.
    pub fn ended(&mut self) {
        self.running = false;
        // A `Ready` for the restart may already be here and never comes again.
        if self.state == SessionState::Stopping {
            self.state = SessionState::Idle;
        }
    }

    /// `xrEndFrame` succeeded in the game session. Not for dropped frames or the probe's frame.
    pub fn frame_accepted(&mut self) {
        self.frame_accepted = true;
    }

    /// The display is lost for good; nothing clears it.
    pub fn set_lost(&mut self) {
        if !self.lost {
            self.visible_at_loss = self.is_visible();
            self.lost = true;
        }
    }

    pub fn is_lost(&self) -> bool {
        self.lost
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    /// Between `xrBeginSession` and `xrEndSession`.
    pub fn running(&self) -> bool {
        self.running
    }

    pub fn has_focus(&self) -> bool {
        self.state == SessionState::Focused && !self.lost
    }

    /// The runtime said whether somebody wears the headset.
    pub fn user_present(&mut self, handle: u64, present: bool) {
        if self.is_current(handle) {
            self.worn = present;
        }
    }

    /// `ovr_GetSessionStatus`. `headset`: a headset is there now, also after a loss.
    pub fn status(&self, headset: bool) -> SessionStatus {
        // A session in `Ready` still needs frames, and the runtime may report no change of the
        // presence before the first one. After a loss nobody reports it any more, and a game that
        // waits for it would never make the frame call that tells it of the loss.
        let mounted = self.worn || self.lost || self.state == SessionState::Ready;
        SessionStatus {
            visible: self.is_visible().into(),
            present: headset.into(),
            mounted: (headset && mounted).into(),
            display_lost: self.lost.into(),
            should_quit: self.should_quit.into(),
            input_focus: self.has_focus().into(),
            overlay_present: (self.state == SessionState::Visible && !self.lost).into(),
            // Only Meta's app sets these two.
            should_recenter: 0,
            depth_requested: 0,
        }
    }

    /// `ovrSessionStatus::IsVisible`
    pub fn is_visible(&self) -> bool {
        use SessionState::*;
        match self.state {
            // A game that sends frames only while visible learns of the loss from the code of its
            // next frame.
            _ if self.lost => !self.invisible || self.visible_at_loss,
            Exiting | LossPending => false,
            Visible | Focused => true,
            _ if self.invisible => false,
            _ if !self.frame_accepted => true,
            Ready => true,
            Synchronized => !self.reached_visible,
            Idle | Stopping => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SessionState::*;
    use super::*;

    const GAME: u64 = 5;

    /// A tracker whose session got these states and was begun at the first `Ready`.
    fn after(invisible: bool, accepted: bool, states: &[SessionState]) -> SessionTracker {
        let mut tracker = SessionTracker::new(invisible);
        tracker.replace_session(GAME);
        for &state in states {
            tracker.on_event(GAME, state);
            if tracker.must_begin() {
                tracker.begun();
            }
        }
        if accepted {
            tracker.frame_accepted();
        }
        tracker
    }

    #[test]
    fn is_visible_table() {
        // invisible, a frame was accepted, states, result
        let rows: &[(bool, bool, &[SessionState], bool)] = &[
            (false, false, &[Exiting], false),
            (false, false, &[LossPending], true),
            (false, true, &[Ready, Visible], true),
            (false, true, &[Ready, Focused], true),
            (true, false, &[Ready, Visible], true),
            (true, false, &[Ready, Focused], true),
            (true, false, &[], false),
            (true, false, &[Ready], false),
            (true, true, &[Ready, Synchronized], false),
            (false, false, &[], true),
            (false, false, &[Ready], true),
            (false, false, &[Ready, Synchronized], true),
            (false, false, &[Ready, Visible, Synchronized], true),
            (false, false, &[Ready, Stopping], true),
            (false, true, &[Ready], true),
            (false, true, &[Ready, Synchronized], true),
            (false, true, &[Ready, Visible, Synchronized], false),
            (false, true, &[Ready, Focused, Synchronized], false),
            (false, true, &[Ready, Synchronized, Stopping], false),
            (false, true, &[], false),
        ];
        for &(invisible, accepted, states, expected) in rows {
            let tracker = after(invisible, accepted, states);
            assert_eq!(
                tracker.is_visible(),
                expected,
                "invisible {invisible}, accepted {accepted}, {states:?}"
            );
        }
    }

    #[test]
    fn normal_start_is_visible_all_the_time() {
        let mut tracker = SessionTracker::new(false);
        assert!(tracker.is_visible());

        // The probe session: begun, but its empty frame is not a frame of the game.
        tracker.replace_session(1);
        assert!(tracker.is_visible());
        tracker.on_event(1, Ready);
        tracker.begun();
        tracker.on_event(1, Synchronized);
        assert!(tracker.is_visible());
        tracker.replace_session(0);
        assert!(tracker.is_visible());

        // The game session; `Ready` comes late.
        tracker.replace_session(GAME);
        assert!(tracker.is_visible() && !tracker.must_begin() && !tracker.running());
        tracker.on_event(GAME, Idle);
        assert!(tracker.is_visible() && !tracker.must_begin());
        tracker.on_event(GAME, Ready);
        assert!(tracker.is_visible() && tracker.must_begin());
        tracker.begun();
        assert!(tracker.is_visible() && !tracker.must_begin() && tracker.running());
        tracker.frame_accepted();
        assert!(tracker.is_visible());
        for state in [Synchronized, Visible, Focused] {
            tracker.on_event(GAME, state);
            assert!(tracker.is_visible(), "{state:?}");
        }
    }

    #[test]
    fn stop_and_restart() {
        let mut tracker = after(false, true, &[Ready, Synchronized, Visible, Focused]);
        assert!(tracker.is_visible() && !tracker.must_end());
        tracker.on_event(GAME, Visible);
        tracker.on_event(GAME, Synchronized);
        assert!(!tracker.is_visible());
        tracker.on_event(GAME, Stopping);
        assert!(!tracker.is_visible() && tracker.must_end());
        tracker.ended();
        assert!(!tracker.is_visible() && !tracker.must_end() && !tracker.running());
        assert_eq!(tracker.state(), Idle);
        tracker.on_event(GAME, Idle);
        assert!(!tracker.is_visible() && !tracker.must_begin());

        tracker.on_event(GAME, Ready);
        assert!(tracker.is_visible() && tracker.must_begin());
        tracker.begun();
        assert!(tracker.is_visible());
        // Again visible before the first `Visible`: the runtime needs frames to get there.
        for state in [Synchronized, Visible, Focused] {
            tracker.on_event(GAME, state);
            assert!(tracker.is_visible(), "{state:?}");
        }
    }

    #[test]
    fn ready_before_ended_is_kept() {
        let mut tracker = after(false, true, &[Ready, Visible, Stopping]);
        tracker.on_event(GAME, Idle);
        tracker.on_event(GAME, Ready);
        assert!(!tracker.must_begin(), "the session still runs");
        tracker.ended();
        assert!(tracker.must_begin());
        assert!(tracker.is_visible());
    }

    #[test]
    fn ready_directly_after_replace_session() {
        let mut tracker = SessionTracker::new(false);
        tracker.replace_session(GAME);
        tracker.on_event(GAME, Ready);
        assert!(tracker.must_begin());
        // `begun` does not overwrite a state that came during `xrBeginSession`.
        tracker.on_event(GAME, Synchronized);
        tracker.begun();
        assert_eq!(tracker.state(), Synchronized);
    }

    #[test]
    fn dropped_frame_keeps_the_start_value() {
        // The game ended a frame while the session was stopped, so nobody called `frame_accepted`.
        let mut tracker = after(false, false, &[Ready, Synchronized, Stopping]);
        tracker.ended();
        assert!(tracker.is_visible());
        tracker.frame_accepted();
        assert!(!tracker.is_visible());
    }

    #[test]
    fn event_of_a_replaced_session_is_ignored() {
        let mut tracker = after(false, true, &[Ready, Focused]);
        tracker.replace_session(9);
        assert!(!tracker.running());
        for state in [Ready, Focused, Stopping, Exiting, LossPending] {
            tracker.on_event(GAME, state);
            assert_eq!(tracker.state(), Idle);
        }
        assert!(!tracker.is_lost());
        assert!(tracker.is_current(9) && !tracker.is_current(GAME));
        tracker.on_event(9, Ready);
        assert!(tracker.must_begin());
    }

    #[test]
    fn replace_session_forgets_only_the_session() {
        let mut tracker = after(false, true, &[Ready, Visible]);
        tracker.replace_session(9);
        assert!(!tracker.is_visible(), "a frame was accepted before");
        tracker.on_event(9, Synchronized);
        assert!(tracker.is_visible(), "`reached_visible` starts again");
        tracker.user_present(9, false);
        tracker.on_event(9, Exiting);
        tracker.replace_session(10);
        let status = tracker.status(true);
        assert_eq!((status.mounted, status.should_quit), (0, 1));
        tracker.set_lost();
        tracker.replace_session(11);
        assert!(tracker.is_lost() && tracker.is_visible());
    }

    #[test]
    fn lost_is_final() {
        let mut pending = after(false, false, &[Ready, Focused, LossPending]);
        assert!(pending.is_lost());
        let mut stalled = after(false, true, &[Ready, Focused]);
        stalled.set_lost();
        for tracker in [&mut pending, &mut stalled] {
            for state in [Idle, Ready, Synchronized, Visible, Focused] {
                tracker.on_event(GAME, state);
                assert!(tracker.is_visible() && !tracker.has_focus(), "{state:?}");
                assert!(tracker.is_lost());
                assert!(!tracker.must_begin() && !tracker.must_end(), "{state:?}");
            }
        }
    }

    /// The two ways to learn of a loss: the event and a failed call.
    const LOSSES: [fn(&mut SessionTracker); 2] = [
        |tracker| tracker.on_event(GAME, LossPending),
        SessionTracker::set_lost,
    ];

    #[test]
    fn visible_after_a_loss() {
        // invisible, states before the loss, result
        let rows: &[(bool, &[SessionState], bool)] = &[
            (false, &[Ready, Focused], true),
            (false, &[Ready, Focused, Synchronized], true),
            (false, &[Ready, Focused, Synchronized, Stopping], true),
            (false, &[Exiting], true),
            (true, &[Ready, Focused], true),
            (true, &[Ready, Visible, Synchronized], false),
            (true, &[Ready], false),
            (true, &[], false),
        ];
        for &(invisible, states, expected) in rows {
            for (way, lose) in LOSSES.iter().enumerate() {
                let mut tracker = after(invisible, true, states);
                lose(&mut tracker);
                assert_eq!(
                    tracker.is_visible(),
                    expected,
                    "invisible {invisible}, {states:?}, way {way}"
                );
                // The loss is reported again, and late events still come.
                tracker.on_event(GAME, LossPending);
                tracker.on_event(GAME, Visible);
                tracker.set_lost();
                assert_eq!(tracker.is_visible(), expected, "again: {states:?}, {way}");
            }
        }
    }

    #[test]
    fn nothing_to_begin_or_end_after_a_loss() {
        for lose in LOSSES {
            let mut stopping = after(false, true, &[Ready, Focused, Stopping]);
            assert!(stopping.must_end());
            lose(&mut stopping);
            assert!(!stopping.must_end());

            let mut ready = after(false, true, &[]);
            ready.on_event(GAME, Ready);
            assert!(ready.must_begin());
            lose(&mut ready);
            assert!(!ready.must_begin());
        }
    }

    #[test]
    fn status_table() {
        for state in [
            Idle,
            Ready,
            Synchronized,
            Visible,
            Focused,
            Stopping,
            LossPending,
            Exiting,
        ] {
            for bits in 0..8 {
                let [worn, failed, headset] = [1, 2, 4].map(|bit| bits & bit != 0);
                let mut tracker = after(false, true, &[state]);
                tracker.user_present(GAME, worn);
                if failed {
                    tracker.set_lost();
                }
                let lost = failed || state == LossPending;
                let visible = lost || matches!(state, Ready | Synchronized | Visible | Focused);
                let expected = SessionStatus {
                    visible: visible.into(),
                    present: headset.into(),
                    mounted: (headset && (worn || lost || state == Ready)).into(),
                    display_lost: lost.into(),
                    should_quit: (state == Exiting).into(),
                    should_recenter: 0,
                    input_focus: (state == Focused && !lost).into(),
                    overlay_present: (state == Visible && !lost).into(),
                    depth_requested: 0,
                };
                assert_eq!(
                    tracker.status(headset),
                    expected,
                    "{state:?}, worn {worn}, failed {failed}, headset {headset}"
                );
            }
        }
    }

    #[test]
    fn lost_while_taken_off() {
        for lose in LOSSES {
            let mut tracker = after(false, true, &[Ready, Focused]);
            tracker.user_present(GAME, false);
            tracker.on_event(GAME, Visible);
            assert_eq!(tracker.status(true).mounted, 0);
            lose(&mut tracker);
            assert_eq!(tracker.status(true).mounted, 1);
            assert_eq!(tracker.status(false).mounted, 0);
            // Another thread was still storing this event when the loss was marked.
            tracker.user_present(GAME, false);
            assert_eq!(tracker.status(true).mounted, 1);
            assert_eq!(tracker.status(false).mounted, 0);
        }
    }

    #[test]
    fn presence_of_a_replaced_session_is_ignored() {
        let mut tracker = after(false, true, &[Ready, Focused]);
        tracker.replace_session(9);
        tracker.user_present(GAME, false);
        assert_eq!(tracker.status(true).mounted, 1);
        tracker.user_present(9, false);
        assert_eq!(tracker.status(true).mounted, 0);
    }

    #[test]
    fn mounted_through_a_restart() {
        // Whether the runtime reports the presence after `xrBeginSession`.
        for reported in [true, false] {
            let mut tracker = after(false, true, &[Ready, Focused]);
            tracker.user_present(GAME, false);
            tracker.on_event(GAME, Synchronized);
            assert_eq!(tracker.status(true).mounted, 0);
            tracker.on_event(GAME, Stopping);
            tracker.ended();
            tracker.on_event(GAME, Idle);
            assert_eq!(tracker.status(true).mounted, 0);

            tracker.on_event(GAME, Ready);
            assert_eq!(tracker.status(true).mounted, 1);
            tracker.begun();
            assert_eq!(tracker.status(true).mounted, 1);
            if reported {
                tracker.user_present(GAME, false);
                assert_eq!(tracker.status(true).mounted, 1, "needs its first frame");
            }
            tracker.on_event(GAME, Synchronized);
            assert_eq!(tracker.status(true).mounted, (!reported).into());
            tracker.user_present(GAME, true);
            assert_eq!(tracker.status(true).mounted, 1);
        }
    }

    #[test]
    fn exit_request_stays() {
        let mut tracker = after(false, true, &[Ready, Focused]);
        assert_eq!(tracker.status(true).should_quit, 0);
        for state in [Stopping, Idle, Exiting, LossPending] {
            tracker.on_event(GAME, state);
        }
        assert_eq!(tracker.status(true).should_quit, 1);
        assert_eq!(tracker.status(false).should_quit, 1);
    }

    #[test]
    fn focus_only_while_focused() {
        for state in [
            Idle,
            Ready,
            Synchronized,
            Visible,
            Stopping,
            LossPending,
            Exiting,
        ] {
            assert!(!after(false, true, &[state]).has_focus(), "{state:?}");
        }
        let focused = || after(false, true, &[Ready, Synchronized, Visible, Focused]);
        assert!(focused().has_focus());

        let mut tracker = focused();
        tracker.on_event(GAME, Visible);
        assert!(!tracker.has_focus());

        let mut tracker = focused();
        tracker.replace_session(9);
        assert!(!tracker.has_focus());

        let mut tracker = focused();
        tracker.set_lost();
        assert!(!tracker.has_focus());
    }
}
