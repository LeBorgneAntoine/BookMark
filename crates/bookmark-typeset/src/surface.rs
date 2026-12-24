//! What light does to a sheet of paper: the shadow of the fold, and the grain.
//!
//! Both are part of the page's image, so they follow it when it turns and nothing changes
//! when it lands. Values are computed with fractions and dithered: a slow gradient rounded
//! to 256 levels would show as stripes.

use std::sync::Arc;

use image::RgbaImage;

use crate::{PAGE_WIDTH, Side};

/// Sizes kept: the open book and the preview in the settings.
const KEPT: usize = 2;

/// How much each pixel of a sheet differs from flat paper, around 0.
#[derive(Debug)]
struct Grain {
    width: u32,
    height: u32,
    values: Vec<f32>,
}

/// Grain is slow to compute and only depends on the size of the page.
#[derive(Debug, Default)]
pub(crate) struct Surfaces {
    grains: Vec<Arc<Grain>>,
}

impl Surfaces {
    fn grain(&mut self, width: u32, height: u32) -> Arc<Grain> {
        if let Some(at) = self.grains.iter().position(|g| (g.width, g.height) == (width, height)) {
            // The most recent one is last.
            let grain = self.grains.remove(at);
            self.grains.push(grain);
        } else {
            if self.grains.len() == KEPT {
                self.grains.remove(0);
            }
            self.grains.push(Arc::new(Grain::new(width, height)));
        }
        self.grains[self.grains.len() - 1].clone()
    }

