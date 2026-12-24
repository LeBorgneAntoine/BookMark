//! Draws a sheet that bends in every direction, pixel by pixel.
//!
//! GPUI only draws upright rectangles, and a page lifted by its corner is none. The sheet is
//! cut into small triangles which are filled here, on several threads, with the light it
//! gets, smooth edges, and the shadow it casts on the pages. The result is one image.

use std::sync::Arc;

use gpui::RenderImage;
use rayon::prelude::*;

use super::board::{Bgr, cover_row, hull, outline};
use super::shadow::{Shadow, reach};
use super::sheet::{Pose, SLICES, Spot};

/// Lines of the mesh, from the top of the sheet to its bottom.
const LINES: usize = 14;
/// The mesh goes past the edges by this many pixels, where they fade.
const MARGIN: f32 = 1.5;
/// Rows drawn together by one thread.
const BAND: usize = 24;
/// Light that comes from everywhere, for a total of 1 on a sheet lying flat.
const AMBIENT: f32 = 0.60;
/// Where the lamp is: above, and a little to the left.
const LAMP: (f32, f32) = (-0.24, 0.97);
/// Paper lets some light through.
const THROUGH: f32 = 0.10;
/// Seen at a slant, even dark paper shines a little.
const SHINE: f32 = 0.10;

type Bgra = [u8; 4];

/// One side of a sheet, with copies squeezed in width for when it is seen at an angle:
/// picking a few pixels out of many would make its text flicker.
pub struct Picture {
    height: usize,
    full: Source,
    squeezed: Vec<(usize, Vec<Bgra>)>,
}

enum Source {
    Image { width: usize, image: Arc<RenderImage> },
    Made { width: usize, pixels: Vec<Bgra> },
    Plain(Bgra),
}

impl Picture {
    /// A sheet with nothing on it.
    pub fn plain(blue: u8, green: u8, red: u8) -> Self {
        Self { height: 1, full: Source::Plain([blue, green, red, 255]), squeezed: Vec::new() }
    }

    /// A picture made here, `width` pixels wide.
    pub fn made(width: usize, pixels: Vec<Bgra>) -> Self {
        let height = pixels.len() / width.max(1);
        let squeezed = squeezed(&pixels, width);
        Self { height, full: Source::Made { width, pixels }, squeezed }
    }

    pub fn new(image: Arc<RenderImage>) -> Self {
        let size = image.size(0);
        let (width, height) = (size.width.0.max(0) as usize, size.height.0.max(0) as usize);
        let bytes = image.as_bytes(0).unwrap_or_default();
        if width == 0 || height == 0 || bytes.len() < width * height * 4 {
            return Self::plain(230, 241, 246);
        }
        let squeezed = squeezed(bytes.as_chunks::<4>().0, width);
        Self { height, full: Source::Image { width, image }, squeezed }
    }

    fn width(&self) -> f32 {
        match self.full {
            Source::Image { width, .. } | Source::Made { width, .. } => width as f32,
            Source::Plain(_) => 1.0,
        }
    }

    fn levels(&self) -> Vec<(usize, &[Bgra])> {
        let full = match &self.full {
            Source::Image { width, image } => {
                (*width, image.as_bytes(0).unwrap_or_default().as_chunks::<4>().0)
            }
            Source::Made { width, pixels } => (*width, pixels.as_slice()),
            Source::Plain(color) => (1, std::slice::from_ref(color)),
        };
        std::iter::once(full)
            .chain(self.squeezed.iter().map(|(width, pixels)| (*width, pixels.as_slice())))
            .collect()
    }
}

/// Copies of a picture, each half as wide as the one before.
fn squeezed(pixels: &[Bgra], width: usize) -> Vec<(usize, Vec<Bgra>)> {
    let mut squeezed: Vec<(usize, Vec<Bgra>)> = Vec::new();
    let mut from = width;
    while from > 24 {
        let to = from.div_ceil(2);
        let next = squeeze(squeezed.last().map_or(pixels, |(_, pixels)| pixels), from, to);
        squeezed.push((to, next));
        from = to;
    }
    squeezed
}

/// Makes a picture narrower, each pixel being the mean of those it covers.
fn squeeze(pixels: &[Bgra], from: usize, to: usize) -> Vec<Bgra> {
    let ratio = from as f32 / to as f32;
    let rows = pixels.len() / from;
    let mut result = vec![[0; 4]; to * rows];
    result.par_chunks_mut(to).zip(pixels.par_chunks(from)).for_each(|(result, row)| {
        for (x, pixel) in result.iter_mut().enumerate() {
            let (start, end) = (x as f32 * ratio, (x + 1) as f32 * ratio);
            let mut sum = [0.0_f32; 4];
            let first = start as usize;
            let last = (end.ceil() as usize).min(from);
            for (at, seen) in row[first..last].iter().enumerate() {
                let left = (first + at) as f32;
                let covered = (end.min(left + 1.0) - start.max(left)).max(0.0);
                for (sum, value) in sum.iter_mut().zip(seen) {
                    *sum += f32::from(*value) * covered;
                }
            }
            *pixel = sum.map(|value| (value / ratio + 0.5) as u8);
        }
    });
    result
}

