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

pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A value on its way from one number to another.
#[derive(Debug, Clone, Copy)]
pub struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
}

impl Tween {
    pub fn at(value: f32) -> Self {
        Self { from: value, to: value, start: Instant::now(), duration: Duration::ZERO }
    }

    pub fn new(from: f32, to: f32, duration: Duration, cx: &App) -> Self {
        let duration = if cx.reduce_motion() { Duration::ZERO } else { duration };
        Self { from, to, start: Instant::now(), duration }
    }

    pub fn value(&self) -> f32 {
        self.value_with(ease_out)
    }

    pub fn value_with(&self, easing: fn(f32) -> f32) -> f32 {
        if self.is_done() {
            return self.to;
        }
        let t = self.start.elapsed().as_secs_f32() / self.duration.as_secs_f32();
        self.from + (self.to - self.from) * easing(t)
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn is_done(&self) -> bool {
        self.start.elapsed() >= self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn a_still_value_is_done() {
        assert!(Tween::at(0.4).is_done());
        assert_eq!(Tween::at(0.4).value(), 0.4);
    }
}
