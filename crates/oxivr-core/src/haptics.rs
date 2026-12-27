//! Rules for controller vibration: constant values, the sample queue and the pad's motors.
//!
//! All times are LibOVR seconds. When the game loses the focus, the caller replaces `HandHaptics`
//! by its default and calls `PadPulse::reset`.

use std::collections::VecDeque;

use crate::abi::{CONTROLLER_LTOUCH, CONTROLLER_RTOUCH, HapticsPlaybackState, TouchHapticsDesc};

/// The longest time that one `ovr_SetControllerVibration` works, in seconds.
pub const PULSE: f64 = 2.5;

/// The shortest time between two sends of a constant value.
const MIN_INTERVAL: f64 = 0.015;
/// A value that did not change is sent again only after this time.
const REPEAT_INTERVAL: f64 = 1.0;

/// Samples per second.
const SAMPLE_RATE: f64 = 320.0;
/// Samples that wait in the service of the original.
const HOST_QUEUE: usize = 256;
/// Samples that the original sends ahead to the controller.
const CONTROLLER_QUEUE: usize = 236;

/// What to do with the actuator of one hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pulse {
    Stop,
    Play {
        /// 0..=1
        amplitude: f32,
        /// Hz
        frequency: f32,
        seconds: f64,
    },
}

/// The value of `ovr_SetControllerVibration`. One call is sent at most once.
#[derive(Debug, Default)]
pub struct Constant {
    /// Frequency and amplitude, both 0..=1.
    value: (f32, f32),
    pending: bool,
    /// The last sent value and when it was sent.
    sent: Option<((f32, f32), f64)>,
}

impl Constant {
    pub fn set(&mut self, frequency: f32, amplitude: f32) {
        self.value = (clamp01(frequency), clamp01(amplitude));
        self.pending = true;
    }

    /// The frequency and amplitude to send now.
    pub fn due(&mut self, now: f64) -> Option<(f32, f32)> {
        let wait = match self.sent {
            Some((value, _)) if value == self.value => REPEAT_INTERVAL,
            _ => MIN_INTERVAL,
        };
        if !self.pending || self.sent.is_some_and(|(_, time)| now - time < wait) {
            return None;
        }
        self.pending = false;
        self.sent = Some((self.value, now));
        Some(self.value)
    }
}

/// The queue runs by the clock from the submit on, but a pulse can start only at `ovr_EndFrame`.
#[derive(Debug, Default)]
struct Samples {
    left: VecDeque<u8>,
    /// When the first of `left` starts to play.
    start: f64,
    /// How many of `left` the last pulse already plays, at least as strong as they are.
    carried: usize,
    /// The loudest sample whose time passed before any pulse played it.
    missed: Option<u8>,
}

impl Samples {
    /// Takes out the samples whose time has passed.
    fn advance(&mut self, now: f64) {
        // A negative number becomes 0.
        let passed = ((now - self.start) * SAMPLE_RATE) as usize;
        let passed = passed.min(self.left.len());
        let unheard = self.left.drain(..passed).skip(self.carried).max();
        self.missed = self.missed.max(unheard);
        self.carried = self.carried.saturating_sub(passed);
        self.start += passed as f64 / SAMPLE_RATE;
    }

    fn state(&self) -> HapticsPlaybackState {
        let queued = self.left.len();
        let host = queued.saturating_sub(CONTROLLER_QUEUE);
        HapticsPlaybackState {
            remaining: (HOST_QUEUE - host) as i32,
            queued: queued as i32,
        }
    }
}

/// The vibration of one Touch controller.
#[derive(Debug, Default)]
pub struct HandHaptics {
    pub constant: Constant,
    samples: Samples,
}

impl HandHaptics {
    /// `false`: there is no room, and nothing was kept.
    pub fn submit(&mut self, samples: &[u8], now: f64) -> bool {
        if samples.len() > self.state(now).remaining as usize {
            return false;
        }
        if self.samples.left.is_empty() {
            self.samples.start = now;
        }
        self.samples.left.extend(samples);
        true
    }

    pub fn state(&mut self, now: f64) -> HapticsPlaybackState {
        self.samples.advance(now);
        self.samples.state()
    }

