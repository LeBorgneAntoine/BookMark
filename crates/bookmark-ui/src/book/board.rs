//! Boards of a hard cover: thick, covered with cloth, with round corners.
//!
//! The same board is drawn whether it lies on the table or turns, so nothing changes when it
//! lands. Lengths are in page widths.

use rayon::prelude::*;

/// Page units in the width of a page.
const PAGE: f32 = 480.0;
/// How far boards stick out around the pages.
pub const RIM: f32 = 9.0 / PAGE;
pub(super) const RADIUS: f32 = 8.0 / PAGE;
pub(super) const THICKNESS: f32 = 8.0 / PAGE;
/// How much of the thickness is seen below a board that lies down.
pub const LIP: f32 = 3.6 / PAGE;
/// The cloth goes round the edges of the board.
const BEVEL: f32 = 3.2 / PAGE;

pub(super) type Bgr = [f32; 3];
type Bgra = [u8; 4];

/// An image with its size.
pub(super) struct Sheet {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Bgra>,
}

/// Which side of the board is seen.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Face {
    /// The spine is on its left.
    Outside,
    /// Cloth folded in around the endpaper. The spine is on its right.
    Inside,
    /// The other board, under the pages: like the inside, with the spine on its left.
    Under,
}

/// A sheet of one colour, as large as a board around a page of `page` pixels.
pub(super) fn blank(page: (f32, f32), color: Bgr) -> Sheet {
    let width = (page.0 * (1.0 + RIM)).round().max(1.0) as usize;
    let height = (page.1 + page.0 * RIM * 2.0).round().max(1.0) as usize;
    let [b, g, r] = color.map(|value| value.round() as u8);
    Sheet { width, height, pixels: vec![[b, g, r, 255]; width * height] }
}

/// Puts an endpaper on the inside of a board.
pub(super) fn line(board: &mut Sheet, paper: &[Bgra], width: usize) {
    let height = paper.len() / width.max(1);
    let (left, top) = (board.width.saturating_sub(width), board.height.saturating_sub(height) / 2);
    let rows = board.pixels.chunks_exact_mut(board.width).skip(top);
    for (row, paper) in rows.zip(paper.chunks_exact(width)) {
        let count = width.min(row.len() - left);
        row[left..left + count].copy_from_slice(&paper[..count]);
    }
}

