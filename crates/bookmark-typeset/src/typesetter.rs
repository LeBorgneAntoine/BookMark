use std::{collections::HashMap, ops::Range, sync::Arc};

use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, LayoutGlyph, Metrics, Shaping, Style, SwashCache, Weight,
    Wrap, fontdb,
};
use image::RgbaImage;
use unicode_linebreak::BreakOpportunity;

pub use crate::fonts::BookFont;
use crate::{
    PAGE_HEIGHT, PAGE_WIDTH, Side,
    breaking::{Break, Measure, Piece, break_lines},
    fonts,
    markdown::{Block, BlockKind, Run, Text, parse},
    page::{Content, Glyph, Line, Page, Placed, Rect},
    paginate::{cut, paginate},
    surface::Surfaces,
};

const DROP_CAP_LINES: usize = 3;
/// Shorter words are never hyphenated.
const MIN_HYPHENATED: usize = 6;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Margins {
    Narrow,
    #[default]
    Normal,
    Wide,
}

/// What the text is poured into.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Format {
    /// Pages of a book, with their margins.
    #[default]
    Page,
    /// Pages of another shape, for a book that fills a screen.
    Sheet { width: f32, height: f32 },
    /// One long column of this width, cut into strips.
    Scroll { width: f32 },
}

/// Room on both sides of a scrolling column, for letters that lean out of it.
const BLEED: f32 = 24.0;
/// A strip of scrolling text is about this high.
const STRIP: f32 = 11.3;

#[derive(Debug, Clone, PartialEq)]
pub struct PageStyle {
    pub format: Format,
    pub font: BookFont,
    pub font_size: f32,
    /// Multiple of the font size.
    pub line_height: f32,
    pub margins: Margins,
    pub justify: bool,
    /// Language tag used to hyphenate, or `None` to never split words.
    pub hyphenate: Option<String>,
    /// Indent paragraphs. Otherwise they are separated by space.
    pub indent: bool,
    pub drop_caps: bool,
}

impl Default for PageStyle {
    fn default() -> Self {
        Self {
            format: Format::default(),
            font: BookFont::ALL[0],
            font_size: 16.0,
            line_height: 1.55,
            margins: Margins::Normal,
            justify: true,
            hyphenate: Some("en".into()),
            indent: true,
            drop_caps: true,
        }
    }
}

impl PageStyle {
    fn margins(&self) -> (f32, f32) {
        match self.margins {
            Margins::Narrow => (44.0, 36.0),
            Margins::Normal => (56.0, 48.0),
            Margins::Wide => (70.0, 64.0),
        }
    }

    /// Lines of a page are at whole units. A scrolling text keeps its proportions instead, so
    /// that a larger one is the same, seen from closer.
    fn whole(&self, height: f32) -> f32 {
        if self.is_scroll() { height } else { height.round() }
    }

    pub(crate) fn leading(&self) -> f32 {
        self.whole(self.font_size * self.line_height)
    }

    /// Where text goes on a page. The inner margin is wider, to clear the fold.
    pub fn text_area(&self, side: Side) -> Rect {
        if let Format::Scroll { width } = self.format {
            // The height only limits pictures and openings.
            return Rect { x: BLEED, y: 0.0, width, height: PAGE_HEIGHT };
        }
        let (inner, outer) = self.margins();
        let (top, bottom) = (54.0, 60.0);
        let leading = self.leading();
        let (page_width, page_height) = self.page_size();
        // Whole lines only, so facing pages end at the same height.
        let lines = ((page_height - top - bottom) / leading).floor().max(1.0);
        let room = page_width - inner - outer;
        let width = match self.format {
            Format::Sheet { .. } => room.min(self.longest_line()),
            _ => room,
        };
        let x = if side == Side::Left { outer } else { inner } + (room - width) / 2.0;
        Rect { x, y: top, width, height: lines * leading }
    }
}

impl PageStyle {
    pub fn is_scroll(&self) -> bool {
        matches!(self.format, Format::Scroll { .. })
    }

    /// Width of the images of the pages.
    pub fn sheet_width(&self) -> f32 {
        match self.format {
            Format::Scroll { width } => width + BLEED * 2.0,
            _ => self.page_size().0,
        }
    }

    /// Width and height of a page. A scrolling text has none, and takes those of a book.
    pub fn page_size(&self) -> (f32, f32) {
        match self.format {
            Format::Sheet { width, height } => (width, height),
            _ => (PAGE_WIDTH, PAGE_HEIGHT),
        }
    }

    /// Where margins that follow the paper stop: beyond, the eye no longer finds the next
    /// line.
    pub fn longest_line(&self) -> f32 {
        match self.margins {
            Margins::Narrow => f32::INFINITY,
            Margins::Normal => self.font_size * 40.0,
            Margins::Wide => self.font_size * 30.0,
        }
    }

    /// How to print what is not the text itself. It keeps the width of a page, in the middle
    /// of a scrolling column, this far to the right.
    fn apart(&self) -> (Self, f32) {
        match self.format {
            Format::Page | Format::Sheet { .. } => (self.clone(), 0.0),
            Format::Scroll { width } => {
                let style = Self { format: Format::Page, ..self.clone() };
                let shift = (width - style.text_area(Side::Left).width) / 2.0;
                (style, shift)
            }
        }
    }
}

