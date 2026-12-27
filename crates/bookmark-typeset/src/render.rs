//! Draws pages into images.

use cosmic_text::SwashContent;
use image::{Rgba, RgbaImage, imageops};

use crate::{
    PAGE_HEIGHT, PAGE_WIDTH, Side,
    page::{Content, Glyph, Page, Rect},
    typesetter::{Images, PageStyle, Typesetter},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageLook {
    pub paper: Color,
    pub ink: Color,
    /// Whether the grain of the paper shows.
    pub textured: bool,
}

/// Where a page is in its book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place<'a> {
    /// Even pages are on the left.
    pub number: usize,
    /// Printed at the bottom.
    pub folio: Option<&'a str>,
}

impl Place<'_> {
    pub fn side(self) -> Side {
        if self.number.is_multiple_of(2) { Side::Left } else { Side::Right }
    }
}

impl Typesetter {
    /// Draws a page, or a blank sheet, at `scale` pixels per page unit.
    pub fn render(
        &mut self,
        page: Option<&Page>,
        style: &PageStyle,
        look: PageLook,
        place: Place<'_>,
        scale: f32,
        images: &dyn Images,
    ) -> RgbaImage {
        let (width, height) = style.page_size();
        let mut canvas = Canvas::sized(width, height, scale, look.paper);
        let area = style.text_area(place.side());
        if let Some(page) = page {
            self.draw_lines(&mut canvas, page, area, look, images);
        }
        if let Some(folio) = place.folio {
            let (glyphs, x, baseline) = self.folio(folio, style, place.side());
            let ink = mix(look.paper, look.ink, 0.7);
            self.draw(&mut canvas, &glyphs, x, baseline, ink);
        }
        self.surfaces.light(&mut canvas.pixels, place.side(), look.textured, place.number);
        canvas.pixels
    }

    /// Draws a strip of scrolling text, at `scale` pixels per page unit. There is no paper
    /// behind it: it can fade in on any.
    pub fn render_strip(
        &mut self,
        strip: &Page,
        style: &PageStyle,
        look: PageLook,
        scale: f32,
        images: &dyn Images,
    ) -> RgbaImage {
        let mut canvas = Canvas::clear(style.sheet_width(), strip.height, scale, look.ink);
        self.draw_lines(&mut canvas, strip, style.text_area(Side::Left), look, images);
        canvas.pixels
    }

    fn draw_lines(
        &mut self,
        canvas: &mut Canvas,
        page: &Page,
        area: Rect,
        look: PageLook,
        images: &dyn Images,
    ) {
        for placed in &page.lines {
            let (x, y) = (area.x, area.y + placed.y);
            match &placed.line.content {
                Content::Text { glyphs, baseline, .. } => {
                    self.draw(canvas, glyphs, x, y + baseline, look.ink);
                }
                Content::Rule { rect } => {
                    canvas.fill(offset(*rect, x, y), look.ink, 0.45);
                }
                Content::Image { id, rect } => {
                    let rect = offset(*rect, x, y);
                    match images.get(id) {
                        Some(image) => canvas.image(&image, rect),
                        None => canvas.fill(rect, look.ink, 0.08),
                    }
                }
                Content::Space => {}
            }
        }
    }

    pub(crate) fn draw(
        &mut self,
        canvas: &mut Canvas,
        glyphs: &[Glyph],
        x: f32,
        baseline: f32,
        ink: Color,
    ) {
        for glyph in glyphs {
            let position = (x * canvas.scale, baseline * canvas.scale);
            let physical = glyph.shape.physical(position, canvas.scale);
            let Some(image) = self.glyphs.get_image(&mut self.fonts, physical.cache_key) else {
                continue;
            };
            let left = physical.x + image.placement.left;
            let top = physical.y - image.placement.top;
            let width = image.placement.width as usize;
            if width == 0 {
                continue;
            }
            match image.content {
                SwashContent::Mask => {
                    for (index, alpha) in image.data.iter().enumerate() {
                        let (dx, dy) = ((index % width) as i32, (index / width) as i32);
                        canvas.blend(left + dx, top + dy, ink, *alpha);
                    }
                }
                SwashContent::Color => {
                    for (index, pixel) in image.data.as_chunks::<4>().0.iter().enumerate() {
                        let (dx, dy) = ((index % width) as i32, (index / width) as i32);
                        let color = Color(pixel[0], pixel[1], pixel[2]);
                        canvas.blend(left + dx, top + dy, color, pixel[3]);
                    }
                }
                SwashContent::SubpixelMask => {}
            }
        }
    }
}

