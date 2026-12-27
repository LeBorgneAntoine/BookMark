//! Shared timings, so everything in the application moves the same way.

use std::time::{Duration, Instant};

use gpui::{App, SpringConfig};
use gpui_base::{ReduceMotionPreference, set_reduce_motion_preference};

/// Panels and drawers: quick, without overshoot.
pub const PANEL: SpringConfig = SpringConfig::new(420.0, 41.0, 1.0);
/// Objects that follow the pointer: a little livelier.
pub const LIVELY: SpringConfig = SpringConfig::new(300.0, 26.0, 1.0);

pub const FADE: Duration = Duration::from_millis(180);

/// Turns animations off, or leaves the decision to the system.
pub fn reduce(always: bool, cx: &mut App) {
    let preference =
        if always { ReduceMotionPreference::Reduce } else { ReduceMotionPreference::System };
    set_reduce_motion_preference(preference, cx);
}

/// Starts fast and settles gently.
pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Something heavy that goes to its place without ever passing it. It can be sent elsewhere
/// at any time and keeps its speed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    pub at: f32,
    speed: f32,
    /// How fast it gets there: it is close after 6 / `haste` seconds.
    haste: f32,
}

impl Glide {
    pub const fn new(at: f32, haste: f32) -> Self {
        Self { at, speed: 0.0, haste }
    }

    pub fn advance(&mut self, to: f32, seconds: f32) {
        // A critically damped spring, solved exactly so that any frame rate gives the same.
        let distance = self.at - to;
        let pull = self.speed + self.haste * distance;
        let left = (-self.haste * seconds).exp();
        self.at = to + (distance + pull * seconds) * left;
        self.speed = (self.speed - self.haste * pull * seconds) * left;
    }
}

/// Something that rolls after a target that moves in jumps, as a text does after the wheel.
/// It leaves at once and stops cleanly: a spring would crawl over the last pixels, one at a
/// time.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Roll {
    pub at: f32,
    pub speed: f32,
}

impl Roll {
    /// Part of the distance left that is covered in a second.
    const HASTE: f32 = 15.0;
    /// How hard it brakes at the end, in pixels per second, every second.
    const BRAKE: f32 = 2600.0;
    /// How fast it takes speed.
    const GRIP: f32 = 48.0;
    const STEP: f32 = 0.001;

    pub const fn new(at: f32) -> Self {
        Self { at, speed: 0.0 }
    }

    pub fn advance(&mut self, to: f32, seconds: f32) {
        // Small steps of the same length, so that any frame rate gives the same.
        let steps = (seconds / Self::STEP).ceil().max(1.0);
        let step = seconds / steps;
        for _ in 0..steps as usize {
            let distance = to - self.at;
            let far = distance.abs();
            let wanted = (far * Self::HASTE).max((2.0 * Self::BRAKE * far).sqrt());
            let wanted = wanted.copysign(distance);
            let slows = wanted.abs() < self.speed.abs() && wanted * self.speed > 0.0;
            self.speed = if slows {
                wanted
            } else {
                self.speed + (wanted - self.speed) * (Self::GRIP * step).min(1.0)
            };
            let by = self.speed * step;
            if far < 0.05 || (by.abs() >= far && by * distance > 0.0) {
                *self = Self::new(to);
                return;
            }
            self.at += by;
        }
    }
}

/// Time between frames, as the screen shows them. The moment each one is prepared varies a
/// little, and something that moves by that measure trembles.
#[derive(Debug, Default)]
pub struct Pace {
    last: Option<Instant>,
    period: f32,
    /// Time that passed and was not given yet.
    owed: f32,
}

impl Pace {
    /// Longest step. After a pause, things go on from where they were.
    const LONGEST: f32 = 0.05;

    /// Nothing moves any more.
    pub fn rest(&mut self) {
        *self = Self { period: self.period, ..Self::default() };
    }