/// Letters of the last page never get smaller than this.
const SMALLEST_CLOSING: f32 = 11.0;

/// What is printed on the page after the last one.
#[derive(Debug, Clone, Copy, Default)]
pub struct Closing<'a> {
    pub heading: &'a str,
    pub note: &'a str,
    /// Label and explanation of each framed choice.
    pub choices: &'a [(&'a str, &'a str)],
    /// Discreet choices below them, two on a line.
    pub asides: &'a [&'a str],
}

/// Gives access to a book's pictures.
pub trait Images {
    fn get(&self, id: &str) -> Option<Arc<RgbaImage>>;
}

pub struct NoImages;

impl Images for NoImages {
    fn get(&self, _: &str) -> Option<Arc<RgbaImage>> {
        None
    }
}

/// What is printed above the text of a chapter.
#[derive(Debug, Clone, Default)]
pub struct Opening<'a> {
    pub label: &'a str,
    pub title: &'a str,
}

/// A line of the table of contents.
#[derive(Debug, Clone)]
pub struct Entry {
    pub title: String,
    pub page: String,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Font {
    pub family: &'static str,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    /// In ems.
    pub tracking: f32,
}

#[derive(PartialEq, Eq, Hash)]
struct BlockKey {
    kind: BlockKindKey,
    indent: bool,
    drop_cap: bool,
    /// Never leave what comes before alone at the bottom of a page.
    glued: bool,
    after_quote: bool,
}

#[derive(PartialEq, Eq, Hash)]
enum BlockKindKey {
    Paragraph(Text),
    Heading(Text),
    Quote(Text),
    Break,
    Image { id: String, caption: String, size: (u32, u32) },
}

/// Lays text out and draws it. Keeps fonts, glyphs and laid out paragraphs in memory, so
/// typing or streaming into a chapter only costs the paragraph that changed.
pub struct Typesetter {
    pub(crate) fonts: FontSystem,
    pub(crate) glyphs: SwashCache,
    blocks: HashMap<BlockKey, Vec<Arc<Line>>>,
    openings: HashMap<(String, String), Vec<Placed>>,
    style: PageStyle,
    pub(crate) surfaces: Surfaces,
}

/// Paragraphs kept before the cache starts over.
const MAX_CACHED_BLOCKS: usize = 20_000;

impl Default for Typesetter {
    fn default() -> Self {
        Self::new()
    }
}

impl Typesetter {
    pub fn new() -> Self {
        let sources = fonts::FILES.map(|bytes| fontdb::Source::Binary(Arc::new(bytes)));
        Self {
            fonts: FontSystem::new_with_fonts(sources),
            glyphs: SwashCache::new(),
            blocks: HashMap::new(),
            openings: HashMap::new(),
            style: PageStyle::default(),
            surfaces: Surfaces::default(),
        }
    }

    pub fn chapter(
        &mut self,
        style: &PageStyle,
        opening: &Opening<'_>,
        source: &str,
        images: &dyn Images,
    ) -> (Vec<Block>, Vec<Page>) {
        if self.style != *style || self.blocks.len() > MAX_CACHED_BLOCKS {
            self.blocks.clear();
            self.openings.clear();
            self.style = style.clone();
        }
        let area = style.text_area(Side::Left);
        let blocks = parse(source);
        let key = (opening.label.to_owned(), opening.title.to_owned());
        let mut lines = match self.openings.get(&key) {
            Some(lines) => lines.clone(),
            None => {
                let lines = self.opening(style, opening, area);
                self.openings.insert(key, lines.clone());
                lines
            }
        };
        let mut previous: Option<&BlockKind> = None;
        for (index, block) in blocks.iter().enumerate() {
            let after_heading = matches!(previous, Some(BlockKind::Heading(_)));
            let after_quote = matches!(previous, Some(BlockKind::Quote(_)));
            let first = previous.is_none();
            let key = BlockKey {
                indent: style.indent && matches!(previous, Some(BlockKind::Paragraph(_))),
                drop_cap: style.drop_caps && first,
                glued: after_heading || first,
                after_quote,
                kind: match &block.kind {
                    BlockKind::Paragraph(text) => BlockKindKey::Paragraph(text.clone()),
                    BlockKind::Heading(text) => BlockKindKey::Heading(text.clone()),
                    BlockKind::Quote(text) => BlockKindKey::Quote(text.clone()),
                    BlockKind::Break => BlockKindKey::Break,
                    BlockKind::Image { id, caption } => BlockKindKey::Image {
                        id: id.clone(),
                        caption: caption.clone(),
                        size: images.get(id).map_or((3, 2), |image| image.dimensions()),
                    },
                },
            };
            let set = match self.blocks.get(&key) {
                Some(lines) => lines.clone(),
                None => {
                    let mut lines = self.block(style, &key, area);
                    if let Some(first) = lines.first_mut() {
                        first.glued |= key.glued;
                        if key.after_quote {
                            let room = style.whole(style.leading() / 2.0);
                            first.space_before = first.space_before.max(room);
                        }
                    }
                    let lines: Vec<_> = lines.into_iter().map(Arc::new).collect();
                    self.blocks.insert(key, lines.clone());
                    lines
                }
            };
            for line in set {
                let origin = block.source.start;
                lines.push(Placed { line, y: 0.0, block: Some(index), origin, entry: None });
            }
            previous = Some(&block.kind);
        }
        let pages = if style.is_scroll() {
            // Room before the next chapter, and to write a paragraph after the last one.
            let end = Line { glued: true, ..space(style.leading() * 3.0) };
            lines.extend(placed(vec![end]));
            strips(lines, area.width, style.leading() * STRIP)
        } else {
            pages(lines, area)
        };
        (blocks, pages)
    }