pub(crate) struct Canvas {
    pub pixels: RgbaImage,
    pub scale: f32,
}

impl Canvas {
    pub fn new(scale: f32, background: Color) -> Self {
        Self::sized(PAGE_WIDTH, PAGE_HEIGHT, scale, background)
    }

    /// `width` and `height` are in page units.
    pub fn sized(width: f32, height: f32, scale: f32, background: Color) -> Self {
        let width = (width * scale).round().max(1.0) as u32;
        let height = (height * scale).round().max(1.0) as u32;
        let Color(r, g, b) = background;
        Self { pixels: RgbaImage::from_pixel(width, height, Rgba([r, g, b, 255])), scale }
    }

    /// Nothing but what will be drawn. Its edges, once stretched, take the colour of the ink.
    pub fn clear(width: f32, height: f32, scale: f32, ink: Color) -> Self {
        let mut canvas = Self::sized(width, height, scale, ink);
        canvas.pixels.pixels_mut().for_each(|pixel| pixel.0[3] = 0);
        canvas
    }

    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, color: Color, alpha: u8) {
        if alpha == 0 || x < 0 || y < 0 {
            return;
        }
        let Some(pixel) = self.pixels.get_pixel_mut_checked(x as u32, y as u32) else { return };
        let below = pixel.0[3];
        if below < 255 {
            let left = u32::from(below) * (255 - u32::from(alpha)) / 255;
            let total = u32::from(alpha) + left;
            for (channel, value) in pixel.0.iter_mut().zip([color.0, color.1, color.2]) {
                let sum = u32::from(*channel) * left + u32::from(value) * u32::from(alpha);
                *channel = ((sum + total / 2) / total) as u8;
            }
            pixel.0[3] = total as u8;
            return;
        }
        let alpha = u32::from(alpha);
        for (channel, value) in pixel.0.iter_mut().zip([color.0, color.1, color.2]) {
            let blended = u32::from(*channel) * (255 - alpha) + u32::from(value) * alpha;
            *channel = ((blended + 127) / 255) as u8;
        }
    }

    pub fn fill(&mut self, rect: Rect, color: Color, opacity: f32) {
        let scaled = |v: f32| (v * self.scale).round() as i32;
        let (left, top) = (scaled(rect.x), scaled(rect.y));
        let right = scaled(rect.x + rect.width).max(left + 1);
        let bottom = scaled(rect.y + rect.height).max(top + 1);
        let alpha = (opacity * 255.0) as u8;
        for y in top..bottom {
            for x in left..right {
                self.blend(x, y, color, alpha);
            }
        }
    }

    /// Draws a picture over the whole rectangle, cropping what overflows.
    pub fn image(&mut self, image: &RgbaImage, rect: Rect) {
        let width = (rect.width * self.scale).round().max(1.0) as u32;
        let height = (rect.height * self.scale).round().max(1.0) as u32;
        let (source_width, source_height) = image.dimensions();
        let zoom = (source_width as f32 / width as f32).min(source_height as f32 / height as f32);
        let crop_width = ((width as f32 * zoom) as u32).clamp(1, source_width);
        let crop_height = ((height as f32 * zoom) as u32).clamp(1, source_height);
        let crop = imageops::crop_imm(
            image,
            (source_width - crop_width) / 2,
            (source_height - crop_height) / 2,
            crop_width,
            crop_height,
        );
        let resized = imageops::resize(&*crop, width, height, imageops::FilterType::Triangle);
        let left = (rect.x * self.scale).round() as i32;
        let top = (rect.y * self.scale).round() as i32;
        for (x, y, pixel) in resized.enumerate_pixels() {
            let [r, g, b, a] = pixel.0;
            self.blend(left + x as i32, top + y as i32, Color(r, g, b), a);
        }
    }
}

fn offset(rect: Rect, x: f32, y: f32) -> Rect {
    Rect { x: rect.x + x, y: rect.y + y, ..rect }
}

pub(crate) fn mix(a: Color, b: Color, amount: f32) -> Color {
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    Color(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// Graphics cards want the blue first. It is done here because this crate is always
/// optimised: a page has millions of dots.
pub fn swap_red_and_blue(image: &mut RgbaImage) {
    for dot in image.as_chunks_mut::<4>().0 {
        dot.swap(0, 2);
    }
}