/// What has to be drawn. Lengths are in pixels.
pub struct Leaf<'a> {
    pub pose: Pose,
    pub front: &'a Picture,
    pub back: &'a Picture,
    /// Size of the sheet, and how far its top is above that of the pages: a cover is larger.
    pub size: (f32, f32),
    pub rise: f32,
    /// Size of a page of the book under it.
    pub page: (f32, f32),
    /// What makes it a board rather than a sheet of paper.
    pub slab: Option<Slab>,
}

/// A thick sheet that does not bend, with round corners. Lengths are in pixels.
#[derive(Clone, Copy)]
pub struct Slab {
    pub cloth: Bgr,
    pub radius: f32,
    pub thickness: f32,
    /// How much of its thickness shows below it when it lies down.
    pub lip: f32,
}

impl Slab {
    /// Where its two sides go from the plane of the sheet, at an angle.
    fn offset(&self, front: bool, angle: f32) -> (f32, f32) {
        let (sin, cos) = angle.sin_cos();
        // The side that faces the reader is always at the same place on the table.
        if front {
            (-sin * self.thickness, self.lip * (1.0 - cos) / 2.0)
        } else {
            (0.0, self.lip * (1.0 + cos) / 2.0)
        }
    }
}

/// An image, and where its corner goes from the top of the spine.
pub struct Drawing {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    /// Blue, green, red and opacity, row by row.
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Vertex {
    x: f32,
    y: f32,
    /// From here on, what is interpolated between vertices.
    values: [f32; 8],
}

// Places in `Vertex::values`.
const U: usize = 0;
const V: usize = 1;
const FRONT_LIGHT: usize = 2;
const BACK_LIGHT: usize = 3;
/// Base 2 logarithm of how much the picture is squeezed there.
const SQUEEZE: usize = 4;
/// Pixels to the free edge, then to the top or the bottom. Negative outside.
const INSIDE: usize = 5;
const WITHIN: usize = 6;
const SHEEN: usize = 7;

/// Round corners of a board, in its own plane.
#[derive(Clone, Copy)]
struct Corner {
    radius: f32,
    size: (f32, f32),
}

impl Corner {
    /// How much of a pixel is inside, if it is close to a corner. `inside` and `within` are
    /// its distances to the edges on the screen, where the board may be seen at an angle.
    fn cover(&self, (u, v): (f32, f32), inside: f32, within: f32) -> Option<f32> {
        let (free, side) = ((1.0 - u) * self.size.0, v.min(1.0 - v) * self.size.1);
        if free >= self.radius || side >= self.radius {
            return None;
        }
        let (x, y) = (self.radius - free, self.radius - side);
        let far = x.hypot(y).max(1e-3);
        let squeezed = |seen: f32, real: f32| (seen / real.max(1e-3)).clamp(0.02, 2.0);
        let (across, down) = (squeezed(inside, free), squeezed(within, side));
        let slope = (x / far / across).hypot(y / far / down);
        Some(((self.radius - far) / slope + 0.5).clamp(0.0, 1.0))
    }
}

struct Triangle {
    corners: [Vertex; 3],
    front: bool,
}

/// A silhouette of the sheet on one row of pixels.
#[derive(Clone, Copy)]
struct Outline {
    x: f32,
    /// Whether the sheet curls back there, rather than ending.
    curls: bool,
}

pub fn draw(leaf: &Leaf<'_>) -> Option<Drawing> {
    let highest = heights(leaf);
    // A board shows one side at a time, or none when it stands on the spine.
    let (mesh, body) = match &leaf.slab {
        None => (mesh(leaf, &highest, (0.0, 0.0)), Vec::new()),
        Some(slab) => {
            let angle = highest[0][SLICES].angle;
            let front = mesh(leaf, &highest, slab.offset(true, angle));
            let seen = front[1][SLICES].x > front[1][0].x;
            let mesh = if seen { front } else { mesh(leaf, &highest, slab.offset(false, angle)) };
            (mesh, body(leaf, slab, &highest[0]))
        }
    };
    let points = || mesh.iter().flatten().map(|p| (p.x, p.y)).chain(body.iter().copied());
    let bound = |pick: fn((f32, f32)) -> f32, best: fn(f32, f32) -> f32, start: f32| {
        points().map(pick).fold(start, best)
    };
    let peak = highest.iter().flatten().map(|spot| spot.z).fold(0.0, f32::max);
    let (page_width, page_height) = leaf.page;
    let spread = (reach(peak) + 0.05) * page_width;
    // Paper casts its shadow on the pages. A cover also casts it on the table.
    let around = if leaf.slab.is_some() && peak > 0.0 { spread } else { 0.0 };
    let shown = if around > 0.0 { f32::MAX } else { page_width };
    let low = bound(|p| p.0, f32::min, 0.0);
    let high = bound(|p| p.0, f32::max, 0.0);
    let left = (low - spread).max(-shown).min(low).floor() as i32 - 1;
    let right = (high + spread).min(shown).max(high).ceil() as i32 + 1;
    let top = (bound(|p| p.1, f32::min, 0.0) - around).floor() as i32 - 1;
    let bottom = (bound(|p| p.1, f32::max, page_height) + around).ceil() as i32 + 1;
    let (width, height) = ((right - left) as usize, (bottom - top) as usize);
    if width > 16_000 || height > 16_000 {
        return None;
    }

    let shadow = {
        let lines: Vec<Vec<_>> = mesh[1..=LINES + 1]
            .iter()
            .zip(&highest)
            .map(|(line, spots)| {
                let place = |(point, spot): (&Vertex, &Spot)| {
                    [point.x / page_width, point.y / page_width, spot.z]
                };
                line.iter().zip(spots).map(place).collect()
            })
            .collect();
        Shadow::under(&lines, page_height / page_width)
    };
    let triangles = triangles(&mesh);
    let (front, back) = (leaf.front.levels(), leaf.back.levels());
    let corner = leaf.slab.map(|slab| Corner { radius: slab.radius, size: leaf.size });
    let edge = leaf.slab.map(|slab| {
        // Standing up, its edge faces the lamp. Lying down, it faces the reader.
        let light = 0.70 + 0.28 * highest[0][SLICES].angle.sin();
        slab.cloth.map(|channel| channel * light)
    });
    let mut pixels = vec![0_u8; width * height * 4];
    pixels.par_chunks_mut(width * 4 * BAND).enumerate().for_each(|(band, pixels)| {
        let pixels = pixels.as_chunks_mut::<4>().0;
        let first = top + (band * BAND) as i32;
        let rows = pixels.len() / width;
        let last = first + rows as i32;
        if let Some(edge) = edge {
            let mut cover = vec![0.0; width];
            for (row, pixels) in pixels.chunks_exact_mut(width).enumerate() {
                cover_row(&body, first + row as i32, left, &mut cover);
                for (pixel, cover) in pixels.iter_mut().zip(&cover).filter(|(_, c)| **c > 0.0) {
                    blend(pixel, edge, cover.min(1.0));
                }
            }
        }
        for triangle in &triangles {
            let (levels, picture) =
                if triangle.front { (&front, leaf.front) } else { (&back, leaf.back) };
            let area = (left, first, last);
            fill(triangle, levels, picture.height, pixels, area, width, corner);
        }
        for (row, pixels) in pixels.chunks_exact_mut(width).enumerate() {
            let y = first + row as i32;
            if leaf.slab.is_none()
                && let Some((low, high)) = outlines(&mesh, y as f32 + 0.5)
            {
                soften(pixels, left, low, high);
            }
            if around > 0.0 || (0.0..page_height).contains(&(y as f32 + 0.5)) {
                shade(pixels, (left, y), page_width, shown, &shadow);
            }
        }
    });
    Some(Drawing { width: width as u32, height: height as u32, left, top, pixels })
}

/// What a board covers, both sides and the edge between them.
fn body(leaf: &Leaf<'_>, slab: &Slab, spots: &[Spot; SLICES + 1]) -> Vec<(f32, f32)> {
    let (width, height) = leaf.size;
    let outline = outline(width, height, slab.radius);
    let angle = spots[SLICES].angle;
    let sides = [slab.offset(true, angle), slab.offset(false, angle)];
    let points = sides.iter().flat_map(|(right, down)| {
        outline.iter().map(move |(s, y)| {
            // It is straight, but seen in perspective: closer parts are larger.
            let at = (s / width).clamp(0.0, 1.0) * SLICES as f32;
            let index = (at as usize).min(SLICES - 1);
            let (a, b) = (&spots[index], &spots[index + 1]);
            let mix = |a: f32, b: f32| a + (b - a) * (at - index as f32);
            let scale = mix(a.scale, b.scale);
            let x = mix(a.x, b.x) * width + right * scale;
            (x, height * 0.5 + (y - height * 0.5) * scale + down - leaf.rise)
        })
    });
    hull(points.collect())
}

/// Light on both sides of a sheet at an angle, 1 being that of a sheet lying flat.
fn light(angle: f32) -> (f32, f32) {
    let (sin, cos) = angle.sin_cos();
    let front = -sin * LAMP.0 + cos * LAMP.1;
    let side = |towards: f32| {
        let direct = towards.max(0.0) / LAMP.1;
        let through = (-towards).max(0.0) / LAMP.1 * THROUGH;
        AMBIENT + (1.0 - AMBIENT) * (direct + through)
    };
    (side(front), side(-front))
}

fn line_of(row: usize) -> f32 {
    row as f32 / LINES as f32
}

/// The sheet as rows of points, with one more all around for its edges.
///
/// `shift` moves it on the screen, in pixels.
fn mesh(leaf: &Leaf<'_>, heights: &[[Spot; SLICES + 1]], shift: (f32, f32)) -> Vec<Vec<Vertex>> {
    let (width, height) = leaf.size;
    let texels = leaf.front.width().max(leaf.back.width());
    let mut mesh: Vec<Vec<Vertex>> = Vec::with_capacity(LINES + 3);
    let lifts = lifts(heights, height / width);
    for (row, spots) in heights.iter().enumerate() {
        let v = line_of(row);
        let mut line = Vec::with_capacity(SLICES + 2);
        for (index, spot) in spots.iter().enumerate() {
            let (front_light, back_light) = light(spot.angle);
            let (before, after) = (index.saturating_sub(1), (index + 1).min(SLICES));
            let seen = (spots[after].x - spots[before].x).abs() * width;
            let shown = (after - before) as f32 / SLICES as f32 * texels;
            line.push(Vertex {
                x: spot.x * width + shift.0 * spot.scale,
                y: height * 0.5
                    + ((v - 0.5) * height + lifts[row][index] * width) * spot.scale
                    + shift.1
                    - leaf.rise,
                values: [
                    index as f32 / SLICES as f32,
                    v,
                    front_light,
                    back_light,
                    (shown / seen.max(1e-3)).log2().clamp(0.0, 8.0),
                    0.0,
                    v.min(1.0 - v) * height * spot.scale,
                    SHINE * spot.angle.sin().powi(2),
                ],
            });
        }
        // Distance to the free edge, along the sheet.
        let mut inside = 0.0;
        for index in (0..SLICES).rev() {
            inside += (line[index].x - line[index + 1].x).abs();
            line[index].values[INSIDE] = inside;
        }
        let mut past = line[SLICES];
        past.x += MARGIN.copysign(spots[SLICES].angle.cos());
        past.values[INSIDE] = -MARGIN;
        line.push(past);
        mesh.push(line);
    }
    // Above the first line and below the last one.
    let past = |line: &[Vertex], shift: f32| {
        line.iter()
            .map(|point| {
                let mut point = Vertex { y: point.y + shift, ..*point };
                point.values[WITHIN] = -MARGIN;
                point
            })
            .collect::<Vec<_>>()
    };
    let (above, below) = (past(&mesh[0], -MARGIN), past(&mesh[LINES], MARGIN));
    mesh.insert(0, above);
    mesh.push(below);
    mesh
}

/// How far each point of a twisted sheet moves down the page, in page widths.
///
/// Paper does not stretch: its lines of text stay at right angles with its edge. When the
/// bottom runs ahead of the top, the sheet turns a little, and its corner goes up.
fn lifts(spots: &[[Spot; SLICES + 1]], height: f32) -> Vec<[f32; SLICES + 1]> {
    // Without the perspective.
    let place = |spot: &Spot| (spot.x / spot.scale, spot.z);
    (0..=LINES)
        .map(|row| {
            let (above, below) = (row.saturating_sub(1), (row + 1).min(LINES));
            let apart = height * (below - above) as f32 / LINES as f32;
            let mut lifts = [0.0; SLICES + 1];
            for index in 1..=SLICES {
                let (upper, lower) = (place(&spots[above][index]), place(&spots[below][index]));
                let (sin, cos) = spots[row][index].angle.sin_cos();
                let slope = (cos * (lower.0 - upper.0) + sin * (lower.1 - upper.1)) / apart;
                lifts[index] = lifts[index - 1] - slope / SLICES as f32;
            }
            lifts
        })
        .collect()
}

/// Height of the sheet over the book at each point of the mesh, without its margins.
fn heights(leaf: &Leaf<'_>) -> Vec<[Spot; SLICES + 1]> {
    (0..=LINES)
        .map(|row| {
            let mut spots = [Spot::default(); SLICES + 1];
            leaf.pose.trace(line_of(row), |index, spot| spots[index] = spot);
            spots
        })
        .collect()
}

/// From the spine to the free edge, which is the order to paint them in.
fn triangles(mesh: &[Vec<Vertex>]) -> Vec<Triangle> {
    let columns = mesh[0].len();
    let mut triangles = Vec::with_capacity((columns - 1) * (mesh.len() - 1) * 2);
    for column in 0..columns - 1 {
        for lines in mesh.windows(2) {
            let (a, b) = (lines[0][column], lines[0][column + 1]);
            let (c, d) = (lines[1][column], lines[1][column + 1]);
            for corners in [[a, b, c], [b, d, c]] {
                let [p, q, r] = corners;
                let area = (q.x - p.x) * (r.y - p.y) - (r.x - p.x) * (q.y - p.y);
                if area.abs() > 1e-6 {
                    triangles.push(Triangle { corners, front: area > 0.0 });
                }
            }
        }
    }
    triangles
}

fn fill(
    triangle: &Triangle,
    levels: &[(usize, &[Bgra])],
    height: usize,
    pixels: &mut [Bgra],
    (left, first, last): (i32, i32, i32),
    width: usize,
    corner: Option<Corner>,
) {
    let mut corners = triangle.corners;
    corners.sort_by(|a, b| a.y.total_cmp(&b.y));
    let [a, b, c] = corners;
    let from = ((a.y - 0.5).ceil() as i32).max(first);
    let to = ((c.y - 0.5).ceil() as i32).min(last);
    let light = if triangle.front { FRONT_LIGHT } else { BACK_LIGHT };
    for row in from..to {
        let y = row as f32 + 0.5;
        // Always from the higher corner to the lower one: triangles that share a side find
        // the very same point on it, and leave no gap.
        let long = between(&a, &c, y);
        let short = if y < b.y { between(&a, &b, y) } else { between(&b, &c, y) };
        let (start, end) = if long.x <= short.x { (long, short) } else { (short, long) };
        let begin = ((start.x - 0.5).ceil() as i32).max(left);
        let stop = ((end.x - 0.5).ceil() as i32).min(left + width as i32);
        if begin >= stop {
            continue;
        }
        let run = (end.x - start.x).max(1e-6);
        let line = (row - first) as usize * width;
        for x in begin..stop {
            let t = (x as f32 + 0.5 - start.x) / run;
            let value = |at: usize| start.values[at] + (end.values[at] - start.values[at]) * t;
            let cover =
                (value(INSIDE) + 0.5).clamp(0.0, 1.0) * (value(WITHIN) + 0.5).clamp(0.0, 1.0);
            let cover = corner
                .and_then(|corner| corner.cover((value(U), value(V)), value(INSIDE), value(WITHIN)))
                .map_or(cover, |round| cover.min(round));
            if cover <= 0.0 {
                continue;
            }
            // Seen from behind, the free edge is on the left of the page.
            let u = if triangle.front { value(U) } else { 1.0 - value(U) };
            let color = sample(levels, height, u, value(V), value(SQUEEZE));
            let light = value(light);
            let grain = dither(x, row);
            let sheen = value(SHEEN);
            let lit = color.map(|channel| {
                let matt = channel * light;
                matt + (255.0 - matt) * sheen + grain
            });
            let pixel = &mut pixels[line + (x - left) as usize];
            blend(pixel, lit, cover);
        }
    }
}

fn between(a: &Vertex, b: &Vertex, y: f32) -> Vertex {
    let t = ((y - a.y) / (b.y - a.y).max(1e-6)).clamp(0.0, 1.0);
    let mut values = a.values;
    for (value, to) in values.iter_mut().zip(b.values) {
        *value += (to - *value) * t;
    }
    Vertex { x: a.x + (b.x - a.x) * t, y, values }
}

/// Lays a color over a pixel that may be partly transparent.
fn blend(pixel: &mut Bgra, color: [f32; 3], cover: f32) {
    let under = f32::from(pixel[3]) / 255.0 * (1.0 - cover);
    let opacity = cover + under;
    for (channel, value) in pixel.iter_mut().zip(color) {
        let mixed = (value * cover + f32::from(*channel) * under) / opacity;
        *channel = (mixed + 0.5).clamp(0.0, 255.0) as u8;
    }
    pixel[3] = (opacity * 255.0 + 0.5) as u8;
}

fn sample(levels: &[(usize, &[Bgra])], height: usize, u: f32, v: f32, squeeze: f32) -> [f32; 3] {
    let deepest = (levels.len() - 1) as f32;
    // Slightly sharper than exact, since text matters more than perfect calm.
    let squeeze = (squeeze - 0.25).clamp(0.0, deepest);
    let level = squeeze as usize;
    let near = sample_level(levels[level], height, u, v);
    let rest = squeeze - level as f32;
    if rest < 0.01 || level + 1 >= levels.len() {
        return near;
    }
    let far = sample_level(levels[level + 1], height, u, v);
    std::array::from_fn(|at| near[at] + (far[at] - near[at]) * rest)
}

fn sample_level((width, pixels): (usize, &[Bgra]), height: usize, u: f32, v: f32) -> [f32; 3] {
    let x = (u * width as f32 - 0.5).clamp(0.0, (width - 1) as f32);
    let y = (v * height as f32 - 0.5).clamp(0.0, (height - 1) as f32);
    let (left, top) = (x as usize, y as usize);
    let (right, bottom) = ((left + 1).min(width - 1), (top + 1).min(height - 1));
    let (fx, fy) = (x - left as f32, y - top as f32);
    let (above, below) = (&pixels[top * width..], &pixels[bottom * width..]);
    let (a, b, c, d) = (above[left], above[right], below[left], below[right]);
    std::array::from_fn(|at| {
        let upper = f32::from(a[at]) * (1.0 - fx) + f32::from(b[at]) * fx;
        let lower = f32::from(c[at]) * (1.0 - fx) + f32::from(d[at]) * fx;
        upper * (1.0 - fy) + lower * fy
    })
}

/// Half a level more or less, so that slow changes of light show no stripes.
fn dither(x: i32, y: i32) -> f32 {
    // Interleaved gradient noise: even at any size, and cheap.
    let wave = 0.067_110_56 * x as f32 + 0.005_837_15 * y as f32;
    (52.982_918 * wave.rem_euclid(1.0)).rem_euclid(1.0) - 0.5
}

/// Leftmost and rightmost points of the sheet on a row of pixels.
fn outlines(mesh: &[Vec<Vertex>], y: f32) -> Option<(Outline, Outline)> {
    let lines = &mesh[1..=LINES + 1];
    let mut crossings = [None; SLICES + 1];
    for (column, crossing) in crossings.iter_mut().enumerate() {
        let row = lines.partition_point(|line| line[column].y <= y);
        if row == 0 || row > LINES {
            continue;
        }
        let (a, b) = (&lines[row - 1][column], &lines[row][column]);
        let t = (y - a.y) / (b.y - a.y).max(1e-6);
        *crossing = Some(a.x + (b.x - a.x) * t);
    }
    let outline = |sign: f32| {
        let (at, x) = crossings
            .iter()
            .enumerate()
            .filter_map(|(at, crossing)| crossing.map(|crossing| (at, crossing)))
            .max_by(|(_, a), (_, b)| (a * sign).total_cmp(&(b * sign)))?;
        // At its top and bottom the sheet may be cut before it curls.
        let curls =
            (1..SLICES).contains(&at) && crossings[at - 1].is_some() && crossings[at + 1].is_some();
        Some(Outline { x, curls })
    };
    Some((outline(-1.0)?, outline(1.0)?))
}

/// Smooths the sides where the sheet curls back. Its other edges already fade.
fn soften(pixels: &mut [Bgra], left: i32, low: Outline, high: Outline) {
    let mut fade = |at: f32, cover: f32, inwards: i32| {
        let outer = at as i32 - left;
        let inner = outer + inwards;
        if outer < 0 || inner < 0 || outer.max(inner) as usize >= pixels.len() {
            return;
        }
        let mut color = pixels[inner as usize];
        color[3] = (f32::from(color[3]) * cover + 0.5) as u8;
        pixels[outer as usize] = color;
    };
    if high.curls {
        let at = high.x.floor();
        fade(at, high.x - at, -1);
    }
    if low.curls {
        let at = low.x.floor();
        fade(at, at + 1.0 - low.x, 1);
    }
}

/// Adds the shadow of the sheet on one row of pixels, up to `shown` from the spine.
fn shade(pixels: &mut [Bgra], (left, y): (i32, i32), page: f32, shown: f32, shadow: &Shadow) {
    let end = left + pixels.len() as i32;
    let shown = shown as i32;
    for x in left.max(shown.saturating_neg())..end.min(shown) {
        let pixel = &mut pixels[(x - left) as usize];
        if pixel[3] == 255 {
            continue;
        }
        let dark = shadow.at((x as f32 + 0.5) / page, (y as f32 + 0.5) / page);
        let over = f32::from(pixel[3]);
        let under = (dark * 255.0 + dither(x, y)).max(0.0) * (1.0 - over / 255.0);
        let opacity = over + under;
        if opacity < 0.5 {
            continue;
        }
        for channel in &mut pixel[..3] {
            *channel = (f32::from(*channel) * over / opacity + 0.5) as u8;
        }
        pixel[3] = (opacity + 0.5).min(255.0) as u8;
    }
}

#[cfg(test)]
mod tests {
    use image::{Frame, RgbaImage};