    fn opening(&mut self, style: &PageStyle, opening: &Opening<'_>, area: Rect) -> Vec<Placed> {
        let leading = style.leading();
        let family = style.font.family;
        let size = style.font_size;
        let above = match style.is_scroll() {
            true => leading * 3.5,
            false => (leading * 4.0).min(area.height * 0.2),
        };
        let mut lines = vec![space(above)];
        let label = opening.label.to_uppercase();
        let small = Font { family, size: size * 0.72, bold: false, italic: false, tracking: 0.16 };
        lines.extend(self.centered(&label, small, area.width, leading));
        let large = Font { family, size: size * 1.75, bold: false, italic: false, tracking: 0.0 };
        lines.extend(self.centered(opening.title, large, area.width, style.whole(size * 2.1)));
        let rule = Rect { x: area.width / 2.0 - 16.0, y: leading * 0.7, width: 32.0, height: 0.8 };
        lines.push(Line {
            height: leading * 2.0,
            space_before: 0.0,
            glued: true,
            content: Content::Rule { rect: rule },
        });
        // Bring the first line of text back on the grid shared by facing pages.
        let used: f32 = lines.iter().map(|line| line.height).sum();
        lines.push(space((used / leading).ceil() * leading - used));
        placed(lines)
    }

    fn block(&mut self, style: &PageStyle, key: &BlockKey, area: Rect) -> Vec<Line> {
        let leading = style.leading();
        let font = Font {
            family: style.font.family,
            size: style.font_size,
            bold: false,
            italic: false,
            tracking: 0.0,
        };
        let paragraph_space = if style.indent { 0.0 } else { style.whole(leading * 0.6) };
        match &key.kind {
            BlockKindKey::Paragraph(text) => {
                let indent = if key.indent { style.font_size * 1.4 } else { 0.0 };
                let mut lines = Vec::new();
                if key.drop_cap {
                    lines = self.with_drop_cap(style, text, font, area.width);
                }
                if lines.is_empty() {
                    let set = Setting { width: area.width, x: 0.0, reductions: &[indent] };
                    lines = self.text_lines(style, text, font, &set);
                }
                keep_ends_together(&mut lines);
                if let Some(first) = lines.first_mut() {
                    first.space_before = paragraph_space;
                }
                lines
            }
            BlockKindKey::Heading(text) => {
                let font = Font { size: style.font_size * 1.2, bold: true, ..font };
                let set = Setting { width: area.width, x: 0.0, reductions: &[] };
                let style = PageStyle { justify: false, hyphenate: None, ..style.clone() };
                let mut lines = self.text_lines(&style, text, font, &set);
                glue(&mut lines);
                if let Some(first) = lines.first_mut() {
                    first.space_before = leading;
                }
                lines
            }
            BlockKindKey::Quote(text) => {
                let inset = style.font_size * 1.5;
                let set = Setting { width: area.width - 2.0 * inset, x: inset, reductions: &[] };
                let mut lines = self.text_lines(style, text, Font { italic: true, ..font }, &set);
                keep_ends_together(&mut lines);
                if let Some(first) = lines.first_mut() {
                    first.space_before = style.whole(leading / 2.0);
                }
                lines
            }
            BlockKindKey::Break => {
                let mut lines = self.centered("*   *   *", font, area.width, leading * 2.0);
                for line in &mut lines {
                    line.glued = true;
                    if let Content::Text { glyphs, .. } = &mut line.content {
                        // The ornament is not in the manuscript as such.
                        glyphs.iter_mut().for_each(|glyph| glyph.source = 0..0);
                    }
                }
                lines
            }
            BlockKindKey::Image { id, caption, size } => {
                self.image_lines(style, font, id, caption, *size, area)
            }
        }
    }

    fn image_lines(
        &mut self,
        style: &PageStyle,
        font: Font,
        id: &str,
        caption: &str,
        (width, height): (u32, u32),
        area: Rect,
    ) -> Vec<Line> {
        let leading = style.leading();
        let ratio = width.max(1) as f32 / height.max(1) as f32;
        let box_height = (area.width / ratio).min(area.height * 0.72);
        let box_width = box_height * ratio;
        let total = (box_height / leading).ceil() * leading;
        let rect = Rect {
            x: (area.width - box_width) / 2.0,
            y: (total - box_height) / 2.0,
            width: box_width,
            height: box_height,
        };
        let mut lines = vec![Line {
            height: total,
            space_before: leading,
            glued: false,
            content: Content::Image { id: id.to_owned(), rect },
        }];
        if !caption.is_empty() {
            let font = Font { size: font.size * 0.84, italic: true, ..font };
            let mut caption = self.centered(caption, font, area.width, leading);
            glue(&mut caption);
            lines.append(&mut caption);
        }
        lines.push(Line { glued: true, ..space(leading) });
        lines
    }