    /// The pulse for the frame that ends now. `period` is the length of a frame.
    pub fn next(&mut self, now: f64, period: f64) -> Option<Pulse> {
        if let Some((frequency, amplitude)) = self.constant.due(now) {
            self.samples = Samples::default();
            return Some(if frequency > 0.0 && amplitude > 0.0 {
                Pulse::Play {
                    amplitude,
                    frequency: if frequency < 0.5 { 160.0 } else { 320.0 },
                    seconds: PULSE,
                }
            } else {
                Pulse::Stop
            });
        }

        let samples = &mut self.samples;
        samples.advance(now);
        let frame = ((period * SAMPLE_RATE).ceil() as usize).max(1);
        let missed = samples.missed.take();
        let loudest = missed.max(samples.left.iter().take(frame).copied().max())?;
        // Two frames long, so that a late frame leaves no gap.
        let ahead = samples.left.iter().take(2 * frame);
        let mut length = ahead.len();
        samples.carried = ahead.take_while(|sample| **sample <= loudest).count();
        if loudest == 0 {
            return Some(Pulse::Stop);
        }
        if missed.is_some() {
            length = length.max(frame);
        }
        Some(Pulse::Play {
            amplitude: f32::from(loudest) / 255.0,
            frequency: SAMPLE_RATE as f32,
            seconds: length as f64 / SAMPLE_RATE,
        })
    }
}

/// The vibration of the Xbox pad.
/// OpenXR ends a pulse by itself. XInput motors run until they are changed, so the end is ours.
#[derive(Debug, Default)]
pub struct PadPulse {
    pub constant: Constant,
    /// When the running motors must stop.
    end: Option<f64>,
}

impl PadPulse {
    /// The motors to set now, left and right.
    pub fn due(&mut self, now: f64) -> Option<[u16; 2]> {
        let (frequency, amplitude) = self.constant.due(now)?;
        let motors = motors(frequency, amplitude);
        self.end = (motors != [0, 0]).then_some(now + PULSE);
        Some(motors)
    }

    /// True once, when the pulse is over and the motors must stop.
    pub fn expired(&mut self, now: f64) -> bool {
        self.end.take_if(|end| now >= *end).is_some()
    }

    /// The focus is lost. True when the motors run and must stop.
    pub fn reset(&mut self) -> bool {
        std::mem::take(self).end.is_some()
    }
}

/// The speeds of the left (slow) and the right (fast) motor of the pad.
pub fn motors(frequency: f32, amplitude: f32) -> [u16; 2] {
    if clamp01(frequency) == 0.0 {
        return [0, 0];
    }
    let amplitude = clamp01(amplitude);
    let fast = clamp01((4.0 * frequency).ln() / 4f32.ln());
    [1.0 - fast, fast].map(|share| ((share * amplitude).sqrt() * 65535.0).round() as u16)
}

/// `ovr_GetTouchHapticsDesc` of a valid session: zeros for everything but one Touch controller.
pub fn desc(controller: i32) -> TouchHapticsDesc {
    if ![CONTROLLER_LTOUCH, CONTROLLER_RTOUCH].contains(&(controller as u32)) {
        return TouchHapticsDesc::default();
    }
    TouchHapticsDesc {
        sample_rate_hz: SAMPLE_RATE as i32,
        sample_size_bytes: 1,
        queue_min_size: 6,
        submit_min_samples: 1,
        submit_max_samples: HOST_QUEUE as i32,
        submit_optimal_samples: 20,
    }
}

