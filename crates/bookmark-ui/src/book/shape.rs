//! Shape of a book standing on a shelf.
//!
//! Lengths are in page widths. The origin is the spine, x grows to the right, and z comes
//! towards the reader.

/// Distance from the reader's eye to the table.
const EYE: f32 = 5.5;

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
    // Every column covers whole steps, even at the edges of the sheet: a thinner one is
    // painted over a whole pixel but only shaded in part, and shows as a pale line. The
    // grid starts at the origin, since the edges can be anywhere.
    let end = (last.x / width).round();
    let mut index = (first.x / width).round();
    let mut left = at(index * width);
    while index < end {
        index += 1.0;
        let right = at(index * width);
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
    }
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
    fn columns_stay_on_the_grid() {
        let step = 1.0 / 583.0;
        for yaw in [0.0, 0.13, 0.31, 0.5] {
            for column in closed_book(yaw, 0.16, step) {
                for at in [column.left / step, column.right / step] {
                    assert!((at - at.round()).abs() < 0.03, "{at} at {yaw}");
                }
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