    /// Returns nothing when the paragraph is not suited to a drop cap.
    fn with_drop_cap(
        &mut self,
        style: &PageStyle,
        text: &Text,
        font: Font,
        width: f32,
    ) -> Vec<Line> {
        let Some(letter) = text.plain.chars().next().filter(|c| c.is_alphabetic()) else {
            return Vec::new();
        };
        let leading = style.leading();
        let Some(ratio) = self.cap_height(font) else { return Vec::new() };
        let height = leading * (DROP_CAP_LINES - 1) as f32 + font.size * ratio;
        let cap_font = Font { size: height / ratio, ..font };
        let cap = slice(text, 0..letter.len_utf8());
        let Some(mut glyph) = self.shape(&cap, cap_font).into_iter().next() else {
            return Vec::new();
        };
        let reductions = [glyph.w + font.size * 0.35; DROP_CAP_LINES];
        let set = Setting { width, x: 0.0, reductions: &reductions };
        let rest = slice(text, letter.len_utf8()..text.plain.len());
        let mut lines = self.text_lines(style, &rest, font, &set);
        if lines.len() <= DROP_CAP_LINES {
            return Vec::new();
        }
        glyph.y = leading * (DROP_CAP_LINES - 1) as f32;
        // Large letters have a visible gap on their left: align the stem with the margin.
        if let Some(font) = self.fonts.get_font(glyph.font_id, glyph.font_weight) {
            let font = font.as_swash();
            let bearing = font.glyph_metrics(&[]).lsb(glyph.glyph_id);
            glyph.x -= bearing * cap_font.size / f32::from(font.metrics(&[]).units_per_em);
        }
        let source = text.to_source(0);
        // The lines were made without the letter: count it again.
        let printed: Arc<str> = format!("{}-", text.plain).into();
        for line in &mut lines {
            if let Content::Text { glyphs, text, .. } = &mut line.content {
                *text = printed.clone();
                for glyph in glyphs {
                    glyph.shape.start += letter.len_utf8();
                    glyph.shape.end += letter.len_utf8();
                }
            }
        }
        if let Content::Text { glyphs, .. } = &mut lines[0].content {
            let glyph = Glyph { source: source..source + letter.len_utf8(), shape: glyph };
            glyphs.insert(0, glyph);
        }
        glue(&mut lines[..DROP_CAP_LINES]);
        lines[0].glued = false;
        lines
    }

    fn cap_height(&mut self, font: Font) -> Option<f32> {
        let sample = Text::from("H");
        let glyph = self.shape(&sample, font).into_iter().next()?;
        let font = self.fonts.get_font(glyph.font_id, glyph.font_weight)?;
        let metrics = font.as_swash().metrics(&[]);
        let ratio = metrics.cap_height / f32::from(metrics.units_per_em);
        (0.4..1.0).contains(&ratio).then_some(ratio)
    }

    /// Breaks text into lines.
    fn text_lines(
        &mut self,
        style: &PageStyle,
        text: &Text,
        font: Font,
        set: &Setting<'_>,
    ) -> Vec<Line> {
        let leading = style.leading().max(style.whole(font.size * 1.3));
        let glyphs = self.shape(text, font);
        // With a hyphen at its end, for the lines that need one.
        let printed: Arc<str> = format!("{}-", text.plain).into();
        let hyphen = self.shape(&Text::from("-"), font).into_iter().next();
        let hyphen_width = hyphen.as_ref().map_or(0.0, |glyph| glyph.w);
        let mut breaks = break_points(&text.plain, style.hyphenate.as_deref(), hyphen_width);
        add_emergency_breaks(&mut breaks, &glyphs, set.width);
        let pieces = pieces(&text.plain, &glyphs, &breaks);
        let shapes: Vec<Piece> = pieces.iter().map(|(_, piece)| *piece).collect();
        let measure = Measure { width: set.width, reductions: set.reductions };
        let ranges = break_lines(&shapes, &measure);
        let count = ranges.len();
        let baseline = baseline(leading, font.size);
        ranges
            .into_iter()
            .enumerate()
            .map(|(index, range)| {
                let last = &shapes[range.end - 1];
                let hyphenated = matches!(last.after, Break::Hyphen(_)) && index + 1 < count;
                let full = measure.line(index);
                let line = &pieces[range];
                let inner = &line[..line.len() - 1];
                let spaces: f32 = inner.iter().map(|(_, piece)| piece.space).sum();
                let natural: f32 = line.iter().map(|(_, piece)| piece.width).sum::<f32>()
                    + spaces
                    + if hyphenated { hyphen_width } else { 0.0 };
                let ends_paragraph = index + 1 == count || last.after == Break::Forced;
                let slack = full - natural;
                let stretch = if spaces > 0.0 && (slack < 0.0 || (style.justify && !ends_paragraph))
                {
                    1.0 + slack / spaces
                } else {
                    1.0
                };
                let mut x = set.x + (set.width - full);
                let mut placed = Vec::new();
                for (range, piece) in line {
                    let origin = glyphs.get(range.start).map_or(0.0, |glyph| glyph.x);
                    for glyph in &glyphs[range.clone()] {
                        let start = text.to_source(glyph.start);
                        let source = start..start + (glyph.end - glyph.start);
                        let mut shape = glyph.clone();
                        shape.x = x + (glyph.x - origin);
                        placed.push(Glyph { shape, source });
                    }
                    x += piece.width + piece.space * stretch;
                }
                // The space that ends a line takes no room.
                let trailing = line.last().map_or(0.0, |(_, piece)| piece.space);
                if trailing > 0.0 {
                    let text = &text.plain;
                    placed
                        .iter_mut()
                        .rev()
                        .take_while(|glyph| {
                            text[glyph.shape.start..glyph.shape.end].trim().is_empty()
                        })
                        .for_each(|glyph| glyph.shape.w = 0.0);
                }
                if hyphenated && let Some(mut hyphen) = hyphen.clone() {
                    let end = placed.last().map_or(0, |glyph| glyph.source.end);
                    hyphen.x = x - last.space * stretch;
                    (hyphen.start, hyphen.end) = (text.plain.len(), printed.len());
                    placed.push(Glyph { shape: hyphen, source: end..end });
                }
                Line {
                    height: leading,
                    space_before: 0.0,
                    glued: false,
                    content: Content::Text { glyphs: placed, baseline, text: printed.clone() },
                }
            })
            .collect()
    }

