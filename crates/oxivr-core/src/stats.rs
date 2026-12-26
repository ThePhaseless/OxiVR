//! Frame statistics for `ovr_GetPerfStats`.
//!
//! The number of entries comes only from the queue, never from a frame index of the game.

use std::collections::VecDeque;

use crate::abi::{PerfFrame, PerfStats};

const MAX_FRAMES: usize = 5;

/// One finished frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PerfSample {
    /// Display time in seconds.
    pub display: f64,
    pub period: f64,
    /// Seconds from the return of the wait to the end of the frame.
    pub app_cpu: f32,
}

#[derive(Debug, Default)]
pub struct PerfQueue {
    /// Unread frames with raw counters, oldest first.
    frames: VecDeque<PerfFrame>,
    dropped: bool,
    last_display: Option<f64>,
    /// The newest raw counters, also when they were already read.
    last: Option<PerfFrame>,
    /// Counters are reported relative to this frame.
    base: Option<PerfFrame>,
}

impl PerfQueue {
    pub fn push(&mut self, sample: PerfSample) {
        let previous = self.last.unwrap_or_default();
        let missed = self.last_display.map_or(0, |last| {
            let periods = ((sample.display - last) / sample.period).round() as i32;
            periods.saturating_sub(1).max(0)
        });
        // Through i64, so that a large clock value wraps instead of sticking at i32::MAX.
        let vsync = (sample.display / sample.period).round() as i64 as i32;
        let dropped = previous.app_dropped.wrapping_add(missed);
        let frame = PerfFrame {
            hmd_vsync: vsync,
            app_frame: previous.app_frame.wrapping_add(1),
            app_dropped: dropped,
            app_cpu: sample.app_cpu,
            comp_frame: vsync,
            comp_dropped: dropped,
            // LibOVR's values for "not known".
            comp_cpu_start_to_gpu_end: -1.0,
            comp_gpu_end_to_vsync: -1.0,
            ..Default::default()
        };
        self.last_display = Some(sample.display);
        self.last = Some(frame);
        self.base.get_or_insert(frame);
        if self.frames.len() == MAX_FRAMES {
            self.frames.pop_front();
            self.dropped = true;
        }
        self.frames.push_back(frame);
    }

    /// Takes all unread frames. `visible_pid` is our process id while visible, else 0.
    pub fn drain(&mut self, visible_pid: u32) -> PerfStats {
        let base = self.base.unwrap_or_default();
        let mut stats = PerfStats {
            count: self.frames.len() as i32,
            dropped: std::mem::take(&mut self.dropped).into(),
            adaptive_scale: 1.0,
            visible_pid,
            ..Default::default()
        };
        for (out, frame) in stats.frames.iter_mut().zip(self.frames.drain(..).rev()) {
            *out = PerfFrame {
                hmd_vsync: frame.hmd_vsync.wrapping_sub(base.hmd_vsync),
                app_frame: frame.app_frame.wrapping_sub(base.app_frame),
                app_dropped: frame.app_dropped.wrapping_sub(base.app_dropped),
                comp_frame: frame.comp_frame.wrapping_sub(base.comp_frame),
                comp_dropped: frame.comp_dropped.wrapping_sub(base.comp_dropped),
                ..frame
            };
        }
        stats
    }

    /// `ovr_ResetPerfStats`: counters start again from the newest frame; unread frames stay.
    pub fn reset(&mut self) {
        self.base = self.last;
    }
}

