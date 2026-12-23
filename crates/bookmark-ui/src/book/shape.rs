//! Shape of a turning leaf and of a book standing on a shelf.
//!
//! Lengths are in page widths. The origin is the spine, x grows to the right, and z comes
//! towards the reader.

use std::f32::consts::PI;

/// Distance from the reader's eye to the table.
const EYE: f32 = 5.5;
const SEGMENTS: usize = 64;
/// How far the free edge of a sheet of paper runs ahead of the spine.
pub const PAPER: f32 = 0.42;
/// Covers do not bend.
pub const BOARD: f32 = 0.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Front,
    Back,
}

/// A narrow upright slice of a page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    pub face: Face,
    /// Where it is drawn, from the spine.
    pub left: f32,
    pub right: f32,
    /// The part of the page it shows, 0 being the left edge of that page.
    pub from: f32,
    pub to: f32,
    /// Height, 1 being that of a page lying flat.
    pub scale: f32,
    /// How much the light misses it, from 0 to 1.
    pub shade: f32,
}

/// A point of a surface seen from above, already in perspective.
#[derive(Debug, Clone, Copy)]
struct Point {
    x: f32,
    u: f32,
    scale: f32,
    shade: f32,
}

fn project(x: f32, z: f32) -> (f32, f32) {
    let scale = EYE / (EYE - z);
    (x * scale, scale)
}