    fn centered(&mut self, text: &str, font: Font, width: f32, height: f32) -> Vec<Line> {
        let style = PageStyle { justify: false, hyphenate: None, ..self.style.clone() };
        let set = Setting { width, x: 0.0, reductions: &[] };
        let mut lines = self.text_lines(&style, &Text::from(text), font, &set);
        for line in &mut lines {
            line.height = height;
            line.glued = true;
            if let Content::Text { glyphs, baseline: at, .. } = &mut line.content {
                *at = baseline(height, font.size);
                let end = glyphs
                    .iter()
                    .rev()
                    .find(|glyph| !text[glyph.source.clone()].trim().is_empty())
                    .map_or(0.0, |glyph| glyph.shape.x + glyph.shape.w);
                let shift = (width - end) / 2.0;
                glyphs.iter_mut().for_each(|glyph| glyph.shape.x += shift);
            }
        }
        lines
    }

    pub(crate) fn cover_text(
        &mut self,
        text: &str,
        font: Font,
        width: f32,
        height: f32,
    ) -> Vec<Line> {
        self.centered(text, font, width, height)
    }

    /// Title, author and genre on a page of their own.
    pub fn title_page(
        &mut self,
        style: &PageStyle,
        title: &str,
        author: &str,
        genre: &str,
    ) -> Page {
        let (scrolls, (style, shift)) = (style.is_scroll(), style.apart());
        let area = style.text_area(Side::Right);
        let family = style.font.family;
        let font = |size: f32| Font { family, size, bold: false, italic: false, tracking: 0.0 };
        let mut lines = vec![space(area.height * 0.24)];
        lines.extend(self.centered(title, font(34.0), area.width, 44.0));
        let rule = Rect { x: area.width / 2.0 - 20.0, y: 22.0, width: 40.0, height: 0.8 };
        lines.push(Line { content: Content::Rule { rect: rule }, ..space(46.0) });
        let author_font = Font { italic: true, ..font(18.0) };
        lines.extend(self.centered(author, author_font, area.width, 28.0));
        let genre_font = Font { tracking: 0.16, ..font(10.5) };
        let mut genre = self.centered(&genre.to_uppercase(), genre_font, area.width, 20.0);
        let used: f32 = lines.iter().chain(&genre).map(|line| line.height).sum();
        lines.push(space((area.height - used).max(0.0)));
        lines.append(&mut genre);
        alone(single_page(lines, area), scrolls, shift)
    }

    pub fn contents(&mut self, style: &PageStyle, heading: &str, entries: &[Entry]) -> Vec<Page> {
        let (scrolls, (style, shift)) = (style.is_scroll(), &style.apart());
        let area = style.text_area(Side::Left);
        let family = style.font.family;
        let size = style.font_size;
        let font = Font { family, size, bold: false, italic: false, tracking: 0.0 };
        let leading = style.leading();
        let mut lines = vec![space(leading)];
        let title = Font { size: size * 1.5, ..font };
        lines.extend(self.centered(heading, title, area.width, leading * 2.0));
        lines.push(space(leading));
        let mut lines = placed(lines);
        let ragged = PageStyle { justify: false, hyphenate: None, ..style.clone() };
        for (index, entry) in entries.iter().enumerate() {
            let set = Setting { width: area.width - 44.0, x: 0.0, reductions: &[] };
            let mut entry_lines =
                self.text_lines(&ragged, &Text::from(entry.title.as_str()), font, &set);
            let number = self.shape(&Text::from(entry.page.as_str()), font);
            let width: f32 = number.iter().map(|glyph| glyph.w).sum();
            if let Some(Line { content: Content::Text { glyphs, text, .. }, .. }) =
                entry_lines.last_mut()
            {
                let before = text.len() + 1;
                *text = format!("{text} {}", entry.page).into();
                glyphs.extend(number.into_iter().map(|mut shape| {
                    shape.x += area.width - width;
                    shape.start += before;
                    shape.end += before;
                    Glyph { shape, source: 0..0 }
                }));
            }
            glue(&mut entry_lines);
            if let Some(first) = entry_lines.first_mut() {
                first.glued = false;
                first.space_before = (leading * 0.3).round();
            }
            lines.extend(placed(entry_lines).into_iter().map(|mut line| {
                line.entry = Some(index);
                line
            }));
        }
        if scrolls {
            return vec![alone(stacked(spaced(lines), area), true, *shift)];
        }
        pages(lines, area)
    }

