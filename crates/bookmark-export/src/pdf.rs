//! PDF: the pages of the application, with real text and sharp letters.

use std::collections::HashMap;

use bookmark_core::{Error, Result};
use bookmark_typeset::{
    FontId, GlyphRun, Images, PAGE_HEIGHT, PAGE_WIDTH, Page, PageStyle, Place, Rect, Sheet,
    Typesetter,
};
use jiff::tz::TimeZone;
use krilla::{
    Data, Document,
    annotation::{Annotation, LinkAnnotation, Target},
    color::luma,
    destination::XyzDestination,
    geom::{self, PathBuilder, Point, Size, Transform},
    image::Image,
    metadata::{DateTime, Metadata, PageLayout},
    num::NormalizedF32,
    outline::{Outline, OutlineNode},
    page::PageSettings,
    paint::Fill,
    surface::Surface,
    text::{Font, GlyphId, KrillaGlyph, Tag},
};

use crate::{Info, picture::jpeg};

/// Points per page unit. Pages are 127 × 183 mm, the size of a paperback, and the default
/// text is 12 points.
const SCALE: f32 = 0.75;

pub struct PdfBook<'a> {
    pub info: Info,
    pub style: &'a PageStyle,
    /// What follows the cover, from the inside of the cover on: the first is on the left.
    pub pages: Vec<PdfPage<'a>>,
    /// Title and first page of each chapter. Entries of the table of contents lead there.
    pub chapters: Vec<(&'a str, usize)>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PdfPage<'a> {
    /// `None` for a blank page.
    pub page: Option<&'a Page>,
    pub folio: Option<&'a str>,
}

pub fn pdf(
    book: &PdfBook<'_>,
    typesetter: &mut Typesetter,
    images: &dyn Images,
) -> Result<Vec<u8>> {
    let size = Size::from_wh(PAGE_WIDTH * SCALE, PAGE_HEIGHT * SCALE).ok_or_else(broken)?;
    let mut document = Document::new();

    let mut page = document.start_page_with(PageSettings::new(size));
    let mut surface = page.surface();
    let cover = Image::from_jpeg(Data::from(book.info.cover.clone()), true).map_err(refused)?;
    surface.draw_image(cover, size);
    surface.finish();
    page.finish();

    let mut ink = Ink { fonts: HashMap::new(), pictures: HashMap::new(), images };
    for (number, PdfPage { page: content, folio }) in book.pages.iter().enumerate() {
        let mut page = document.start_page_with(PageSettings::new(size));
        let Some(content) = content else { continue };
        let mut surface = page.surface();
        surface.push_transform(&Transform::from_scale(SCALE, SCALE));
        let mut runs = Collected::default();
        typesetter.print(content, book.style, Place { number, folio: *folio }, &mut runs);
        for mark in runs.0 {
            ink.draw(mark, typesetter, &mut surface)?;
        }
        surface.pop();
        surface.finish();
        for link in links(book, content, number) {
            page.add_annotation(link);
        }
    }
    document.set_outline(outline(book));
    document.set_metadata(metadata(&book.info));
    document.finish().map_err(|error| Error::Storage(format!("the PDF was refused: {error:?}")))
}

fn broken() -> Error {
    Error::Storage("a page has no size".into())
}

fn refused(error: String) -> Error {
    Error::Storage(format!("a picture was refused: {error}"))
}

/// Where a page is in the file, after the cover.
fn destination(page: usize) -> XyzDestination {
    XyzDestination::new(page + 1, Point::from_xy(0.0, 0.0))
}

fn outline(book: &PdfBook<'_>) -> Outline {
    let mut outline = Outline::new();
    for (title, page) in &book.chapters {
        outline.push_child(OutlineNode::new((*title).to_owned(), destination(*page)));
    }
    outline
}

/// Makes the entries of the table of contents lead to their chapter.
fn links(book: &PdfBook<'_>, page: &Page, number: usize) -> Vec<Annotation> {
    let area = book.style.text_area(Place { number, folio: None }.side());
    let chapters = book.chapters.iter().enumerate();
    chapters
        .filter_map(|(entry, (title, first))| {
            let found = page.entry_area(entry)?;
            let rect = geom::Rect::from_xywh(
                (area.x + found.x) * SCALE,
                (area.y + found.y) * SCALE,
                found.width * SCALE,
                found.height * SCALE,
            )?;
            let target = Target::Destination(destination(*first).into());
            let link = LinkAnnotation::new(rect, target);
            Some(Annotation::new_link(link, Some((*title).to_owned())))
        })
        .collect()
}

fn metadata(info: &Info) -> Metadata {
    let date = info.modified.to_zoned(TimeZone::UTC);
    let created = DateTime::new(date.year().unsigned_abs())
        .month(date.month().unsigned_abs())
        .day(date.day().unsigned_abs())
        .hour(date.hour().unsigned_abs())
        .minute(date.minute().unsigned_abs())
        .second(date.second().unsigned_abs())
        .utc_offset_hour(0)
        .utc_offset_minute(0);
    let mut metadata = Metadata::new()
        .title(info.title.clone())
        .language(info.language.clone())
        .creator("BookMark".into())
        .creation_date(created)
        .page_layout(PageLayout::TwoPageRight);
    if !info.author.is_empty() {
        metadata = metadata.authors(vec![info.author.clone()]);
    }
    if !info.genre.is_empty() {
        metadata = metadata.keywords(vec![info.genre.clone()]);
    }
    metadata
}

/// What is on a page. Collected first: drawing needs the typesetter too, for its fonts.
enum Mark {
    Text {
        font: FontId,
        weight: u16,
        size: f32,
        start: Point,
        text: String,
        glyphs: Vec<KrillaGlyph>,
    },
    Rule(Rect),
    Picture(String, Rect),
}

#[derive(Default)]
struct Collected(Vec<Mark>);

impl Sheet for Collected {
    fn text(&mut self, run: &GlyphRun<'_>) {
        let Some(first) = run.glyphs.first() else { return };
        // Only the characters of this run, so that a line does not carry its paragraph.
        let from = run.glyphs.iter().map(|glyph| glyph.text.start).min().unwrap_or_default();
        let to = run.glyphs.iter().map(|glyph| glyph.text.end).max().unwrap_or_default();
        let glyphs = run
            .glyphs
            .iter()
            .enumerate()
            .map(|(index, glyph)| {
                // Letters go exactly where the typesetter put them.
                let next = run.glyphs.get(index + 1).map_or(glyph.x, |next| next.x);
                KrillaGlyph::new(
                    GlyphId::new(u32::from(glyph.id)),
                    (next - glyph.x) / run.size,
                    0.0,
                    glyph.rise / run.size,
                    0.0,
                    glyph.text.start - from..glyph.text.end - from,
                    None,
                )
            })
            .collect();
        self.0.push(Mark::Text {
            font: run.font,
            weight: run.weight,
            size: run.size,
            start: Point::from_xy(first.x, run.baseline),
            text: run.text[from..to].to_owned(),
            glyphs,
        });
    }

    fn rule(&mut self, rect: Rect) {
        self.0.push(Mark::Rule(rect));
    }

    fn picture(&mut self, id: &str, rect: Rect) {
        self.0.push(Mark::Picture(id.to_owned(), rect));
    }
}

/// Fonts and pictures already in the document.
struct Ink<'a> {
    fonts: HashMap<(FontId, u16), Font>,
    pictures: HashMap<String, Option<Image>>,
    images: &'a dyn Images,
}