/// Angle, in turns of 180°, of the sheet at a distance `s` of the spine.
fn angle(s: f32, progress: f32, bend: f32) -> f32 {
    let t = (progress * (1.0 + bend) - bend * (1.0 - s)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The sheet from the spine to its free edge.
fn sheet(progress: f32, bend: f32) -> Vec<Point> {
    let step = 1.0 / SEGMENTS as f32;
    let (mut x, mut z) = (0.0_f32, 0.0_f32);
    let mut points = Vec::with_capacity(SEGMENTS + 1);
    for index in 0..=SEGMENTS {
        let s = index as f32 * step;
        if index > 0 {
            let (sin, cos) = (angle(s - step / 2.0, progress, bend) * PI).sin_cos();
            x += cos * step;
            z += sin * step;
        }
        let shade = (angle(s, progress, bend) * PI).sin().clamp(0.0, 1.0);
        let (x, scale) = project(x, z);
        points.push(Point { x, u: s, scale, shade });
    }
    points
}

/// Shape of a leaf on its way from the right (0) to the left (1), as columns no wider than
/// `width`. They are in painting order: later ones cover earlier ones.
pub fn leaf(progress: f32, bend: f32, width: f32) -> Vec<Column> {
    let points = sheet(progress.clamp(0.0, 1.0), bend);
    let mut columns = Vec::new();
    let mut start = 0;
    while start + 1 < points.len() {
        let rightwards = points[start + 1].x >= points[start].x;
        let mut end = start + 1;
        while end + 1 < points.len() && (points[end + 1].x >= points[end].x) == rightwards {
            end += 1;
        }
        let run = &points[start..=end];
        if rightwards {
            slice(run, Face::Front, width, 0.34, &mut columns);
        } else {
            // Seen from behind, the free edge is on the left of the page.
            let run: Vec<_> =
                run.iter().rev().map(|point| Point { u: 1.0 - point.u, ..*point }).collect();
            slice(&run, Face::Back, width, 0.22, &mut columns);
        }
        start = end;
    }
    columns
}

/// Cuts a surface into columns. `points` go from left to right.
fn slice(points: &[Point], face: Face, width: f32, darkness: f32, columns: &mut Vec<Column>) {
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return };
    let mut segment = 0;
    let mut at = |x: f32| {
        while segment + 2 < points.len() && points[segment + 1].x < x {
            segment += 1;
        }
        let (a, b) = (points[segment], points[segment + 1]);
        let t = if b.x > a.x { ((x - a.x) / (b.x - a.x)).clamp(0.0, 1.0) } else { 1.0 };
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Point { x, u: mix(a.u, b.u), scale: mix(a.scale, b.scale), shade: mix(a.shade, b.shade) }
    };
    let mut left = at(first.x);
    let mut index = 1;
    while left.x < last.x {
        let x = (first.x + index as f32 * width).min(last.x);
        let right = at(x);
        columns.push(Column {
            face,
            left: left.x,
            right: right.x,
            from: left.u,
            to: right.u,
            scale: (left.scale + right.scale) / 2.0,
            shade: (left.shade + right.shade) / 2.0 * darkness,
        });
        left = right;
        index += 1;
    }
}

/// How far a leaf reaches on the left and on the right of the spine.
pub fn extent(columns: &[Column]) -> (f32, f32) {
    columns.iter().fold((0.0, 0.0), |(left, right), column| {
        (f32::min(left, column.left), f32::max(right, column.right))
    })
}

/// Progress of a leaf whose free edge follows a pointer at `x`.
pub fn progress_at(x: f32, bend: f32) -> f32 {
    if x >= 1.0 {
        return 0.0;
    }
    if x <= -1.0 {
        return 1.0;
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..14 {
        let middle = (low + high) / 2.0;
        let edge = sheet(middle, bend)[SEGMENTS].x;
        if edge > x { low = middle } else { high = middle }
    }
    (low + high) / 2.0
}

/// A closed book turned by `yaw` radians, so that its spine shows on the left. Its centre
/// is the origin. `Front` is the cover and `Back` the spine.
pub fn closed_book(yaw: f32, thickness: f32, width: f32) -> Vec<Column> {
    let (sin, cos) = yaw.sin_cos();
    let depth = thickness / 2.0;
    let place = |x: f32, z: f32| project(x * cos + z * sin, z * cos - x * sin - depth);
    let edge = |from: (f32, f32), to: (f32, f32), shade: f32| -> Vec<Point> {
        (0..=16)
            .map(|index| {
                let u = index as f32 / 16.0;
                let x = from.0 + (to.0 - from.0) * u;
                let z = from.1 + (to.1 - from.1) * u;
                let (x, scale) = place(x, z);
                Point { x, u, scale, shade }
            })
            .collect()
    };
    let mut columns = Vec::new();
    let spine = edge((-0.5, -depth), (-0.5, depth), 1.0);
    if spine[16].x > spine[0].x {
        slice(&spine, Face::Back, width, 0.35, &mut columns);
    }
    slice(&edge((-0.5, depth), (0.5, depth), sin.abs()), Face::Front, width, 0.3, &mut columns);
    columns
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn a_leaf_at_rest_lies_flat_on_its_side() {
        let right = leaf(0.0, PAPER, 0.01);
        assert!(right.iter().all(|c| c.face == Face::Front && near(c.scale, 1.0)));
        assert!(right.iter().all(|c| near(c.left, c.from) && near(c.right, c.to)));
        assert_eq!(extent(&right), (0.0, right.last().unwrap().right));
        assert!(near(extent(&right).1, 1.0));

        let left = leaf(1.0, PAPER, 0.01);
        assert!(left.iter().all(|c| c.face == Face::Back && c.shade < 1e-3));
        assert!(left.iter().all(|c| near(c.left + 1.0, c.from) && near(c.right + 1.0, c.to)));
    }

    #[test]
    fn a_turning_leaf_shows_each_part_of_the_page_at_most_once() {
        for bend in [PAPER, BOARD] {
            for step in 1..40 {
                let columns = leaf(step as f32 / 40.0, bend, 0.005);
                assert!(!columns.is_empty());
                for face in [Face::Front, Face::Back] {
                    let shown: Vec<_> = columns.iter().filter(|c| c.face == face).collect();
                    for pair in shown.windows(2) {
                        assert!(pair[1].from >= pair[0].to - 1e-4, "{bend} {step} {face:?}");
                        assert!(near(pair[1].left, pair[0].right), "gap at {step}");
                    }
                }
                for column in &columns {
                    assert!(column.right - column.left <= 0.005 + 1e-4);
                    assert!((0.0..=1.0).contains(&column.from) && column.to <= 1.0 + 1e-4);
                    assert!((1.0..1.3).contains(&column.scale));
                    assert!((0.0..=1.0).contains(&column.shade));
                }
            }
        }
    }

    #[test]
    fn a_leaf_moves_steadily_to_the_left() {
        let edge = |progress| {
            let columns = leaf(progress, PAPER, 0.01);
            let (left, right) = extent(&columns);
            left + right
        };
        let positions: Vec<_> = (0..=20).map(|i| edge(i as f32 / 20.0)).collect();
        assert!(positions.windows(2).all(|pair| pair[1] <= pair[0] + 0.01), "{positions:?}");
    }

    #[test]
    fn a_dragged_leaf_follows_the_pointer() {
        for bend in [PAPER, BOARD] {
            assert_eq!(progress_at(1.4, bend), 0.0);
            assert_eq!(progress_at(-7.0, bend), 1.0);
            for x in [0.9, 0.5, 0.0, -0.4, -0.95] {
                let edge = sheet(progress_at(x, bend), bend)[SEGMENTS].x;
                assert!((edge - x).abs() < 0.005, "{x}: {edge}");
            }
        }
    }

    #[test]
    fn a_closed_book_shows_its_spine_only_when_turned() {
        let facing = closed_book(0.0, 0.16, 0.01);
        assert!(facing.iter().all(|c| c.face == Face::Front));
        let turned = closed_book(0.4, 0.16, 0.01);
        let spine = turned.iter().filter(|c| c.face == Face::Back).map(|c| c.right);
        let cover = turned.iter().filter(|c| c.face == Face::Front).map(|c| c.left);
        let (spine, cover) = (spine.fold(f32::MIN, f32::max), cover.fold(f32::MAX, f32::min));
        assert!(near(spine, cover));
        // The side closest to the reader is taller.
        let covers: Vec<_> = turned.iter().filter(|c| c.face == Face::Front).collect();
        assert!(covers[0].scale > covers.last().unwrap().scale);
    }
}