/// Rounds the edges of a board with light.
pub(super) fn finish(board: &mut Sheet, face: Face) {
    let (width, height) = (board.width as f32, board.height as f32);
    let unit = width / (1.0 + RIM);
    let (radius, bevel, rim) = (RADIUS * unit, BEVEL * unit, RIM * unit);
    board.pixels.par_chunks_exact_mut(board.width).enumerate().for_each(|(y, row)| {
        let y = y as f32 + 0.5;
        for (x, pixel) in row.iter_mut().enumerate() {
            let x = x as f32 + 0.5;
            // Distances to the free edge and to the closest of the two others.
            let free = if face == Face::Inside { x } else { width - x };
            let (side, up) = (y.min(height - y), if y < height / 2.0 { -1.0 } else { 1.0 });
            let out = if face == Face::Inside { -1.0 } else { 1.0 };
            let (depth, normal) = if free < radius && side < radius {
                let (dx, dy) = (radius - free, radius - side);
                let far = dx.hypot(dy).max(1e-3);
                (radius - far, (dx / far * out, dy / far * up))
            } else if free < side {
                (free, (out, 0.0))
            } else {
                (side, (0.0, up))
            };
            let mut light = 0.0;
            if depth < bevel {
                let turn = 1.0 - depth.max(0.0) / bevel;
                // The lamp is above, and a little to the left.
                light += turn * turn * (normal.0 * -0.35 + normal.1 * -0.9) * 0.34;
            }
            if face != Face::Outside {
                // The endpaper is glued over the cloth: a fine line all around.
                let inwards = free.min(side) - rim;
                light -= 0.20 * (1.0 - (inwards + 0.5).abs() / (0.0022 * unit).max(0.7)).max(0.0);
            }
            if light != 0.0 {
                for channel in &mut pixel[..3] {
                    let value = f32::from(*channel);
                    let lit = if light > 0.0 {
                        value + (255.0 - value) * light * 0.7
                    } else {
                        value * (1.0 + light * 1.3)
                    };
                    *channel = lit.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    });
}

/// Outline of a board from its spine, along the bottom, the free edge, then the top: `(s, y)`
/// in pixels, for a board of `width` by `height`.
pub(super) fn outline(width: f32, height: f32, radius: f32) -> Vec<(f32, f32)> {
    const STEPS: usize = 8;
    let mut points = vec![(0.0, height)];
    let arc = |points: &mut Vec<(f32, f32)>, top: bool| {
        for step in 0..=STEPS {
            let turn = step as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2;
            let turn = if top { std::f32::consts::FRAC_PI_2 - turn } else { turn };
            let down = radius * (1.0 - turn.cos());
            let x = width - radius + radius * turn.sin();
            points.push((x, if top { down } else { height - down }));
        }
    };
    arc(&mut points, false);
    arc(&mut points, true);
    points.push((0.0, 0.0));
    points
}

/// Smallest convex shape around points. That of a board is what it covers on the screen.
pub(super) fn hull(mut points: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let half = |points: &mut dyn Iterator<Item = (f32, f32)>| {
        let mut chain: Vec<(f32, f32)> = Vec::new();
        for p in points {
            while let [.., a, b] = chain[..]
                && (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) <= 0.0
            {
                chain.pop();
            }
            chain.push(p);
        }
        chain.pop();
        chain
    };
    let mut hull = half(&mut points.iter().copied());
    hull.extend(half(&mut points.iter().rev().copied()));
    hull
}

/// How much of each pixel of a row a convex shape covers. `cover` starts at pixel `left`.
pub(super) fn cover_row(hull: &[(f32, f32)], y: i32, left: i32, cover: &mut [f32]) {
    const PARTS: usize = 8;
    cover.fill(0.0);
    for part in 0..PARTS {
        let at = y as f32 + (part as f32 + 0.5) / PARTS as f32;
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for (index, a) in hull.iter().enumerate() {
            let b = hull[(index + 1) % hull.len()];
            if (a.1 <= at) != (b.1 <= at) {
                let x = a.0 + (b.0 - a.0) * (at - a.1) / (b.1 - a.1);
                (low, high) = (low.min(x), high.max(x));
            }
        }
        if low >= high {
            continue;
        }
        let (low, high) = (low - left as f32, high - left as f32);
        let last = (high.ceil().max(0.0) as usize).min(cover.len());
        for (x, cover) in cover[..last].iter_mut().enumerate().skip(low.max(0.0) as usize) {
            let x = x as f32;
            *cover += (high.min(x + 1.0) - low.max(x)).max(0.0) / PARTS as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hull_covers_what_it_should() {
        let square = hull(vec![(1.5, 1.0), (4.0, 1.0), (4.0, 3.0), (1.5, 3.0), (2.0, 2.0)]);
        assert_eq!(square.len(), 4);
        let mut cover = [0.0; 6];
        cover_row(&square, 1, 0, &mut cover);
        assert_eq!(cover, [0.0, 0.5, 1.0, 1.0, 0.0, 0.0]);
        cover_row(&square, 3, 0, &mut cover);
        assert_eq!(cover, [0.0; 6]);
    }

    #[test]
    fn an_outline_stays_in_its_board() {
        let points = outline(100.0, 200.0, 8.0);
        assert!(points.iter().all(|p| (0.0..=100.001).contains(&p.0)));
        assert!(points.iter().all(|p| (0.0..=200.0).contains(&p.1)));
        assert!(points.iter().any(|p| (p.0 - 100.0).abs() < 1e-3));
        assert!(!points.contains(&(100.0, 0.0)), "corners are round");
    }

    #[test]
    fn the_endpaper_leaves_the_same_cloth_on_three_sides() {
        let page = (480.0, 690.0);
        let mut board = blank(page, [80.0, 60.0, 40.0]);
        assert_eq!((board.width, board.height), (489, 708));
        line(&mut board, &vec![[200; 4]; 480 * 690], 480);
        let paper = |x: usize, y: usize| board.pixels[y * board.width + x] == [200; 4];
        assert!(!paper(8, 300) && paper(9, 300) && paper(488, 300));
        assert!(!paper(200, 8) && paper(200, 9) && paper(200, 698) && !paper(200, 699));
    }
}
