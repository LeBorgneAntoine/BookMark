//! Hands pages to something that is not made of pixels, such as a PDF.

use std::ops::Range;

pub use cosmic_text::fontdb::ID as FontId;

use crate::{
    Side,
    page::{Content, Glyph, Page, Rect},
    render::Place,
    typesetter::{PageStyle, Typesetter},
};

/// Receives what is printed on a page, in page units from its top left corner.
pub trait Sheet {
    fn text(&mut self, run: &GlyphRun<'_>);
    fn rule(&mut self, rect: Rect);
    fn picture(&mut self, id: &str, rect: Rect);
}

/// Glyphs of one font on one baseline.
#[derive(Debug, Clone)]
pub struct GlyphRun<'a> {
    pub font: FontId,
    pub weight: u16,
    pub size: f32,
    pub baseline: f32,
    /// What the ranges of the glyphs refer to.
    pub text: &'a str,
    pub glyphs: Vec<PlacedGlyph>,
}

#[derive(Debug, Clone)]
pub struct PlacedGlyph {
    pub id: u16,
    pub x: f32,
    /// How far above the baseline.
    pub rise: f32,
    /// Characters it stands for.
    pub text: Range<usize>,
}

impl Typesetter {
    pub fn print(
        &mut self,
        page: &Page,
        style: &PageStyle,
        place: Place<'_>,
        sheet: &mut dyn Sheet,
    ) {
        let area = style.text_area(place.side());
        for placed in &page.lines {
            let (x, y) = (area.x, area.y + placed.y);
            let moved = |rect: &Rect| Rect { x: rect.x + x, y: rect.y + y, ..*rect };
            match &placed.line.content {
                Content::Text { glyphs, baseline, text } => {
                    print_line(glyphs, text, x, y + baseline, sheet);
                }
                Content::Rule { rect } => sheet.rule(moved(rect)),
                Content::Image { id, rect } => sheet.picture(id, moved(rect)),
                Content::Space => {}
            }
        }
        if let Some(folio) = place.folio {
            let (glyphs, x, baseline) = self.folio(folio, style, place.side());
            print_line(&glyphs, folio, x, baseline, sheet);
        }
    }

    /// The file of a font, and the number of the font inside it.
    pub fn font_file(&self, font: FontId) -> Option<(Vec<u8>, u32)> {
        self.fonts.db().with_face_data(font, |data, index| (data.to_vec(), index))
    }

    /// The number at the bottom of a page: its glyphs, where they start and their baseline.
    pub(crate) fn folio(
        &mut self,
        folio: &str,
        style: &PageStyle,
        side: Side,
    ) -> (Vec<Glyph>, f32, f32) {
        let area = style.text_area(side);
        let shapes = self.folio_shapes(folio, style);
        let width: f32 = shapes.iter().map(|glyph| glyph.w).sum();
        let glyphs = shapes.into_iter().map(|shape| Glyph { shape, source: 0..0 }).collect();
        (glyphs, area.x + (area.width - width) / 2.0, style.page_size().1 - 28.0)
    }
}

fn print_line(glyphs: &[Glyph], text: &str, x: f32, baseline: f32, sheet: &mut dyn Sheet) {
    let same = |a: &Glyph, b: &Glyph| {
        a.shape.font_id == b.shape.font_id
            && a.shape.font_weight == b.shape.font_weight
            && a.shape.font_size == b.shape.font_size
            && a.shape.y == b.shape.y
    };
    for run in glyphs.chunk_by(same) {
        let first = &run[0].shape;
        sheet.text(&GlyphRun {
            font: first.font_id,
            weight: first.font_weight.0,
            size: first.font_size,
            baseline: baseline + first.y,
            text,
            glyphs: run
                .iter()
                .map(|Glyph { shape, .. }| PlacedGlyph {
                    id: shape.glyph_id,
                    x: x + shape.x + shape.font_size * shape.x_offset,
                    rise: shape.font_size * shape.y_offset,
                    text: shape.start..shape.end,
                })
                .collect(),
        });
    }
}