impl Ink<'_> {
    fn draw(
        &mut self,
        mark: Mark,
        typesetter: &Typesetter,
        surface: &mut Surface<'_>,
    ) -> Result<()> {
        match mark {
            Mark::Text { font, weight, size, start, text, glyphs } => {
                let font = self.font(font, weight, typesetter)?;
                surface.set_fill(Some(black(1.0)));
                surface.draw_glyphs(start, &glyphs, font, &text, size, false);
            }
            Mark::Rule(rect) => {
                let mut path = PathBuilder::new();
                let rect = geom::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height);
                path.push_rect(rect.ok_or_else(broken)?);
                surface.set_fill(Some(black(0.45)));
                surface.draw_path(&path.finish().ok_or_else(broken)?);
            }
            Mark::Picture(id, rect) => {
                if let Some(picture) = self.picture(&id)? {
                    let size = Size::from_wh(rect.width, rect.height).ok_or_else(broken)?;
                    surface.push_transform(&Transform::from_translate(rect.x, rect.y));
                    surface.draw_image(picture, size);
                    surface.pop();
                }
            }
        }
        Ok(())
    }

    fn font(&mut self, id: FontId, weight: u16, typesetter: &Typesetter) -> Result<Font> {
        if let Some(font) = self.fonts.get(&(id, weight)) {
            return Ok(font.clone());
        }
        let missing = || Error::Storage("a font could not be read".into());
        let (file, index) = typesetter.font_file(id).ok_or_else(missing)?;
        // The weight is the only thing the typesetter varies.
        let axes = [(Tag::new(b"wght"), f32::from(weight))];
        let font = Font::new_variable(Data::from(file), index, &axes).ok_or_else(missing)?;
        self.fonts.insert((id, weight), font.clone());
        Ok(font)
    }

    fn picture(&mut self, id: &str) -> Result<Option<Image>> {
        if let Some(picture) = self.pictures.get(id) {
            return Ok(picture.clone());
        }
        let picture = match self.images.get(id) {
            Some(picture) => {
                Some(Image::from_jpeg(Data::from(jpeg(&picture)?), true).map_err(refused)?)
            }
            None => None,
        };
        self.pictures.insert(id.to_owned(), picture.clone());
        Ok(picture)
    }
}

fn black(opacity: f32) -> Fill {
    Fill {
        paint: luma::Color::black().into(),
        opacity: NormalizedF32::new(opacity).unwrap_or(NormalizedF32::ONE),
        rule: Default::default(),
    }
}