    /// Lights a finished page. `sheet` is its number, so that neighbours do not look alike.
    pub fn light(&mut self, page: &mut RgbaImage, side: Side, textured: bool, sheet: usize) {
        let (width, height) = page.dimensions();
        let grain = textured.then(|| self.grain(width, height));
        let light: Vec<f32> = (0..width)
            .map(|x| {
                let across = (x as f32 + 0.5) / width as f32;
                1.0 - shadow(if side == Side::Right { across } else { 1.0 - across }, side)
            })
            .collect();
        let (mirrored, reversed) = (sheet & 2 != 0, sheet & 4 != 0);
        let row = width as usize;
        for (y, pixels) in page.chunks_exact_mut(row * 4).enumerate() {
            let line = grain.as_ref().map(|grain| {
                let y = if reversed { height as usize - 1 - y } else { y };
                &grain.values[y * row..(y + 1) * row]
            });
            for (x, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let bump = line.map_or(0.0, |line| line[if mirrored { row - 1 - x } else { x }]);
                let factor = light[x] * (1.0 + bump);
                // Dark paper has a grain too, which a product alone would lose.
                let rise = bump * 26.0 + noise(x as i32, y as i32, 7) - 0.5;
                for channel in &mut pixel[..3] {
                    *channel =
                        (f32::from(*channel) * factor + rise).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

/// Darkness at a distance from the fold, in page widths. It fades without ever stopping,
/// so no edge can be seen.
fn shadow(distance: f32, side: Side) -> f32 {
    let depth = if side == Side::Right { 1.0 } else { 0.86 };
    let crease = 0.22 * (-distance / 0.014).exp();
    let slope = 0.17 * (-distance / 0.055).exp();
    // The sheet falls away a little towards its outer edge.
    depth * (crease + slope) + 0.028 * distance.powi(5)
}

impl Grain {
    fn new(width: u32, height: u32) -> Self {
        let unit = PAGE_WIDTH / width as f32;
        let (columns, rows) = (width as usize, height as usize);
        // Height of the sheet, with one more row and column to measure slopes.
        let mut relief = vec![0.0_f32; (columns + 1) * (rows + 1)];
        let mut tone = vec![0.0_f32; (columns + 1) * (rows + 1)];
        for (cell, weight, seed) in [(1.3, 0.55, 1), (2.7, 0.8, 2), (6.5, 1.0, 3), (17.0, 1.0, 4)] {
            add_noise(&mut relief, columns + 1, unit / cell, weight, seed);
        }
        // The pulp is not equally thick everywhere.
        add_noise(&mut tone, columns + 1, unit / 34.0, 0.0075, 5);
        add_noise(&mut tone, columns + 1, unit / 130.0, 0.011, 6);
        fibres(&mut tone, columns + 1, rows + 1, 1.0 / unit);

        let mut values = Vec::with_capacity(columns * rows);
        // Slopes get steeper as pixels get larger: keep the same contrast at every size.
        let strength = 0.021 / unit.max(0.2).sqrt();
        for y in 0..rows {
            for x in 0..columns {
                let at = y * (columns + 1) + x;
                // The light comes from above, on the left.
                let slope = relief[at] - relief[at + columns + 2];
                values.push(slope * strength + tone[at]);
            }
        }
        Self { width, height, values }
    }
}

/// Adds smooth noise between -weight and weight, one bump every `1 / frequency` pixels.
fn add_noise(field: &mut [f32], columns: usize, frequency: f32, weight: f32, seed: u32) {
    for (y, row) in field.chunks_exact_mut(columns).enumerate() {
        let v = y as f32 * frequency;
        let (top, ty) = (v.floor(), ease(v.fract()));
        let corner = |x: i32| {
            let above = noise(x, top as i32, seed);
            above + (noise(x, top as i32 + 1, seed) - above) * ty
        };
        let mut cell = 0;
        let (mut left, mut right) = (corner(0), corner(1));
        for (x, value) in row.iter_mut().enumerate() {
            let u = x as f32 * frequency;
            let at = u.floor() as i32;
            if at != cell {
                left = if at == cell + 1 { right } else { corner(at) };
                right = corner(at + 1);
                cell = at;
            }
            *value += ((left + (right - left) * ease(u.fract())) * 2.0 - 1.0) * weight;
        }
    }
}

/// Scatters a few short hairs, some lighter than the sheet and some darker.
fn fibres(field: &mut [f32], columns: usize, rows: usize, scale: f32) {
    for index in 0..240 {
        let random = |k: i32| noise(index, k, 11);
        let (mut x, mut y) = (random(0) * columns as f32, random(1) * rows as f32);
        let mut angle = random(2) * std::f32::consts::TAU;
        let bend = (random(3) - 0.5) * 0.09 / scale;
        let length = (7.0 + random(4) * 20.0) * scale;
        let tint = if random(5) < 0.62 { -0.034 } else { 0.022 };
        for step in 0..length as usize {
            // Hairs vanish at both ends.
            let along = step as f32 / length;
            let ink = tint * (along * std::f32::consts::PI).sin();
            splat(field, columns, rows, x, y, ink);
            x += angle.cos();
            y += angle.sin();
            angle += bend;
        }
    }
}

/// Shares a value between the four pixels around a point.
fn splat(field: &mut [f32], columns: usize, rows: usize, x: f32, y: f32, value: f32) {
    if x < 0.0 || y < 0.0 || x + 1.0 >= columns as f32 || y + 1.0 >= rows as f32 {
        return;
    }
    let (fx, fy) = (x.fract(), y.fract());
    let at = y as usize * columns + x as usize;
    field[at] += value * (1.0 - fx) * (1.0 - fy);
    field[at + 1] += value * fx * (1.0 - fy);
    field[at + columns] += value * (1.0 - fx) * fy;
    field[at + columns + 1] += value * fx * fy;
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Always the same number between 0 and 1 for the same place.
fn noise(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca77)
        ^ seed.wrapping_mul(0xc2b2_ae3d);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    const PAPER: [u8; 4] = [246, 241, 230, 255];

    fn sheet(side: Side, textured: bool, number: usize) -> RgbaImage {
        let mut page = RgbaImage::from_pixel(480, 200, Rgba(PAPER));
        Surfaces::default().light(&mut page, side, textured, number);
        page
    }

    /// Mean brightness of each column, which removes dithering and grain.
    fn profile(page: &RgbaImage) -> Vec<f32> {
        (0..page.width())
            .map(|x| (0..page.height()).map(|y| f32::from(page[(x, y)].0[0])).sum::<f32>() / 200.0)
            .collect()
    }

    #[test]
    fn the_shadow_of_the_fold_has_no_edge() {
        let light: Vec<_> = (0..2000).map(|x| shadow(x as f32 / 2000.0, Side::Right)).collect();
        assert!(light[0] > 0.3 && light[600] < 0.01);
        // Its slope changes gradually: a sudden change is what the eye sees as a line.
        let bends = light.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs());
        assert!(bends.fold(0.0, f32::max) < 4e-4);
        let left = profile(&sheet(Side::Left, false, 0));
        let right = profile(&sheet(Side::Right, false, 0));
        assert!(right[0] < 170.0 && right[240] > 245.0);
        assert!(left[479] < 180.0 && left[240] > 245.0);
        assert!(right[4..200].windows(4).all(|w| w[3] >= w[0] - 0.3));
    }

    #[test]
    fn dithering_shows_fractions_of_a_level() {
        let page = profile(&sheet(Side::Right, false, 0));
        let between = page[60..200].iter().filter(|v| (v.fract() - 0.5).abs() < 0.35).count();
        assert!(between > 40, "{between}");
    }

    #[test]
    fn grain_is_visible_but_quiet_and_only_there_when_asked() {
        let deviation = |page: &RgbaImage| {
            let values: Vec<_> = (200..300)
                .flat_map(|x| (0..200).map(move |y| f32::from(page[(x, y)].0[0])))
                .collect();
            let mean = values.iter().sum::<f32>() / values.len() as f32;
            let spread = values.iter().map(|v| (v - mean).powi(2)).sum::<f32>();
            (mean, (spread / values.len() as f32).sqrt())
        };
        let (plain, flat) = deviation(&sheet(Side::Right, false, 0));
        let (paper, rough) = deviation(&sheet(Side::Right, true, 0));
        assert!(flat < 0.8, "{flat}");
        assert!((1.5..6.0).contains(&rough), "{rough}");
        assert!((plain - paper).abs() < 3.0, "the paper keeps its colour");
    }

    #[test]
    fn a_sheet_is_always_the_same_and_unlike_the_next() {
        assert_eq!(sheet(Side::Right, true, 1), sheet(Side::Right, true, 1));
        assert_ne!(sheet(Side::Right, true, 1), sheet(Side::Right, true, 3));
    }

    #[test]
    fn grains_are_kept_for_the_last_sizes_only() {
        let mut surfaces = Surfaces::default();
        let first = surfaces.grain(40, 60);
        assert!(Arc::ptr_eq(&first, &surfaces.grain(40, 60)));
        surfaces.grain(41, 60);
        surfaces.grain(42, 60);
        assert_eq!(surfaces.grains.len(), KEPT);
        assert!(!Arc::ptr_eq(&first, &surfaces.grain(40, 60)));
    }
}