/// "Not a number" becomes 0.
fn clamp01(value: f32) -> f32 {
    if value > 0.0 { value.min(1.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERIOD: f64 = 1.0 / 90.0;

    #[track_caller]
    fn assert_play(pulse: Option<Pulse>, amplitude: f32, seconds: f64) {
        let Some(Pulse::Play {
            amplitude: a,
            frequency,
            seconds: s,
        }) = pulse
        else {
            panic!("{pulse:?} is not a pulse");
        };
        assert!(
            (a - amplitude).abs() < 1e-6 && frequency == 320.0 && (s - seconds).abs() < 1e-9,
            "{pulse:?} is not {amplitude} for {seconds} s"
        );
    }

    fn submitted(samples: &[u8]) -> HandHaptics {
        let mut hand = HandHaptics::default();
        assert!(hand.submit(samples, 0.0));
        hand
    }

    fn state(remaining: i32, queued: i32) -> HapticsPlaybackState {
        HapticsPlaybackState { remaining, queued }
    }

    #[test]
    fn one_set_is_one_pulse() {
        let mut hand = HandHaptics::default();
        assert_eq!(hand.next(0.0, PERIOD), None);
        hand.constant.set(1.0, 0.5);
        assert_play(hand.next(0.0, PERIOD), 0.5, 2.5);
        for now in [0.011, 1.0, 3.0] {
            assert_eq!(hand.next(now, PERIOD), None, "{now}");
        }
    }

    #[test]
    fn same_value_is_sent_once_per_second() {
        let mut constant = Constant::default();
        let mut sent = Vec::new();
        for frame in 0..200 {
            let now = f64::from(frame) * 0.011;
            constant.set(1.0, 0.5);
            if constant.due(now).is_some() {
                sent.push(now);
            }
        }
        assert_eq!(sent.len(), 3, "{sent:?}");
        for (second, time) in sent.iter().enumerate() {
            assert!((time - second as f64).abs() < 0.011, "{sent:?}");
        }
    }

    #[test]
    fn new_value_waits_15_ms() {
        let mut constant = Constant::default();
        constant.set(1.0, 0.5);
        assert_eq!(constant.due(0.0), Some((1.0, 0.5)));
        constant.set(1.0, 0.75);
        assert_eq!(constant.due(0.014), None);
        assert_eq!(constant.due(0.016), Some((1.0, 0.75)));
        assert_eq!(constant.due(0.032), None);
    }

    #[test]
    fn constant_values() {
        let pulse = |frequency, amplitude| {
            let mut hand = HandHaptics::default();
            hand.constant.set(frequency, amplitude);
            hand.next(0.0, PERIOD).unwrap()
        };
        let play = |frequency, amplitude| Pulse::Play {
            amplitude,
            frequency,
            seconds: PULSE,
        };
        assert_eq!(pulse(0.0, 1.0), Pulse::Stop);
        assert_eq!(pulse(-1.0, 1.0), Pulse::Stop);
        assert_eq!(pulse(1.0, 0.0), Pulse::Stop);
        assert_eq!(pulse(f32::NAN, 1.0), Pulse::Stop);
        assert_eq!(pulse(1.0, f32::NAN), Pulse::Stop);
        assert_eq!(pulse(0.25, 1.0), play(160.0, 1.0));
        assert_eq!(pulse(0.5, 1.0), play(320.0, 1.0));
        assert_eq!(pulse(1.0, 7.0), play(320.0, 1.0));
    }

    /// NaN is not equal to itself, so it must not look like a new value each time.
    #[test]
    fn nan_is_not_a_new_value() {
        let mut constant = Constant::default();
        constant.set(f32::NAN, f32::NAN);
        assert_eq!(constant.due(0.0), Some((0.0, 0.0)));
        constant.set(f32::NAN, f32::NAN);
        assert_eq!(constant.due(0.5), None);
    }

    #[test]
    fn motor_speeds() {
        assert_eq!(motors(1.0, 0.5), [0, 46340]);
        assert_eq!(motors(0.5, 0.5), [32768, 32768]);
        assert_eq!(motors(0.25, 0.5), [46340, 0]);
        assert_eq!(motors(0.1, 1.0), [65535, 0]);
        assert_eq!(motors(2.0, 2.0), [0, 65535]);
        assert_eq!(motors(0.0, 1.0), [0, 0]);
        assert_eq!(motors(1.0, 0.0), [0, 0]);
        assert_eq!(motors(f32::NAN, 1.0), [0, 0]);
        assert_eq!(motors(1.0, f32::NAN), [0, 0]);
    }

    #[test]
    fn only_touch_has_a_descriptor() {
        for touch in [1, 2] {
            let desc = desc(touch);
            assert_eq!(desc.sample_rate_hz, 320);
            assert_eq!(desc.sample_size_bytes, 1);
            assert_eq!(desc.queue_min_size, 6);
            assert_eq!(desc.submit_min_samples, 1);
            assert_eq!(desc.submit_max_samples, 256);
            assert_eq!(desc.submit_optimal_samples, 20);
        }
        for other in [0, 3, 4, 0x10, -1] {
            assert_eq!(desc(other), TouchHapticsDesc::default(), "{other}");
        }
    }

    #[test]
    fn queue_has_room_for_492_samples() {
        let mut hand = HandHaptics::default();
        assert_eq!(hand.state(0.0), state(256, 0));
        assert!(!hand.submit(&[9; 257], 0.0));
        assert_eq!(hand.state(0.0), state(256, 0));
        assert!(hand.submit(&[9; 256], 0.0));
        assert_eq!(hand.state(0.0), state(236, 256));
        assert!(!hand.submit(&[9; 237], 0.0));
        assert!(hand.submit(&[9; 236], 0.0));
        assert_eq!(hand.state(0.0), state(0, 492));
        assert!(!hand.submit(&[9], 0.0));
        assert_eq!(hand.state(0.0), state(0, 492));
    }

    #[test]
    fn queue_runs_by_the_clock() {
        let mut hand = submitted(&[9; 256]);
        assert_eq!(hand.state(0.1), state(256, 224));
        assert_eq!(hand.state(0.501).queued, 96);
        assert_eq!(hand.state(0.801), state(256, 0));
        // The loudest missed sample comes once, then the queue is quiet.
        assert!(hand.next(0.801, PERIOD).is_some());
        assert_eq!(hand.next(0.812, PERIOD), None);
        assert_eq!(hand.next(5.0, PERIOD), None);
    }

    #[test]
    fn clips_in_a_row_end() {
        let mut hand = HandHaptics::default();
        let mut last = 0.0;
        for frame in 0..120 {
            let now = f64::from(frame) * PERIOD;
            if frame < 8 {
                assert!(hand.submit(&[200; 32], now));
            }
            if hand.next(now, PERIOD).is_some() {
                last = now;
            }
        }
        assert!((0.8 - 2.0 * PERIOD..0.8).contains(&last), "{last}");
        assert_eq!(hand.state(2.0), state(256, 0));
    }

    #[test]
    fn constant_empties_the_queue() {
        let mut hand = submitted(&[255; 256]);
        hand.constant.set(1.0, 0.25);
        assert_play(hand.next(0.01, PERIOD), 0.25, 2.5);
        assert_eq!(hand.state(0.01), state(256, 0));
        assert_eq!(hand.next(0.021, PERIOD), None);
    }

    #[test]
    fn short_tick_is_not_lost() {
        for asked in [false, true] {
            let mut hand = submitted(&[255; 3]);
            if asked {
                assert_eq!(hand.state(0.0095), state(256, 0));
            }
            assert_play(hand.next(0.010, PERIOD), 1.0, 0.0125);
            for now in [0.021, 0.032, 1.0] {
                assert_eq!(hand.next(now, PERIOD), None, "{now}");
            }
        }
    }

    #[test]
    fn attack_before_the_first_frame_is_played() {
        let mut clip = [10; 32];
        clip[0] = 255;
        let mut hand = submitted(&clip);
        assert_play(hand.next(0.008, PERIOD), 1.0, 0.025);
        let mut pulses = 0;
        for frame in 1..20 {
            let now = 0.008 + f64::from(frame) * PERIOD;
            if let Some(pulse) = hand.next(now, PERIOD) {
                let Pulse::Play {
                    amplitude, seconds, ..
                } = pulse
                else {
                    panic!("{pulse:?}");
                };
                assert_eq!(amplitude, 10.0 / 255.0);
                assert!(now + seconds <= 0.1 + 1.0 / 320.0, "{now} + {seconds}");
                pulses += 1;
            }
        }
        assert!(pulses > 5, "{pulses}");
    }

    #[test]
    fn late_frame_finds_the_louder_sample() {
        let mut hand = submitted(&[10, 10, 10, 10, 255, 10, 10, 10]);
        assert_play(hand.next(0.0, PERIOD), 10.0 / 255.0, 0.025);
        assert_play(hand.next(0.0225, PERIOD), 1.0, 0.0125);
        assert_eq!(hand.next(0.034, PERIOD), None);
    }

    #[test]
    fn carried_samples_are_not_played_again() {
        let mut hand = submitted(&[200; 32]);
        assert!(hand.next(0.0, PERIOD).is_some());
        assert!(hand.next(0.080, PERIOD).is_some());
        assert_eq!(hand.next(0.1001, PERIOD), None);
    }

    #[test]
    fn missed_silence_is_one_stop() {
        let mut hand = submitted(&[0; 3]);
        assert_eq!(hand.next(0.010, PERIOD), Some(Pulse::Stop));
        assert_eq!(hand.next(0.021, PERIOD), None);
    }

    #[test]
    fn missed_sample_can_be_cleared() {
        let mut hand = submitted(&[255; 3]);
        assert_eq!(hand.state(0.010).queued, 0);
        hand.constant.set(0.0, 0.0);
        assert_eq!(hand.next(0.010, PERIOD), Some(Pulse::Stop));
        assert_eq!(hand.next(0.021, PERIOD), None);

        let mut hand = submitted(&[255; 3]);
        assert_eq!(hand.state(0.010).queued, 0);
        hand = HandHaptics::default();
        assert_eq!(hand.next(0.010, PERIOD), None);
    }

    /// Full, silent, half: no phase may leak into another, whatever the frames do.
    #[test]
    fn clip_keeps_its_phases() {
        let clip = [[255; 64], [255; 64], [0; 64], [128; 64]].concat();
        for rate in [72.0, 90.0, 120.0] {
            let period = 1.0 / rate;
            // The lengths of the frames, in periods.
            for steps in [&[1.0][..], &[2.0], &[1.0, 4.0, 1.5, 3.0, 1.0, 2.5]] {
                for delay in 0..=20 {
                    let mut hand = submitted(&clip);
                    let mut now = f64::from(delay) / 1000.0;
                    let mut phases = Vec::new();
                    let mut end = 0.0;
                    for step in steps.iter().cycle() {
                        if now > 1.0 {
                            break;
                        }
                        let amplitude = match hand.next(now, period) {
                            Some(Pulse::Play {
                                amplitude, seconds, ..
                            }) => {
                                end = now + seconds;
                                Some(amplitude)
                            }
                            Some(Pulse::Stop) => Some(0.0),
                            None => None,
                        };
                        if let Some(amplitude) = amplitude
                            && phases.last() != Some(&amplitude)
                        {
                            phases.push(amplitude);
                        }
                        now += step * period;
                    }
                    let case = format!("{rate} Hz, steps {steps:?}, {delay} ms");
                    assert_eq!(phases, [1.0, 0.0, 128.0 / 255.0], "{case}");
                    let frame = steps.iter().fold(0.0, |a: f64, b| a.max(*b)) * period;
                    assert!((end - 0.8).abs() <= frame, "{case}: ends at {end}");
                }
            }
        }
    }

    #[test]
    fn pad_pulse_ends_once() {
        let mut pad = PadPulse::default();
        assert!(!pad.expired(0.0));
        pad.constant.set(1.0, 0.5);
        assert_eq!(pad.due(0.0), Some([0, 46340]));
        assert!(!pad.expired(2.49));
        assert!(pad.expired(2.5));
        assert!(!pad.expired(2.6));
        assert_eq!(pad.due(2.6), None);
    }

    #[test]
    fn repeated_pad_value_keeps_running() {
        let mut pad = PadPulse::default();
        let mut sent = 0.0;
        for frame in 0..=370 {
            let now = f64::from(frame) * 0.011;
            pad.constant.set(1.0, 0.5);
            if pad.due(now).is_some() {
                sent = now;
            }
            assert!(!pad.expired(now), "{now}");
        }
        assert!(sent > 4.0, "{sent}");
        assert!(!pad.expired(sent + 2.49));
        assert!(pad.expired(sent + 2.51));
    }

    #[test]
    fn new_pad_value_moves_the_end() {
        let mut pad = PadPulse::default();
        pad.constant.set(1.0, 0.5);
        assert!(pad.due(0.0).is_some());
        pad.constant.set(1.0, 0.75);
        assert!(pad.due(2.0).is_some());
        assert!(!pad.expired(4.49));
        assert!(pad.expired(4.5));
    }

    #[test]
    fn pad_stops_by_zero_and_by_reset() {
        let mut pad = PadPulse::default();
        pad.constant.set(1.0, 0.5);
        assert!(pad.due(0.0).is_some());
        pad.constant.set(1.0, 0.0);
        assert_eq!(pad.due(1.0), Some([0, 0]));
        assert!(!pad.expired(9.0));
        assert!(!pad.reset());

        pad.constant.set(1.0, 0.5);
        assert!(pad.due(10.0).is_some());
        // Set again just before the focus is lost: it must not be sent later.
        pad.constant.set(1.0, 0.75);
        assert!(pad.reset());
        assert!(!pad.reset());
        assert!(!pad.expired(99.0));
        assert_eq!(pad.due(99.0), None);
    }
}