    use super::*;
    use crate::book::board::{Face, blank, finish};
    use crate::book::flight::{Flight, Material};

    const WIDTH: u32 = 300;
    const HEIGHT: u32 = 430;

    fn picture(image: RgbaImage) -> Picture {
        Picture::new(Arc::new(RenderImage::new(vec![Frame::new(image)])))
    }

    /// Black lines on paper, like text.
    fn printed() -> Picture {
        picture(RgbaImage::from_fn(WIDTH, HEIGHT, |x, y| {
            let ink = (30..270).contains(&x) && y % 14 < 5 && x % 7 < 4;
            image::Rgba(if ink { [40, 40, 40, 255] } else { [230, 240, 245, 255] })
        }))
    }

    fn drawn(pose: Pose, picture: &Picture) -> Drawing {
        let size = (WIDTH as f32, HEIGHT as f32);
        let leaf =
            Leaf { pose, front: picture, back: picture, size, rise: 0.0, page: size, slab: None };
        draw(&leaf).unwrap()
    }

    fn at(drawing: &Drawing, x: i32, y: i32) -> [u8; 4] {
        let (x, y) = (x - drawing.left, y - drawing.top);
        if x < 0 || y < 0 || x >= drawing.width as i32 || y >= drawing.height as i32 {
            return [0; 4];
        }
        let start = (y as usize * drawing.width as usize + x as usize) * 4;
        std::array::from_fn(|channel| drawing.pixels[start + channel])
    }

