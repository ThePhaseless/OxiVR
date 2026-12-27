//! The order of Wait, Begin and End, and the predicted display time.
//!
//! Only bookkeeping: the caller makes the OpenXR calls and blocks where a method says so. A game
//! may pass any 64-bit frame index, so index arithmetic wraps and an index never selects memory.

use crate::abi::{ERROR_INVALID_OPERATION, OvrResult};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameTime {
    /// Predicted display time in LibOVR seconds.
    pub display: f64,
    /// Seconds between two frames.
    pub period: f64,
    /// Raw `XrTime` for `xrEndFrame`.
    pub xr_display: i64,
    /// The frame came from `xrWaitFrame` of the session that is running now.
    pub in_session: bool,
}

impl FrameTime {
    /// A frame that keeps the game's rhythm while no session runs.
    pub fn local(wake: f64, period: f64, xr_display: i64) -> Self {
        Self {
            display: wake + period,
            period,
            xr_display,
            in_session: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanBegin {
    /// The caller returns `ERROR_INVALID_OPERATION`.
    AlreadyBegun,
    /// The caller blocks until a frame was waited.
    NeedsWait,
    Ready(FrameTime),
}

#[derive(Debug, Default)]
pub struct FrameLoop {
    next: i64,
    cur: i64,
    waited: Option<FrameTime>,
    begun: Option<(i64, FrameTime)>,
    /// The last begun frame; predictions count from it.
    time_base: Option<(i64, FrameTime)>,
}

impl FrameLoop {
    /// An earlier waited frame has not begun, so the next wait must block.
    pub fn wait_blocked(&self) -> bool {
        self.waited.is_some()
    }

    pub fn wait_done(&mut self, index: i64, time: FrameTime) {
        self.waited = Some(time);
        self.cur = index;
        self.next = index.wrapping_add(1);
    }

    pub fn can_begin(&self) -> CanBegin {
        match (self.begun, self.waited) {
            (Some(_), _) => CanBegin::AlreadyBegun,
            (None, None) => CanBegin::NeedsWait,
            (None, Some(time)) => CanBegin::Ready(time),
        }
    }

    /// Call it after `can_begin` said `Ready` and `xrBeginFrame` succeeded (or the frame is
    /// local). Without this call the frame stays waited, so a failed begin can be repeated.
    pub fn begin(&mut self, index: i64) {
        if let Some(time) = self.waited.take() {
            self.begun = Some((index, time));
            self.time_base = self.begun;
        }
    }

    /// The begun frame, when `index` is its index. Changes nothing.
    pub fn check_end(&self, index: i64) -> Result<FrameTime, OvrResult> {
        match self.begun {
            Some((begun, time)) if begun == index => Ok(time),
            _ => Err(ERROR_INVALID_OPERATION),
        }
    }

    pub fn ended(&mut self) {
        self.begun = None;
    }

    /// The session stops: open frames can still begin and end, but no longer reach the runtime.
    pub fn detach(&mut self) {
        if let Some(time) = &mut self.waited {
            time.in_session = false;
        }
        self.detach_begun();
    }

    /// `xrEndFrame` failed: a repeated end must not reach the runtime. A frame that is already
    /// waited stays in the session, because the runtime still expects its `xrBeginFrame`.
    pub fn detach_begun(&mut self) {
        if let Some((_, time)) = &mut self.begun {
            time.in_session = false;
        }
    }

    /// Index 0 means the next frame.
    pub fn resolve(&self, index: i64) -> i64 {
        if index == 0 { self.next } else { index }
    }

    /// Display time of any past or future frame; `now` before the first begin.
    pub fn predicted(&mut self, index: i64, now: f64) -> f64 {
        let index = self.resolve(index);
        let Some((begun, time)) = self.time_base else {
            if self.next == 0 && self.waited.is_none() {
                self.next = index;
            }
            return now;
        };
        // LibOVR treats the index as a 32-bit number here.
        let frames = (index as i32).wrapping_sub(begun as i32);
        time.display + f64::from(frames) * time.period
    }

    /// Seconds between two frames, as of the last begun frame. `None` also when the runtime gave no
    /// real period: a wait without a session would not sleep at all.
    pub fn period(&self) -> Option<f64> {
        let period = self.time_base?.1.period;
        (period > 0.0).then_some(period)
    }

    /// Index of the last waited frame.
    pub fn cur(&self) -> i64 {
        self.cur
    }

    pub fn begun_index(&self) -> Option<i64> {
        self.begun.map(|(index, _)| index)
    }

    /// `ovr_SubmitFrame` waits first only when no frame is open. After a failed `xrBeginFrame` a
    /// frame is still waited; waiting again would block until the time limit.
    pub fn needs_wait_before_submit(&self) -> bool {
        self.begun.is_none() && self.waited.is_none()
    }

    /// `ovr_SubmitFrame` begins the frame it just waited for under the next index.
    pub fn advance(&mut self) -> i64 {
        self.cur = self.next;
        self.cur
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: f64 = 0.01;

    fn in_session(display: f64) -> FrameTime {
        FrameTime {
            display,
            period: PERIOD,
            xr_display: (display * 1e9) as i64,
            in_session: true,
        }
    }

    fn ready(frames: &FrameLoop) -> FrameTime {
        match frames.can_begin() {
            CanBegin::Ready(time) => time,
            other => panic!("expected a waited frame, got {other:?}"),
        }
    }

    /// Wait, Begin and End with one index, as a game with separate calls does.
    fn whole_frame(frames: &mut FrameLoop, index: i64) {
        assert!(!frames.wait_blocked());
        frames.wait_done(index, in_session(1.0));
        ready(frames);
        frames.begin(index);
        assert!(frames.check_end(index).is_ok());
        frames.ended();
    }

    /// The shared body of `ovr_SubmitFrame` and `ovr_SubmitFrame2`; returns the index that ended.
    fn submit(frames: &mut FrameLoop, index: i64) -> i64 {
        let index = frames.resolve(index);
        if frames.begun_index().is_none() {
            if frames.needs_wait_before_submit() {
                assert!(!frames.wait_blocked());
                frames.wait_done(index.wrapping_sub(1), in_session(1.0));
            }
            ready(frames);
            frames.begin(frames.cur());
        }
        let ended = frames.begun_index().unwrap();
        assert!(frames.check_end(ended).is_ok());
        frames.ended();
        assert!(!frames.wait_blocked());
        frames.wait_done(index, in_session(1.0));
        let next = frames.advance();
        ready(frames);
        frames.begin(next);
        ended
    }

    #[test]
    fn normal_order() {
        let mut frames = FrameLoop::default();
        assert!(!frames.wait_blocked());
        assert_eq!(frames.can_begin(), CanBegin::NeedsWait);
        assert_eq!(frames.check_end(0), Err(ERROR_INVALID_OPERATION));

        let time = in_session(5.0);
        frames.wait_done(1, time);
        assert!(frames.wait_blocked());
        assert_eq!((frames.cur(), frames.resolve(0)), (1, 2));
        assert_eq!(frames.can_begin(), CanBegin::Ready(time));

        frames.begin(1);
        assert!(!frames.wait_blocked());
        assert_eq!(frames.check_end(1), Ok(time));
        frames.ended();
        assert_eq!(frames.check_end(1), Err(ERROR_INVALID_OPERATION));
        assert_eq!(frames.can_begin(), CanBegin::NeedsWait);
    }

    #[test]
    fn next_frame_can_be_waited_while_one_is_begun() {
        let mut frames = FrameLoop::default();
        frames.wait_done(1, in_session(1.0));
        frames.begin(1);
        assert!(!frames.wait_blocked());
        frames.wait_done(2, in_session(2.0));
        assert!(frames.wait_blocked());
        assert_eq!(frames.can_begin(), CanBegin::AlreadyBegun);
        assert_eq!(frames.check_end(1), Ok(in_session(1.0)));
        frames.ended();
        assert_eq!(ready(&frames), in_session(2.0));
    }

    #[test]
    fn index_zero_means_next() {
        let mut frames = FrameLoop::default();
        assert_eq!(frames.resolve(0), 0);
        assert_eq!(frames.resolve(7), 7);
        frames.wait_done(7, in_session(1.0));
        assert_eq!(frames.resolve(0), 8);
        assert_eq!(frames.resolve(3), 3);
    }

    #[test]
    fn index_may_go_back_repeat_and_jump() {
        let mut frames = FrameLoop::default();
        for index in (1..=3).chain(4..=13).chain([4]).chain([15, 16]) {
            whole_frame(&mut frames, index);
            assert_eq!(frames.resolve(0), index + 1);
        }
        for index in [4, 4] {
            whole_frame(&mut frames, index);
            assert_eq!(frames.resolve(0), 5);
        }
    }

    #[test]
    fn submit_path_ends_the_frame_it_began() {
        let mut frames = FrameLoop::default();
        let ended: Vec<i64> = [0, 0, 4, 4, 9, 2]
            .into_iter()
            .map(|index| submit(&mut frames, index))
            .collect();
        assert_eq!(ended, [-1, 1, 2, 5, 5, 10]);
        assert_eq!(frames.begun_index(), Some(3));
    }

    #[test]
    fn largest_index_does_not_overflow() {
        let mut frames = FrameLoop::default();
        whole_frame(&mut frames, i64::MAX);
        assert_eq!(frames.resolve(0), i64::MIN);
        assert!(frames.predicted(i64::MIN, 0.0).is_finite());
        submit(&mut frames, i64::MIN);
        submit(&mut frames, i64::MAX);
    }

    #[test]
    fn double_begin_and_wrong_end_change_nothing() {
        let mut frames = FrameLoop::default();
        frames.wait_done(3, in_session(1.0));
        frames.begin(3);
        assert_eq!(frames.can_begin(), CanBegin::AlreadyBegun);
        assert_eq!(frames.check_end(4), Err(ERROR_INVALID_OPERATION));
        assert_eq!(frames.check_end(0), Err(ERROR_INVALID_OPERATION));
        assert_eq!(frames.check_end(3), Ok(in_session(1.0)));
    }

    #[test]
    fn begin_index_may_differ_from_the_waited_one() {
        let mut frames = FrameLoop::default();
        frames.wait_done(3, in_session(1.0));
        frames.begin(8);
        assert!(frames.check_end(8).is_ok());
    }

    #[test]
    fn predicted_time_is_linear() {
        let mut frames = FrameLoop::default();
        frames.wait_done(10, in_session(5.0));
        frames.begin(10);
        for (index, expected) in [(10, 5.0), (11, 5.01), (0, 5.01), (1010, 15.0), (-90, 4.0)] {
            assert!((frames.predicted(index, 99.0) - expected).abs() < 1e-9);
        }
        // The base stays after the frame ended and while the next one is only waited.
        frames.ended();
        frames.wait_done(11, in_session(7.0));
        assert!((frames.predicted(10, 99.0) - 5.0).abs() < 1e-9);
    }

    #[test]
    fn period_follows_the_begun_frame() {
        let mut frames = FrameLoop::default();
        assert_eq!(frames.period(), None);
        whole_frame(&mut frames, 1);
        assert_eq!(frames.period(), Some(PERIOD));

        let slower = FrameTime {
            period: 0.02,
            ..in_session(2.0)
        };
        frames.wait_done(2, slower);
        assert_eq!(frames.period(), Some(PERIOD), "only waited");
        frames.begin(2);
        assert_eq!(frames.period(), Some(0.02));
        assert!((frames.predicted(4, 99.0) - 2.04).abs() < 1e-9);
        frames.ended();
        frames.detach();
        assert_eq!(frames.period(), Some(0.02), "kept while stopped");

        for period in [0.0, -0.02] {
            let time = FrameTime {
                period,
                ..in_session(3.0)
            };
            frames.wait_done(3, time);
            frames.begin(3);
            assert_eq!(frames.period(), None, "{period} is no period");
            frames.ended();
        }
    }

    #[test]
    fn predicted_time_uses_32_bit_indices() {
        let mut frames = FrameLoop::default();
        frames.wait_done(i64::from(i32::MAX), in_session(5.0));
        frames.begin(i64::from(i32::MAX));
        assert!((frames.predicted(i64::from(i32::MAX) + 1, 0.0) - 5.01).abs() < 1e-9);
        assert!((frames.predicted(i64::from(i32::MIN), 0.0) - 5.01).abs() < 1e-9);
    }

    #[test]
    fn predicted_before_the_first_begin_is_now() {
        let mut frames = FrameLoop::default();
        assert_eq!(frames.predicted(7, 3.5), 3.5);
        assert_eq!(frames.resolve(0), 7);
        // Now an index is known, so another one does not replace it.
        assert_eq!(frames.predicted(20, 3.6), 3.6);
        assert_eq!(frames.resolve(0), 7);

        // A waited frame makes its index known, also when `next` happens to be 0.
        let mut frames = FrameLoop::default();
        frames.wait_done(-1, in_session(1.0));
        assert_eq!(frames.predicted(20, 3.7), 3.7);
        assert_eq!(frames.resolve(0), 0);
    }

    #[test]
    fn local_frame_values() {
        let time = FrameTime::local(2.0, 0.25, 77);
        assert_eq!(
            time,
            FrameTime {
                display: 2.25,
                period: 0.25,
                xr_display: 77,
                in_session: false
            }
        );
    }

    #[test]
    fn detach_between_wait_and_begin() {
        let mut frames = FrameLoop::default();
        frames.wait_done(1, in_session(1.0));
        frames.detach();
        assert!(!ready(&frames).in_session);
        frames.begin(1);
        assert!(!frames.check_end(1).unwrap().in_session);
    }

    #[test]
    fn detach_between_begin_and_end() {
        let mut frames = FrameLoop::default();
        frames.wait_done(1, in_session(1.0));
        frames.begin(1);
        frames.wait_done(2, in_session(2.0));
        frames.detach();
        let time = frames.check_end(1).unwrap();
        assert_eq!((time.in_session, time.display), (false, 1.0));
        frames.ended();
        assert!(!ready(&frames).in_session);
    }

    #[test]
    fn failed_end_detaches_only_the_begun_frame() {
        let mut frames = FrameLoop::default();
        frames.wait_done(1, in_session(1.0));
        frames.begin(1);
        frames.wait_done(2, in_session(2.0));
        frames.detach_begun();
        assert!(!frames.check_end(1).unwrap().in_session);
        frames.ended();
        assert!(ready(&frames).in_session);
    }

    #[test]
    fn failed_begin_keeps_the_frame_waited() {
        let mut frames = FrameLoop::default();
        let time = in_session(1.0);
        frames.wait_done(1, time);
        assert_eq!(frames.can_begin(), CanBegin::Ready(time));
        assert!(frames.wait_blocked());
        assert_eq!(frames.can_begin(), CanBegin::Ready(time));
    }

    #[test]
    fn submit_after_a_failed_begin_does_not_wait_again() {
        let mut frames = FrameLoop::default();
        assert!(frames.needs_wait_before_submit());
        submit(&mut frames, 1);
        assert!(!frames.needs_wait_before_submit());

        // The last step of a submit fails: the frame was waited, `xrBeginFrame` returned an error.
        frames.ended();
        frames.wait_done(2, in_session(2.0));
        frames.advance();
        ready(&frames);

        assert!(frames.wait_blocked());
        assert!(!frames.needs_wait_before_submit());
        assert_eq!(submit(&mut frames, 3), 3);
    }
}