    /// A page with a short message in its middle, in italics.
    pub fn message_page(&mut self, style: &PageStyle, message: &str) -> Page {
        let (scrolls, (style, shift)) = (style.is_scroll(), style.apart());
        let area = style.text_area(Side::Left);
        let font = Font {
            family: style.font.family,
            size: style.font_size,
            bold: false,
            italic: true,
            tracking: 0.0,
        };
        let mut lines = vec![space(area.height * 0.36)];
        lines.extend(self.centered(message, font, area.width * 0.999, style.leading()));
        alone(single_page(lines, area), scrolls, shift)
    }

    /// The page after the last one. Its choices, then its asides, are entries of the page.
    /// Everything has to fit, whatever the text of the book looks like, so its letters get
    /// smaller until it does.
    pub fn closing_page(&mut self, style: &PageStyle, closing: &Closing<'_>) -> Page {
        let (scrolls, (style, shift)) = (style.is_scroll(), style.apart());
        let height = style.text_area(Side::Left).height;
        let mut size = style.font_size.min(18.0);
        loop {
            let page = self.closing_in(&style, closing, size);
            let used: f32 = page.lines.iter().map(|placed| placed.line.height).sum();
            if used <= height || size <= SMALLEST_CLOSING {
                return alone(page, scrolls, shift);
            }
            size -= 1.0;
        }
    }

    fn closing_in(&mut self, style: &PageStyle, closing: &Closing<'_>, size: f32) -> Page {
        let area = style.text_area(Side::Left);
        let family = style.font.family;
        let leading = (size * 1.6).round();
        let font = Font { family, size, bold: false, italic: false, tracking: 0.0 };
        let italic = Font { italic: true, ..font };
        let small = Font { size: size * 0.86, ..italic };
        // Centred text may be as wide as the page: rounding must not break a line.
        let width = area.width * 0.999;

        // The more there is to choose from, the higher the page begins.
        let above = match closing.choices.len() {
            0 => 0.34,
            _ if closing.asides.len() < 2 => 0.18,
            _ => 0.03,
        };
        let mut lines = vec![space(area.height * above)];
        lines.extend(self.centered(closing.heading, Font { size: 26.0, ..font }, width, 36.0));
        let rule = Rect { x: area.width / 2.0 - 20.0, y: 16.0, width: 40.0, height: 0.8 };
        lines.push(Line { content: Content::Rule { rect: rule }, ..space(34.0) });
        if !closing.note.is_empty() {
            lines.extend(self.centered(closing.note, italic, width, leading));
            lines.push(space(leading));
        }
        let mut lines = placed(lines);

        let wide = closing.asides.len() > 1;
        let share = if wide { 0.96 } else { 0.84 };
        let frame = Rect {
            x: area.width * (1.0 - share) / 2.0,
            width: area.width * share,
            ..Rect::default()
        };
        let room = (frame.width - size * 1.6, frame.x + size * 0.8);
        for (index, (label, hint)) in closing.choices.iter().enumerate() {
            let padding = (leading * 0.5).round();
            let mut inside = vec![space(padding)];
            let large = Font { size: size * 1.12, ..font };
            for (text, font, height) in
                [(label, large, leading), (hint, small, (leading * 0.82).round())]
            {
                if !text.is_empty() {
                    inside.extend(shifted(self.centered(text, font, room.0, height), room.1));
                }
            }
            inside.push(space(padding));
            let height: f32 = inside.iter().map(|line| line.height).sum();
            let thin = 0.8;
            let sides = [
                Rect { height: thin, ..frame },
                Rect { y: height - thin, height: thin, ..frame },
                Rect { y: thin, width: thin, height: height - thin * 2.0, ..frame },
                Rect {
                    x: frame.x + frame.width - thin,
                    y: thin,
                    width: thin,
                    height: height - thin * 2.0,
                },
            ];
            let sides = sides.map(|rect| Line { content: Content::Rule { rect }, ..space(0.0) });
            lines.extend(sides.into_iter().chain(inside).map(|line| entry(line, index)));
            lines.extend(placed(vec![space((leading * 0.6).round())]));
        }
        let mut index = closing.choices.len();
        for row in closing.asides.chunks(2) {
            lines.extend(placed(vec![space((leading * 0.4).round())]));
            let column = area.width / row.len() as f32;
            for (place, aside) in row.iter().enumerate() {
                let text = self.centered(aside, small, column * 0.999, leading);
                let height: f32 = text.iter().map(|line| line.height).sum();
                for line in shifted(text, column * place as f32) {
                    let rule = underline(&line, leading);
                    lines.push(entry(line, index));
                    lines.extend(rule.map(|line| entry(line, index)));
                }
                // Back up, to put the next one beside it.
                if place + 1 < row.len() {
                    lines.extend(placed(vec![space(-height)]));
                }
                index += 1;
            }
        }
        stacked(lines, area)
    }

