//! Shape of a sheet of paper on its way from one side of the book to the other.
//!
//! Lengths are in page widths. The origin is the spine, x grows to the right, y towards the
//! bottom of the page, and z comes towards the reader.

use std::f32::consts::PI;

/// Distance from the reader's eye to the table.
const EYE: f32 = 5.0;
/// Slices of the sheet from the spine to its free edge.
pub(super) const SLICES: usize = 64;

/// How a sheet is held at one moment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pose {
    /// It lies on the right at 0 and on the left at 1.
    pub progress: f32,
    /// How far the free edge runs ahead of the spine, towards the left. Negative when the
    /// edge trails behind.
    pub bend: f32,
    /// How far the bottom of the sheet runs ahead of its top, towards the left.
    pub twist: f32,
}

/// A point of the sheet as the reader sees it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Spot {
    pub x: f32,
    /// Magnification: what is closer looks larger.
    pub scale: f32,
    /// Height above the book.
    pub z: f32,
    /// 0 when the sheet lies on the right there, π when it lies on the left.
    pub angle: f32,
}

impl Pose {
    /// Progress of one horizontal line of the page. `v` goes from 0 at the top to 1.
    fn line(&self, v: f32) -> f32 {
        // Both ends of the way are flat, so nothing may be ahead there.
        let room = 4.0 * self.progress * (1.0 - self.progress);
        (self.progress + self.twist * (v - 0.5) * room).clamp(0.0, 1.0)
    }

    /// Angle at a distance `s` of the spine.
    fn angle(&self, progress: f32, s: f32) -> f32 {
        let lag = if self.bend > 0.0 { 1.0 - s } else { s };
        let bend = self.bend.abs();
        let t = (progress * (1.0 + bend) - bend * lag).clamp(0.0, 1.0);
        // A sheet has no sharp corner anywhere, not even where it leaves the book.
        PI * t * t * (3.0 - 2.0 * t)
    }

    /// Calls `each` with the points of a horizontal line, from the spine to the free edge.
    pub(super) fn trace(&self, v: f32, mut each: impl FnMut(usize, Spot)) {
        let progress = self.line(v);
        let step = 1.0 / SLICES as f32;
        let (mut x, mut z) = (0.0_f32, 0.0_f32);
        for index in 0..=SLICES {
            let s = index as f32 * step;
            if index > 0 {
                let (sin, cos) = self.angle(progress, s - step / 2.0).sin_cos();
                x += cos * step;
                z += sin * step;
            }
            let scale = EYE / (EYE - z);
            each(index, Spot { x: x * scale, scale, z, angle: self.angle(progress, s) });
        }
    }

    /// Where the point at `s` from the spine is seen.
    fn seen_at(&self, s: f32, v: f32) -> f32 {
        let (wanted, mut x) = (s.clamp(0.0, 1.0) * SLICES as f32, 0.0);
        let mut before = 0.0;
        self.trace(v, |index, spot| {
            let past = index as f32 - wanted;
            if past <= 0.0 {
                x = spot.x;
            } else if past < 1.0 {
                x = before + (spot.x - before) * (1.0 - past);
            }
            before = spot.x;
        });
        x
    }

    /// The progress that brings the point at `s` and `v` of the sheet under a pointer at `x`,
    /// keeping its bend and twist.
    pub fn reaching(&self, s: f32, v: f32, x: f32) -> f32 {
        if x >= s {
            return 0.0;
        }
        if x <= -s {
            return 1.0;
        }
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..16 {
            let middle = (low + high) / 2.0;
            if (Pose { progress: middle, ..*self }).seen_at(s, v) > x {
                low = middle;
            } else {
                high = middle;
            }
        }
        (low + high) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pose: Pose, v: f32) -> Vec<Spot> {
        let mut spots = Vec::new();
        pose.trace(v, |_, spot| spots.push(spot));
        spots
    }

    #[test]
    fn a_sheet_starts_and_ends_flat_however_it_is_held() {
        for bend in [-0.5, 0.0, 0.5] {
            for twist in [-0.3, 0.3] {
                for v in [0.0, 1.0] {
                    let right = line(Pose { progress: 0.0, bend, twist }, v);
                    assert!((right[SLICES].x - 1.0).abs() < 1e-4 && right[SLICES].z == 0.0);
                    let left = line(Pose { progress: 1.0, bend, twist }, v);
                    assert!((left[SLICES].x + 1.0).abs() < 1e-4 && left[SLICES].z.abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn a_sheet_never_goes_through_the_book_nor_stretches() {
        for step in 0..=40 {
            for bend in [-0.4, 0.0, 0.45] {
                let pose = Pose { progress: step as f32 / 40.0, bend, twist: 0.2 };
                let spots = line(pose, 0.8);
                assert!(spots.iter().all(|spot| spot.z >= -1e-5 && spot.scale < 1.3));
                // Later points are higher: painting from the spine outwards is always right.
                assert!(spots.windows(2).all(|pair| pair[1].z >= pair[0].z - 1e-5));
            }
        }
    }

    #[test]
    fn a_held_point_stays_under_the_pointer() {
        for (bend, twist) in [(0.45, 0.2), (0.0, 0.0), (-0.45, -0.2)] {
            for s in [0.7, 0.9, 1.0] {
                for x in [0.6, 0.2, -0.1, -0.5] {
                    let held = Pose { progress: 0.0, bend, twist };
                    let progress = held.reaching(s, 0.9, x);
                    let seen = Pose { progress, ..held }.seen_at(s, 0.9);
                    assert!((seen - x).abs() < 0.01, "{seen} for {x}");
                }
            }
        }
        assert_eq!(Pose::default().reaching(0.9, 0.5, 1.4), 0.0);
        assert_eq!(Pose::default().reaching(0.9, 0.5, -1.4), 1.0);
    }
}
