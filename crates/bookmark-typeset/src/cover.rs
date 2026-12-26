//! Book covers: a cloth binding with a foil title, or a picture with the title over it.

use image::RgbaImage;

use crate::{
    PAGE_HEIGHT, PAGE_WIDTH,
    page::{Content, Rect},
    render::{Canvas, Color, mix},
    typesetter::{BookFont, Font, Typesetter},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub cloth: Color,
    pub foil: Color,
}

const fn palette(cloth: Color, foil: Color) -> Palette {
    Palette { cloth, foil }
}

/// Bindings of generated covers. Books store an index into this list.
pub const PALETTES: [Palette; 8] = [
    palette(Color(44, 62, 80), Color(222, 200, 150)),
    palette(Color(108, 44, 48), Color(232, 208, 164)),
    palette(Color(47, 73, 60), Color(216, 204, 160)),
    palette(Color(68, 58, 88), Color(214, 200, 214)),
    palette(Color(122, 82, 48), Color(244, 224, 184)),
    palette(Color(52, 54, 58), Color(214, 214, 212)),
    palette(Color(36, 84, 92), Color(228, 214, 176)),
    palette(Color(202, 190, 168), Color(84, 62, 44)),
];

pub struct Cover<'a> {
    pub title: &'a str,
    pub author: &'a str,
    pub palette: u8,
    pub picture: Option<&'a RgbaImage>,
    /// Shows the groove along the spine of a book that can be opened.
    pub bound: bool,
}

impl Typesetter {
    /// Draws a cover at `scale` pixels per page unit.
    pub fn cover(&mut self, cover: &Cover<'_>, scale: f32) -> RgbaImage {
        let palette = PALETTES[usize::from(cover.palette) % PALETTES.len()];
        let mut canvas = Canvas::new(scale, palette.cloth);
        let text = match cover.picture {
            Some(picture) => {
                let page = Rect { x: 0.0, y: 0.0, width: PAGE_WIDTH, height: PAGE_HEIGHT };
                canvas.image(picture, page);
                shade(&mut canvas);
                Color(255, 255, 255)
            }
            None => {
                weave(&mut canvas, palette.cloth);
                frame(&mut canvas, 26.0, 1.6, palette.foil);
                frame(&mut canvas, 32.0, 0.7, palette.foil);
                palette.foil
            }
        };
        let width = PAGE_WIDTH - 112.0;
        let family = BookFont::from_key("garamond").family;
        let longest = cover.title.split_whitespace().map(|w| w.chars().count()).max().unwrap_or(0);
        let size = match (cover.title.chars().count(), longest) {
            (..=14, ..=9) => 58.0,
            (..=34, ..=12) => 46.0,
            _ => 34.0,
        };
        let font = Font { family, size, bold: false, italic: false, tracking: 0.0 };
        let mut y = 108.0;
        for line in self.cover_text(cover.title, font, width, size * 1.08) {
            if let Content::Text { glyphs, baseline, .. } = &line.content {
                self.draw(&mut canvas, glyphs, 56.0, y + baseline, text);
            }
            y += line.height;
        }
        if cover.picture.is_none() {
            let rule = Rect { x: PAGE_WIDTH / 2.0 - 24.0, y: y + 20.0, width: 48.0, height: 1.2 };
            canvas.fill(rule, text, 0.9);
        }
        let font = Font { size: 19.0, tracking: 0.08, ..font };
        for line in self.cover_text(&cover.author.to_uppercase(), font, width, 26.0) {
            if let Content::Text { glyphs, baseline, .. } = &line.content {
                self.draw(&mut canvas, glyphs, 56.0, PAGE_HEIGHT - 92.0 + baseline, text);
            }
        }
        if cover.bound {
            hinge(&mut canvas);
        }
        canvas.pixels
    }
}

/// A fine irregular grid, so a plain cover looks like cloth.
fn weave(canvas: &mut Canvas, cloth: Color) {
    let (width, height) = canvas.pixels.dimensions();
    for y in 0..height {
        let light = 0.07 * (1.0 - y as f32 / height as f32);
        for x in 0..width {
            let noise = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263))
                .wrapping_mul(1_274_126_177)
                >> 29;
            let thread = if (x + y) % 3 == 0 { 0.02 } else { 0.0 };
            let lit = mix(cloth, Color(255, 255, 255), light + thread + noise as f32 * 0.004);
            canvas.pixels.put_pixel(x, y, image::Rgba([lit.0, lit.1, lit.2, 255]));
        }
    }
}

/// Darkens the top and the bottom of a picture so white text stays readable.
fn shade(canvas: &mut Canvas) {
    let (width, height) = canvas.pixels.dimensions();
    for y in 0..height {
        let position = y as f32 / height as f32;
        let top = (1.0 - position / 0.55).clamp(0.0, 1.0).powf(1.3) * 0.62;
        let bottom = ((position - 0.7) / 0.3).clamp(0.0, 1.0).powf(1.3) * 0.6;
        let alpha = (top.max(bottom) * 255.0) as u8;
        for x in 0..width {
            canvas.blend(x as i32, y as i32, Color(0, 0, 0), alpha);
        }
    }
}

fn frame(canvas: &mut Canvas, inset: f32, stroke: f32, color: Color) {
    let (width, height) = (PAGE_WIDTH - 2.0 * inset, PAGE_HEIGHT - 2.0 * inset);
    for (x, y, width, height) in [
        (inset, inset, width, stroke),
        (inset, inset + height - stroke, width, stroke),
        (inset, inset, stroke, height),
        (inset + width - stroke, inset, stroke, height),
    ] {
        canvas.fill(Rect { x, y, width, height }, color, 0.85);
    }
}

/// The groove along the spine where a hard cover bends.
fn hinge(canvas: &mut Canvas) {
    for (x, width, color, opacity) in [
        (0.0, 3.0, Color(255, 255, 255), 0.10),
        (13.0, 2.0, Color(0, 0, 0), 0.22),
        (15.0, 2.0, Color(0, 0, 0), 0.12),
        (17.0, 1.5, Color(255, 255, 255), 0.12),
    ] {
        canvas.fill(Rect { x, y: 0.0, width, height: PAGE_HEIGHT }, color, opacity);
    }
}
