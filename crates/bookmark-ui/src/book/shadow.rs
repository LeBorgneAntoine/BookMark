//! Shadow of a sheet on the pages under it.
//!
//! The footprint of the sheet is drawn small, sorted by height into a few layers, and each
//! layer is blurred: the higher the sheet, the softer its shadow. It is then enlarged,
//! which cannot be seen on something that soft.

use rayon::prelude::*;

/// Cells in the width of a page.
const DETAIL: f32 = 64.0;
/// The shadow is worked out this far around the pages, so that it does not end with them.
const AROUND: f32 = 0.4;
/// Heights of the layers in page widths, and how dark each one is. Nothing under a sheet
/// that lies down.
const LAYERS: [(f32, f32); 5] = [(0.0, 0.0), (0.05, 0.56), (0.15, 0.62), (0.4, 0.58), (1.0, 0.44)];

/// How far a shadow goes, in page widths, for a sheet at a height.
pub fn reach(z: f32) -> f32 {
    0.055 + 0.5 * z.max(0.0)
}

pub struct Shadow {
    width: usize,
    height: usize,
    cells: Vec<f32>,
}

impl Shadow {
    /// `lines` are the points of the sheet from its top to its bottom, as `[x, y, z]` in
    /// page widths from the top of the spine. `height` is that of the pages.
    pub fn under(lines: &[Vec<[f32; 3]>], height: f32) -> Self {
        let width = ((1.0 + AROUND) * 2.0 * DETAIL).ceil() as usize + 1;
        let height = ((height + AROUND * 2.0) * DETAIL).ceil() as usize + 1;
        let layers: Vec<Vec<f32>> = (1..LAYERS.len())
            .into_par_iter()
            .map(|layer| {
                let mut cells = footprint(lines, layer, width, height);
                let radius = (reach(LAYERS[layer].0) * DETAIL / 3.0).round() as usize;
                for _ in 0..3 {
                    cells = blurred(&cells, width, radius);
                    cells = blurred(&cells, height, radius);
                }
                cells
            })
            .collect();
        let cells = (0..width * height)
            .map(|at| {
                let lit = layers
                    .iter()
                    .zip(&LAYERS[1..])
                    .fold(1.0, |lit, (cells, (_, dark))| lit * (1.0 - dark * cells[at].min(1.0)));
                1.0 - lit
            })
            .collect();
        Self { width, height, cells }
    }

    /// Darkness at a point of the pages, from 0 to 1.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = to_cells(x, y);
        let x = x.clamp(0.0, (self.width - 2) as f32);
        let y = y.clamp(0.0, (self.height - 2) as f32);
        let start = y as usize * self.width + x as usize;
        let (right, down) = (x.fract(), y.fract());
        let mix = |at: usize| self.cells[at] * (1.0 - right) + self.cells[at + 1] * right;
        mix(start) * (1.0 - down) + mix(start + self.width) * down
    }
}

fn to_cells(x: f32, y: f32) -> (f32, f32) {
    ((x + 1.0 + AROUND) * DETAIL, (y + AROUND) * DETAIL)
}