    pub(crate) fn folio_shapes(&mut self, folio: &str, style: &PageStyle) -> Vec<LayoutGlyph> {
        let family = style.font.family;
        let font = Font { family, size: 11.0, bold: false, italic: false, tracking: 0.0 };
        self.shape(&Text::from(folio), font)
    }

    /// Glyphs of a text on a single line, or one line per line break.
    pub(crate) fn shape(&mut self, text: &Text, font: Font) -> Vec<LayoutGlyph> {
        if text.plain.is_empty() {
            return Vec::new();
        }
        let metrics = Metrics::new(font.size, font.size);
        let mut buffer = Buffer::new_empty(metrics);
        buffer.set_wrap(Wrap::None);
        buffer.set_size(None, None);
        let base = Attrs::new().family(Family::Name(font.family)).letter_spacing(font.tracking);
        let spans = text.runs.iter().map(|run| {
            let bold = run.bold || font.bold;
            let italic = run.italic != font.italic;
            let attrs = base
                .clone()
                .weight(if bold { Weight::BOLD } else { Weight::NORMAL })
                .style(if italic { Style::Italic } else { Style::Normal });
            (&text.plain[run.range.clone()], attrs)
        });
        buffer.set_rich_text(spans, &base, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.fonts, false);

        let starts: Vec<usize> =
            std::iter::once(0).chain(text.plain.match_indices('\n').map(|(i, _)| i + 1)).collect();
        let mut glyphs = Vec::new();
        for run in buffer.layout_runs() {
            let start = starts.get(run.line_i).copied().unwrap_or(0);
            glyphs.extend(run.glyphs.iter().cloned().map(|mut glyph| {
                glyph.start += start;
                glyph.end += start;
                glyph.y = 0.0;
                glyph
            }));
        }
        glyphs
    }
}

/// Where lines go in a column.
struct Setting<'a> {
    width: f32,
    x: f32,
    reductions: &'a [f32],
}

impl From<&str> for Text {
    fn from(plain: &str) -> Self {
        let run = Run { range: 0..plain.len(), source: 0, bold: false, italic: false };
        Self { plain: plain.to_owned(), runs: vec![run] }
    }
}

/// Part of a text. Positions in the source are kept.
fn slice(text: &Text, range: Range<usize>) -> Text {
    let runs = text
        .runs
        .iter()
        .filter(|run| run.range.start < range.end && run.range.end > range.start)
        .map(|run| {
            let start = run.range.start.max(range.start);
            let end = run.range.end.min(range.end);
            Run {
                range: start - range.start..end - range.start,
                source: run.source + (start - run.range.start),
                ..*run
            }
        })
        .collect();
    Text { plain: text.plain[range].to_owned(), runs }
}

/// Every place where a line may end, in order.
fn break_points(text: &str, language: Option<&str>, hyphen: f32) -> Vec<(usize, Break)> {
    let mut points: Vec<(usize, Break)> = unicode_linebreak::linebreaks(text)
        .map(|(at, kind)| {
            let forced = kind == BreakOpportunity::Mandatory && at < text.len();
            (at, if forced { Break::Forced } else { Break::Allowed })
        })
        .collect();
    let language = language
        .and_then(|tag| <[u8; 2]>::try_from(tag.as_bytes().get(..2)?).ok())
        .and_then(hypher::Lang::from_iso);
    if let Some(language) = language {
        let mut start = 0;
        for word in text.split(|c: char| !c.is_alphabetic()) {
            let at = word.as_ptr() as usize - text.as_ptr() as usize;
            debug_assert!(at >= start);
            start = at;
            if word.chars().count() < MIN_HYPHENATED {
                continue;
            }
            let mut position = at;
            for syllable in hypher::hyphenate(word, language) {
                position += syllable.len();
                if position < at + word.len() {
                    points.push((position, Break::Hyphen(hyphen)));
                }
            }
        }
        points.sort_by_key(|(at, _)| *at);
        points.dedup_by_key(|(at, _)| *at);
    }
    points
}

/// Lets a word wider than the line break between any two letters.
fn add_emergency_breaks(points: &mut Vec<(usize, Break)>, glyphs: &[LayoutGlyph], width: f32) {
    let mut extra = Vec::new();
    let mut start = 0;
    for (end, _) in points.iter() {
        let inside = || glyphs.iter().filter(|g| g.start >= start && g.start < *end);
        if inside().map(|glyph| glyph.w).sum::<f32>() > width {
            extra.extend(inside().skip(1).map(|glyph| (glyph.start, Break::Allowed)));
        }
        start = *end;
    }
    if !extra.is_empty() {
        points.extend(extra);
        points.sort_by_key(|(at, _)| *at);
        points.dedup_by_key(|(at, _)| *at);
    }
}