    #[test]
    fn a_sheet_lying_flat_is_exactly_its_page() {
        let picture = printed();
        let levels = picture.levels();
        for (progress, side) in [(0.0, 0), (1.0, -(WIDTH as i32))] {
            let drawing = drawn(Pose { progress, bend: 0.4, twist: 0.2 }, &picture);
            for y in 0..HEIGHT as i32 {
                for x in 1..WIDTH as i32 - 1 {
                    let seen = at(&drawing, side + x, y);
                    let page = levels[0].1[(y as u32 * WIDTH + x as u32) as usize];
                    let off = (0..4).map(|c| seen[c].abs_diff(page[c])).max().unwrap();
                    assert!(off <= 1, "{seen:?} is not {page:?} at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn a_bent_sheet_has_no_hole_and_soft_edges() {
        let picture = Picture::plain(200, 200, 200);
        for progress in [0.2, 0.45, 0.6, 0.85] {
            for (bend, twist) in [(0.45, 0.25), (-0.25, -0.05), (0.0, 0.0)] {
                let drawing = drawn(Pose { progress, bend, twist }, &picture);
                let mut partial = 0;
                for y in 20..HEIGHT as i32 - 20 {
                    let row: Vec<_> = (0..drawing.width as i32)
                        .map(|x| at(&drawing, x + drawing.left, y))
                        .collect();
                    let first = row.iter().position(|pixel| pixel[3] == 255).unwrap();
                    let last = row.iter().rposition(|pixel| pixel[3] == 255).unwrap();
                    assert!(row[first..=last].iter().all(|pixel| pixel[3] == 255), "hole at {y}");
                    partial += usize::from(row.iter().any(|p| p[3] > 0 && p[3] < 255));
                }
                assert!(partial > 300, "{progress} {bend}: {partial}");
            }
        }
    }

    #[test]
    fn light_and_shadow_change_gradually() {
        let picture = Picture::plain(200, 200, 200);
        let drawing = drawn(Pose { progress: 0.35, bend: 0.4, twist: 0.0 }, &picture);
        let row: Vec<_> = (0..WIDTH as i32).map(|x| at(&drawing, x, 200)).collect();
        let sheet: Vec<_> = row.iter().take_while(|p| p[3] == 255).map(|p| p[0]).collect();
        let jumps = |values: &[u8]| values.windows(2).filter(|w| w[0].abs_diff(w[1]) > 6).count();
        // Only where its other side begins.
        assert!(sheet.len() > 50 && jumps(&sheet) <= 1, "{sheet:?}");
        let shadow: Vec<_> = row.iter().skip(sheet.len() + 1).map(|p| p[3]).collect();
        assert!(shadow[0] > 30 && jumps(&shadow) == 0, "{shadow:?}");
        assert!(shadow.windows(4).all(|w| w[3] <= w[0].saturating_add(1)), "it fades");
    }

    #[test]
    fn a_squeezed_picture_keeps_its_mean() {
        let picture = printed();
        let mean = |pixels: &[Bgra]| {
            pixels.iter().map(|p| f32::from(p[0])).sum::<f32>() / pixels.len() as f32
        };
        let levels = picture.levels();
        assert!(levels.len() > 3);
        for (width, pixels) in &levels {
            assert_eq!(pixels.len(), width * HEIGHT as usize);
            assert!((mean(pixels) - mean(levels[0].1)).abs() < 1.0);
        }
    }

    fn board(progress: f32) -> Drawing {
        let cloth = [80.0, 62.0, 44.0];
        let (page, size) = ((480.0, 690.0), (489.0, 708.0));
        let side = |face| {
            let mut sheet = blank(page, cloth);
            finish(&mut sheet, face);
            Picture::made(sheet.width, sheet.pixels)
        };
        let (front, back) = (side(Face::Outside), side(Face::Inside));
        let slab = Some(Slab { cloth, radius: 8.0, thickness: 8.0, lip: 4.0 });
        let pose = Pose { progress, bend: 0.0, twist: 0.0 };
        draw(&Leaf { pose, front: &front, back: &back, size, rise: 9.0, page, slab }).unwrap()
    }

    #[test]
    fn a_board_looks_the_same_just_before_it_lands_and_after() {
        for (flying, landed) in [(0.998, 1.0), (0.002, 0.0)] {
            let (flying, landed) = (board(flying), board(landed));
            for y in (-14..708).step_by(3) {
                for x in -495..495 {
                    let (a, b) = (at(&flying, x, y), at(&landed, x, y));
                    let off = a[3].abs_diff(b[3]).max((a[0].abs_diff(b[0])).min(a[3]));
                    assert!(off <= 24, "{a:?} is not {b:?} at {x},{y}");
                }
            }
        }
    }

    #[test]
    fn a_board_has_round_corners_and_a_thickness_at_every_angle() {
        let landed = board(1.0);
        for (x, y) in [(-489, -9), (-489, 702)] {
            assert_eq!(at(&landed, x, y)[3], 0, "the corner is round");
        }
        assert_eq!(at(&landed, -300, -9)[3], 255);
        // Its edge shows below it, darker than its side.
        assert_eq!(at(&landed, -300, 701)[3], 255);
        assert!(at(&landed, -300, 701)[0] < at(&landed, -300, 690)[0]);
        // Standing up, only its edge is seen.
        for progress in [0.499, 0.5, 0.501] {
            let edge = board(progress);
            let seen = (-60..60).filter(|x| at(&edge, *x, 300)[3] == 255).count();
            assert!((8..14).contains(&seen), "{seen} at {progress}");
        }
    }

    /// Measures a whole turn. With a folder in `BOOKMARK_FRAMES`, turns its `page.png` and
    /// writes every frame there.
    #[test]
    #[ignore = "measures and writes pictures"]
    fn frames() {
        let size = (1000.0, 1437.0);
        let folder = std::env::var("BOOKMARK_FRAMES").ok().map(std::path::PathBuf::from);
        let picture = match &folder {
            Some(folder) => {
                let mut image = image::open(folder.join("page.png")).unwrap().into_rgba8();
                image.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
                picture(image)
            }
            None => printed(),
        };
        let mut flight = Flight::turning(Material::Paper, true, 0.0);
        let (mut count, mut worst, mut total) = (0, 0.0_f32, 0.0);
        while !flight.has_landed() {
            flight.advance(1.0 / 60.0);
            let start = std::time::Instant::now();
            let (front, back) = (&picture, &picture);
            let pose = flight.pose();
            let mut drawing =
                draw(&Leaf { pose, front, back, size, rise: 0.0, page: size, slab: None }).unwrap();
            let millis = start.elapsed().as_secs_f32() * 1000.0;
            (count, worst, total) = (count + 1, worst.max(millis), total + millis);
            if let Some(folder) = &folder {
                drawing.pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
                let image =
                    RgbaImage::from_raw(drawing.width, drawing.height, drawing.pixels).unwrap();
                let name = format!("{count:02}_{}_{}.png", drawing.left, drawing.top);
                image.save(folder.join(name)).unwrap();
            }
        }
        let start = std::time::Instant::now();
        (0..20).for_each(|step| drop(board(step as f32 / 20.0)));
        println!("cover: {:.1} ms with its pictures", start.elapsed().as_secs_f32() * 50.0);
        println!("{count} frames, {:.1} ms each, {worst:.1} ms at most", total / count as f32);
    }
}
