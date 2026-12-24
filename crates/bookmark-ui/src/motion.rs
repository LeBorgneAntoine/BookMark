//! Shared timings, so everything in the application moves the same way.

use std::time::Duration;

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