/// Groups glyphs into unbreakable pieces.
fn pieces(
    text: &str,
    glyphs: &[LayoutGlyph],
    breaks: &[(usize, Break)],
) -> Vec<(Range<usize>, Piece)> {
    let mut pieces = Vec::with_capacity(breaks.len());
    let mut from = 0;
    for (end, after) in breaks {
        let to = from + glyphs[from..].iter().take_while(|glyph| glyph.start < *end).count();
        if to == from && *after != Break::Forced {
            continue;
        }
        let is_space = |glyph: &LayoutGlyph| {
            text[glyph.start..glyph.end].chars().all(|c| c == ' ' || c == '\n' || c == '\t')
        };
        let solid = from + glyphs[from..to].iter().rposition(|g| !is_space(g)).map_or(0, |i| i + 1);
        let sum = |range: Range<usize>| glyphs[range].iter().map(|glyph| glyph.w).sum::<f32>();
        let piece = Piece { width: sum(from..solid), space: sum(solid..to), after: *after };
        pieces.push((from..to, piece));
        from = to;
    }
    pieces
}

/// Puts the text in the optical middle of its line.
fn baseline(height: f32, size: f32) -> f32 {
    (height / 2.0 + size * 0.34).round()
}

fn space(height: f32) -> Line {
    Line { height, space_before: 0.0, glued: true, content: Content::Space }
}

/// Moves text to the right.
fn shifted(mut lines: Vec<Line>, by: f32) -> Vec<Line> {
    for line in &mut lines {
        if let Content::Text { glyphs, .. } = &mut line.content {
            glyphs.iter_mut().for_each(|glyph| glyph.shape.x += by);
        }
    }
    lines
}

/// A thin rule to put right after a line of text.
fn underline(line: &Line, leading: f32) -> Option<Line> {
    let Content::Text { glyphs, .. } = &line.content else { return None };
    let (first, last) = glyphs.first().zip(glyphs.last())?;
    let rect = Rect {
        x: first.shape.x,
        y: -leading * 0.12,
        width: last.shape.x + last.shape.w - first.shape.x,
        height: 0.6,
    };
    Some(Line { content: Content::Rule { rect }, ..space(0.0) })
}

fn glue(lines: &mut [Line]) {
    lines.iter_mut().for_each(|line| line.glued = true);
}

/// No page starts with the last line of a paragraph, or ends with its first.
fn keep_ends_together(lines: &mut [Line]) {
    let count = lines.len();
    if count > 1 {
        lines[1].glued = true;
        lines[count - 1].glued = true;
    }
}

fn placed(lines: Vec<Line>) -> Vec<Placed> {
    lines
        .into_iter()
        .map(|line| Placed { line: Arc::new(line), y: 0.0, block: None, origin: 0, entry: None })
        .collect()
}

fn entry(line: Line, index: usize) -> Placed {
    Placed { line: Arc::new(line), y: 0.0, block: None, origin: 0, entry: Some(index) }
}

fn pages(lines: Vec<Placed>, area: Rect) -> Vec<Page> {
    let pages = paginate(lines, area.height).into_iter();
    pages.map(|lines| Page { lines, width: area.width, height: 0.0 }).collect()
}

fn strips(lines: Vec<Placed>, width: f32, height: f32) -> Vec<Page> {
    let strips = cut(lines, height).into_iter();
    strips.map(|(lines, height)| Page { lines, width, height }).collect()
}

/// Turns the room above lines into lines.
fn spaced(lines: Vec<Placed>) -> Vec<Placed> {
    let mut all = Vec::with_capacity(lines.len() * 2);
    for line in lines {
        if line.line.space_before > 0.0 {
            all.extend(placed(vec![space(line.line.space_before)]));
        }
        all.push(line);
    }
    all
}

/// A page that is not text, as it is or `shift` to the right in a scrolling column.
fn alone(mut page: Page, scrolls: bool, shift: f32) -> Page {
    if !scrolls {
        return page;
    }
    for placed in &mut page.lines {
        let mut line = Line::clone(&placed.line);
        match &mut line.content {
            Content::Text { glyphs, .. } => {
                glyphs.iter_mut().for_each(|glyph| glyph.shape.x += shift);
            }
            Content::Rule { rect } | Content::Image { rect, .. } => rect.x += shift,
            Content::Space => {}
        }
        placed.line = Arc::new(line);
    }
    page.width += shift * 2.0;
    page.height = page.bottom() + 72.0;
    page
}

fn single_page(lines: Vec<Line>, area: Rect) -> Page {
    stacked(placed(lines), area)
}

/// Puts lines below each other on one page.
fn stacked(mut lines: Vec<Placed>, area: Rect) -> Page {
    let mut y = 0.0;
    for line in &mut lines {
        line.y = y;
        y += line.line.height;
    }
    Page { lines, width: area.width, height: 0.0 }
}