    /// Seconds to move by in the frame being prepared.
    pub fn next(&mut self, now: Instant) -> f32 {
        match self.last.replace(now) {
            Some(last) => self.smooth((now - last).as_secs_f32()),
            None if self.period > 0.0 => self.period,
            None => 1.0 / 120.0,
        }
    }

    fn smooth(&mut self, real: f32) -> f32 {
        if self.period == 0.0 {
            self.period = real.clamp(0.002, Self::LONGEST);
        }
        let late = real > self.period * 1.6;
        self.period += (real.min(Self::LONGEST) - self.period) * 0.1;
        if late {
            // A frame was missed: what it should have shown is not shown later.
            let owed = std::mem::take(&mut self.owed);
            return (real + owed).clamp(0.0, Self::LONGEST);
        }
        self.owed += real - self.period;
        let given = self.owed * 0.1;
        self.owed -= given;
        (self.period + given).max(0.0)
    }
}

pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glide_arrives_without_passing_and_at_any_frame_rate() {
        let run = |frames: usize| {
            let mut glide = Glide::new(0.0, 12.0);
            for _ in 0..frames {
                let before = glide.at;
                glide.advance(1.0, 0.3 / frames as f32);
                assert!(glide.at > before && glide.at < 1.0);
            }
            glide.at
        };
        assert!((run(10) - run(90)).abs() < 1e-3);
        let mut glide = Glide::new(0.0, 12.0);
        (0..60).for_each(|_| glide.advance(1.0, 1.0 / 60.0));
        assert!(glide.at > 0.999);
        // Sent back, it does not jump.
        let before = glide.at;
        glide.advance(0.0, 1.0 / 60.0);
        assert!(glide.at < before && glide.at > 0.95);
    }

    #[test]
    fn a_roll_leaves_at_once_and_stops_without_crawling() {
        let run = |frames: usize, seconds: f32| {
            let mut roll = Roll::new(0.0);
            for _ in 0..frames {
                let before = roll.at;
                roll.advance(130.0, seconds / frames as f32);
                assert!(roll.at >= before && roll.at <= 130.0);
            }
            roll.at
        };
        assert!((run(12, 0.1) - run(48, 0.1)).abs() < 1.0, "any frame rate gives the same");
        assert!(run(24, 0.1) > 60.0);
        assert_eq!(run(96, 0.4), 130.0);
        // It turns around without a jump.
        let mut roll = Roll::new(0.0);
        roll.advance(400.0, 0.08);
        let (at, speed) = (roll.at, roll.speed);
        roll.advance(0.0, 0.004);
        assert!((roll.at - at).abs() <= speed * 0.004 + 0.5);
    }

    #[test]
    fn a_steady_pace_hides_when_frames_were_prepared() {
        let mut pace = Pace::default();
        let real: Vec<f32> = (0..200).map(|i| if i % 2 == 0 { 0.0032 } else { 0.0051 }).collect();
        let given: Vec<f32> = real.iter().map(|real| pace.smooth(*real)).collect();
        let late = &given[100..];
        let (low, high) = late.iter().fold((1.0_f32, 0.0_f32), |(l, h), g| (l.min(*g), h.max(*g)));
        assert!(high - low < 0.0004, "{low} {high}");
        // In the end no time is lost.
        let (real, given) = (real.iter().sum::<f32>(), given.iter().sum::<f32>());
        assert!((real - given).abs() < 0.004);
        assert!(pace.smooth(0.0125) > 0.011, "a missed frame is caught up at once");
        assert!(pace.smooth(9.0) <= Pace::LONGEST);
    }

    #[test]
    fn easings_start_and_end_where_they_should() {
        for easing in [ease_out, ease_in_out] {
            assert_eq!(easing(-1.0), 0.0);
            assert_eq!(easing(0.0), 0.0);
            assert_eq!(easing(1.0), 1.0);
            assert_eq!(easing(2.0), 1.0);
            assert!((0..100).all(|i| easing(i as f32 / 100.0) <= easing((i + 1) as f32 / 100.0)));
        }
    }
}