/// How much of each cell a layer of the sheet covers.
fn footprint(lines: &[Vec<[f32; 3]>], layer: usize, width: usize, height: usize) -> Vec<f32> {
    let mut cells = vec![0.0; width * height];
    let here = LAYERS[layer].0;
    let below = LAYERS[layer - 1].0;
    let above = LAYERS.get(layer + 1).map(|layer| layer.0);
    // Every point belongs to the two layers around it, in proportion.
    let share = |z: f32| match above {
        _ if z <= here => ((z - below) / (here - below)).max(0.0),
        Some(above) => ((above - z) / (above - here)).max(0.0),
        None => 1.0,
    };
    for pair in lines.windows(2) {
        let (upper, lower) = (&pair[0], &pair[1]);
        for column in 0..upper.len().min(lower.len()).saturating_sub(1) {
            let corners = [upper[column], upper[column + 1], lower[column], lower[column + 1]];
            let [a, b, c, d] = corners;
            let area = ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs()
                * DETAIL
                * DETAIL;
            if corners.iter().all(|corner| share(corner[2]) == 0.0) {
                continue;
            }
            let steps = ((c[1] - a[1]).abs() * DETAIL).ceil().max(1.0);
            for step in 0..steps as usize {
                let t = (step as f32 + 0.5) / steps;
                let mid =
                    |axis: usize| ((a[axis] + b[axis]) * (1.0 - t) + (c[axis] + d[axis]) * t) * 0.5;
                let weight = area / steps * share(mid(2));
                let (x, y) = to_cells(mid(0), mid(1));
                if x < 0.0 || y < 0.0 || x >= (width - 1) as f32 || y >= (height - 1) as f32 {
                    continue;
                }
                let (right, down) = (x.fract(), y.fract());
                let start = y as usize * width + x as usize;
                cells[start] += weight * (1.0 - right) * (1.0 - down);
                cells[start + 1] += weight * right * (1.0 - down);
                cells[start + width] += weight * (1.0 - right) * down;
                cells[start + width + 1] += weight * right * down;
            }
        }
    }
    cells
}

/// Blurs along rows of `width` cells and turns the grid on its side: doing it twice blurs
/// both ways and brings the grid back.
fn blurred(cells: &[f32], width: usize, radius: usize) -> Vec<f32> {
    let rows = cells.len() / width;
    let share = 1.0 / (radius * 2 + 1) as f32;
    let mut result = vec![0.0; cells.len()];
    for (y, row) in cells.chunks_exact(width).enumerate() {
        let mut sum: f32 = row.iter().take(radius).sum();
        for x in 0..width {
            sum += row.get(x + radius).copied().unwrap_or(0.0);
            result[x * rows + y] = sum * share;
            if x >= radius {
                sum -= row[x - radius];
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat rectangle at a height, from the spine to `x` and between two heights.
    fn board(x: f32, top: f32, bottom: f32, z: f32) -> Vec<Vec<[f32; 3]>> {
        (0..=14)
            .map(|row| {
                let y = top + (bottom - top) * row as f32 / 14.0;
                (0..=64).map(|at| [x * at as f32 / 64.0, y, z]).collect()
            })
            .collect()
    }

    #[test]
    fn a_sheet_lying_down_casts_nothing() {
        let shadow = Shadow::under(&board(1.0, 0.0, 1.4, 0.0), 1.4);
        assert!(shadow.cells.iter().all(|dark| *dark == 0.0));
    }

    #[test]
    fn a_higher_sheet_casts_a_softer_shadow() {
        let width = |z: f32| {
            let shadow = Shadow::under(&board(0.5, 0.0, 1.4, z), 1.4);
            let darkest = shadow.at(0.25, 0.7);
            let seen = |x: &i32| {
                let dark = shadow.at(*x as f32 / 200.0, 0.7);
                dark > darkest * 0.05 && dark < darkest * 0.95
            };
            (60..200).filter(seen).count()
        };
        assert!(width(0.15) > width(0.05));
        assert!(width(0.4) > width(0.15) * 3 / 2);
    }

    #[test]
    fn it_fades_in_every_direction_around_a_corner() {
        let shadow = Shadow::under(&board(0.5, 0.0, 1.0, 0.3), 1.4);
        for (x, y) in [(1.0, 0.0), (0.0, 1.0), (0.7, 0.7)] {
            let along: Vec<_> = (0..60)
                .map(|step| step as f32 * 0.01)
                .map(|far| shadow.at(0.4 + x * far, 0.9 + y * far))
                .collect();
            assert!(along[0] > 0.2 && along[59] < 0.01, "{along:?}");
            assert!(along.windows(2).all(|w| w[1] <= w[0] + 1e-4 && w[0] - w[1] < 0.03));
        }
    }
}