impl PerfStats {
    /// The bytes and their number as the SDK version that the game asked for defines them.
    pub fn encode(&self, minor: u32) -> ([u8; 380], usize) {
        // SDKs before 1.11 have no ASW fields: the last 4 of a frame and the one in the tail.
        let (frame_words, len) = match minor {
            0..11 => (14, 292),
            11..14 => (18, 376),
            _ => (18, 380),
        };
        let mut bytes = [0; 380];
        let words = self
            .frames
            .iter()
            .flat_map(|frame| words_of(frame).into_iter().take(frame_words))
            .chain([
                self.count as u32,
                // One byte in the struct; the other three are padding.
                u32::from_ne_bytes([self.dropped as u8, 0, 0, 0]),
                self.adaptive_scale.to_bits(),
                u32::from_ne_bytes([self.asw_available as u8, 0, 0, 0]),
                self.visible_pid,
            ]);
        for (out, word) in bytes[..len].as_chunks_mut().0.iter_mut().zip(words) {
            *out = word.to_ne_bytes();
        }
        (bytes, len)
    }
}

fn words_of(frame: &PerfFrame) -> [u32; 18] {
    [
        frame.hmd_vsync as u32,
        frame.app_frame as u32,
        frame.app_dropped as u32,
        frame.motion_to_photon.to_bits(),
        frame.queue_ahead.to_bits(),
        frame.app_cpu.to_bits(),
        frame.app_gpu.to_bits(),
        frame.comp_frame as u32,
        frame.comp_dropped as u32,
        frame.comp_latency.to_bits(),
        frame.comp_cpu.to_bits(),
        frame.comp_gpu.to_bits(),
        frame.comp_cpu_start_to_gpu_end.to_bits(),
        frame.comp_gpu_end_to_vsync.to_bits(),
        u32::from_ne_bytes([frame.asw_active as u8, 0, 0, 0]),
        frame.asw_toggles as u32,
        frame.asw_presented as u32,
        frame.asw_failed as u32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{FrameLoop, FrameTime};

    const PERIOD: f64 = 0.01;

    /// A frame shown at the given refresh.
    fn at(vsync: i32) -> PerfSample {
        PerfSample {
            display: f64::from(vsync) * PERIOD,
            period: PERIOD,
            app_cpu: 0.002,
        }
    }

    fn queue(vsyncs: &[i32]) -> PerfQueue {
        let mut queue = PerfQueue::default();
        for &vsync in vsyncs {
            queue.push(at(vsync));
        }
        queue
    }

    fn column(stats: &PerfStats, field: fn(&PerfFrame) -> i32) -> Vec<i32> {
        stats.frames[..stats.count as usize]
            .iter()
            .map(field)
            .collect()
    }

    #[test]
    fn newest_first_and_drained() {
        let mut queue = queue(&[100, 101, 102]);
        let stats = queue.drain(7);
        assert_eq!((stats.count, stats.dropped), (3, 0));
        assert_eq!(column(&stats, |f| f.app_frame), [2, 1, 0]);
        assert_eq!(column(&stats, |f| f.hmd_vsync), [2, 1, 0]);
        assert_eq!(column(&stats, |f| f.comp_frame), [2, 1, 0]);
        assert_eq!(stats.frames[3], PerfFrame::default());
        assert_eq!(stats.visible_pid, 7);

        let again = queue.drain(0);
        assert_eq!(
            again,
            PerfStats {
                adaptive_scale: 1.0,
                ..Default::default()
            }
        );
    }

    #[test]
    fn empty_queue() {
        assert_eq!(PerfQueue::default().drain(0).count, 0);
    }

    #[test]
    fn at_most_five_and_the_dropped_flag() {
        let mut five = queue(&[1, 2, 3, 4, 5]);
        assert_eq!(five.drain(0).dropped, 0);

        let mut eight = queue(&[1, 2, 3, 4, 5, 6, 7, 8]);
        let stats = eight.drain(0);
        assert_eq!((stats.count, stats.dropped), (5, 1));
        assert_eq!(column(&stats, |f| f.app_frame), [7, 6, 5, 4, 3]);
        eight.push(at(9));
        let stats = eight.drain(0);
        assert_eq!((stats.count, stats.dropped), (1, 0));
    }

    #[test]
    fn gaps_count_as_dropped() {
        let stats = queue(&[10, 11, 14, 15, 17]).drain(0);
        assert_eq!(column(&stats, |f| f.app_dropped), [3, 2, 2, 0, 0]);
        assert_eq!(column(&stats, |f| f.comp_dropped), [3, 2, 2, 0, 0]);
        assert_eq!(column(&stats, |f| f.app_frame), [4, 3, 2, 1, 0]);
    }

    #[test]
    fn display_time_that_goes_back_is_no_drop() {
        let stats = queue(&[10, 5, 5, 6]).drain(0);
        assert_eq!(column(&stats, |f| f.app_dropped), [0, 0, 0, 0]);
        assert_eq!(column(&stats, |f| f.hmd_vsync), [-4, -5, -5, 0]);
    }

    #[test]
    fn reset_moves_the_base_and_keeps_entries() {
        let mut queue = queue(&[10, 11, 13]);
        queue.reset();
        let stats = queue.drain(0);
        assert_eq!(column(&stats, |f| f.app_frame), [0, -1, -2]);
        assert_eq!(column(&stats, |f| f.app_dropped), [0, -1, -1]);

        queue.reset();
        queue.push(at(16));
        let stats = queue.drain(0);
        assert_eq!(column(&stats, |f| f.app_frame), [1]);
        assert_eq!(column(&stats, |f| f.hmd_vsync), [3]);
        assert_eq!(column(&stats, |f| f.app_dropped), [2]);
    }

    #[test]
    fn reset_before_the_first_frame() {
        let mut queue = PerfQueue::default();
        queue.reset();
        queue.push(at(500));
        assert_eq!(column(&queue.drain(0), |f| f.hmd_vsync), [0]);
    }

    #[test]
    fn backward_game_index_does_not_touch_the_counters() {
        let mut frames = FrameLoop::default();
        let mut queue = PerfQueue::default();
        for (vsync, index) in [15, 16, 4, 4].into_iter().enumerate() {
            let sample = at(vsync as i32);
            let time = FrameTime {
                display: sample.display,
                period: PERIOD,
                xr_display: 0,
                in_session: true,
            };
            frames.wait_done(index, time);
            frames.begin(index);
            assert!(frames.check_end(index).is_ok());
            frames.ended();
            queue.push(sample);
        }
        let stats = queue.drain(0);
        assert_eq!(stats.count, 4);
        assert_eq!(column(&stats, |f| f.app_frame), [3, 2, 1, 0]);
    }

    #[test]
    fn neutral_values() {
        let stats = queue(&[3]).drain(0);
        assert_eq!(
            stats.frames[0],
            PerfFrame {
                app_cpu: 0.002,
                comp_cpu_start_to_gpu_end: -1.0,
                comp_gpu_end_to_vsync: -1.0,
                ..Default::default()
            }
        );
        assert_eq!((stats.adaptive_scale, stats.asw_available), (1.0, 0));
    }

    #[test]
    fn encoded_size_and_layout_per_version() {
        let stats = queue(&[1, 2, 3, 4, 5, 6]).drain(0x1234);
        let int =
            |bytes: &[u8], at: usize| i32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        // minor, length, frame size
        for (minor, length, frame) in [
            (3, 292, 56),
            (10, 292, 56),
            (11, 376, 72),
            (13, 376, 72),
            (14, 380, 72),
            (64, 380, 72),
        ] {
            let (bytes, len) = stats.encode(minor);
            assert_eq!(len, length, "minor {minor}");
            for (i, expected) in [5, 4, 3, 2, 1].into_iter().enumerate() {
                assert_eq!(int(&bytes, i * frame + 4), expected, "minor {minor}");
                assert_eq!(int(&bytes, i * frame + 52), (-1.0f32).to_bits() as i32);
            }
            let tail = 5 * frame;
            assert_eq!(int(&bytes, tail), 5);
            assert_eq!(bytes[tail + 4], 1);
            assert_eq!(int(&bytes, tail + 8), 1.0f32.to_bits() as i32);
            assert!(bytes[len..].iter().all(|&byte| byte == 0));
        }
        assert_eq!(int(&stats.encode(14).0, 376), 0x1234);
    }
}
