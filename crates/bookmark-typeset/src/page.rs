use std::{ops::Range, sync::Arc};

use cosmic_text::LayoutGlyph;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A glyph in its final place on a line.
#[derive(Debug, Clone)]
pub(crate) struct Glyph {
    pub shape: LayoutGlyph,
    /// Position in the block's source.
    pub source: Range<usize>,
}

#[derive(Debug, Clone)]
pub(crate) enum Content {
    /// `text` is what the ranges of the shapes refer to.
    Text {
        glyphs: Vec<Glyph>,
        baseline: f32,
        text: Arc<str>,
    },
    Image {
        id: String,
        rect: Rect,
    },
    Rule {
        rect: Rect,
    },
    Space,
}

/// One line of a block, before it is given a page.
#[derive(Debug, Clone)]
pub(crate) struct Line {
    pub height: f32,
    /// Extra room above, dropped at the top of a page.
    pub space_before: f32,
    /// This line may not be separated from the one before it.
    pub glued: bool,
    pub content: Content,
}

#[derive(Debug, Clone)]
pub(crate) struct Placed {
    pub line: Arc<Line>,
    pub y: f32,
    /// Block of the chapter, for lines that come from the manuscript.
    pub block: Option<usize>,
    /// Where that block starts in the source.
    pub origin: usize,
    /// Entry of the table of contents.
    pub entry: Option<usize>,
}

/// A page of a chapter. Coordinates start at the top left of the text area.
#[derive(Debug, Clone, Default)]
pub struct Page {
    pub(crate) lines: Vec<Placed>,
    /// Width of the text area.
    pub(crate) width: f32,
    /// Height of a strip of scrolling text. Pages of a book are all the same: 0.
    pub(crate) height: f32,
}

impl Page {
    pub fn height(&self) -> f32 {
        self.height
    }

    /// Whether this is the same text on the same lines, only larger or smaller.
    pub fn is_set_like(&self, other: &Self) -> bool {
        let ratio = self.width / other.width.max(1.0);
        let same = |(a, b): (&Placed, &Placed)| {
            let words = |placed: &Placed| match &placed.line.content {
                Content::Text { glyphs, .. } => {
                    glyphs.first().zip(glyphs.last()).map(|(a, b)| (a.source.start, b.source.end))
                }
                _ => None,
            };
            words(a) == words(b) && (a.y - b.y * ratio).abs() < 1.5
        };
        self.lines.len() == other.lines.len() && self.lines.iter().zip(&other.lines).all(same)
    }

    /// Lines of the manuscript, with the part of it each one shows.
    fn written(&self) -> impl DoubleEndedIterator<Item = (&Placed, Range<usize>)> {
        self.lines.iter().filter(|placed| placed.block.is_some()).filter_map(|placed| {
            let Content::Text { glyphs, .. } = &placed.line.content else { return None };
            let (first, last) = (glyphs.first()?, glyphs.last()?);
            let range = placed.origin + first.source.start..placed.origin + last.source.end;
            Some((placed, range))
        })
    }

    /// The part of the manuscript printed between two heights.
    pub fn text_between(&self, top: f32, bottom: f32) -> Option<Range<usize>> {
        let mut seen = self.written().filter(|(placed, _)| {
            placed.y + placed.line.height * 0.6 > top
                && placed.y + placed.line.height * 0.4 < bottom
        });
        let (_, first) = seen.next()?;
        let end = seen.next_back().map_or(first.end, |(_, last)| last.end);
        Some(first.start..end.max(first.end))
    }

    /// The part of the manuscript on this page.
    pub fn text(&self) -> Option<Range<usize>> {
        self.text_between(f32::MIN, f32::MAX)
    }

    /// How far down the line that shows a position is.
    pub fn height_of(&self, position: usize) -> Option<f32> {
        let before = self.written().take_while(|(_, range)| range.start <= position);
        before.last().map(|(placed, _)| placed.y)
    }

    /// Position in the manuscript closest to a point.
    pub fn position_at(&self, x: f32, y: f32) -> Option<usize> {
        let texts =
            self.lines.iter().filter(|line| line.block.is_some()).filter_map(
                |placed| match &placed.line.content {
                    Content::Text { glyphs, .. } if !glyphs.is_empty() => Some((placed, glyphs)),
                    _ => None,
                },
            );
        let distance =
            |placed: &Placed| (placed.y - y).max(y - placed.y - placed.line.height).max(0.0);
        let (placed, glyphs) =
            texts.min_by(|(a, _), (b, _)| distance(a).total_cmp(&distance(b)))?;
        let after = glyphs.iter().find(|g| x < g.shape.x + g.shape.w / 2.0);
        let position = match after {
            Some(glyph) => glyph.source.start,
            None => glyphs.last()?.source.end,
        };
        Some(placed.origin + position)
    }

    /// Areas covered by a range of the manuscript.
    pub fn areas(&self, range: &Range<usize>) -> Vec<Rect> {
        self.lines
            .iter()
            .filter(|placed| placed.block.is_some())
            .filter_map(|placed| {
                let Content::Text { glyphs, .. } = &placed.line.content else { return None };
                let mut covered = glyphs.iter().filter(|g| {
                    let (start, end) =
                        (placed.origin + g.source.start, placed.origin + g.source.end);
                    start < range.end && end > range.start
                });
                let first = covered.next()?;
                let last = covered.next_back().unwrap_or(first);
                Some(Rect {
                    x: first.shape.x,
                    y: placed.y,
                    width: last.shape.x + last.shape.w - first.shape.x,
                    height: placed.line.height,
                })
            })
            .collect()
    }

    /// Block under a point, by index in the parsed chapter.
    pub fn block_at(&self, y: f32) -> Option<usize> {
        self.lines
            .iter()
            .find(|placed| (placed.y..placed.y + placed.line.height).contains(&y))
            .and_then(|placed| placed.block)
    }

    /// Where the text stops.
    pub fn bottom(&self) -> f32 {
        let printed = |placed: &&Placed| !matches!(placed.line.content, Content::Space);
        let last = self.lines.iter().rfind(printed);
        last.map_or(0.0, |placed| placed.y + placed.line.height)
    }

    /// The part of the page a block takes.
    pub fn block_area(&self, block: usize) -> Option<Rect> {
        let mut lines = self.lines.iter().filter(|placed| placed.block == Some(block));
        let first = lines.next()?;
        let last = lines.next_back().unwrap_or(first);
        let height = last.y + last.line.height - first.y;
        Some(Rect { x: 0.0, y: first.y, width: self.width, height })
    }

    /// Entry of the table of contents under a point.
    pub fn entry_at(&self, y: f32) -> Option<usize> {
        self.lines
            .iter()
            .find(|placed| (placed.y..placed.y + placed.line.height).contains(&y))
            .and_then(|placed| placed.entry)
    }

    /// What is printed for an entry, with its frame.
    pub fn entry_area(&self, entry: usize) -> Option<Rect> {
        let printed = self.lines.iter().filter(|placed| placed.entry == Some(entry));
        let areas = printed.filter_map(|placed| match &placed.line.content {
            Content::Text { glyphs, .. } => {
                let (first, last) = (glyphs.first()?, glyphs.last()?);
                Some(Rect {
                    x: first.shape.x,
                    y: placed.y,
                    width: last.shape.x + last.shape.w - first.shape.x,
                    height: placed.line.height,
                })
            }
            Content::Rule { rect } => Some(Rect { y: placed.y + rect.y, ..*rect }),
            _ => None,
        });
        areas.reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect {
                x,
                y,
                width: (a.x + a.width).max(b.x + b.width) - x,
                height: (a.y + a.height).max(b.y + b.height) - y,
            }
        })
    }

    /// Whether drawing `other` would give the same image. Only recognises lines that come
    /// from the typesetter's cache, so it can answer no for equal pages.
    pub fn is_same(&self, other: &Self) -> bool {
        self.height == other.height
            && self.lines.len() == other.lines.len()
            && self
                .lines
                .iter()
                .zip(&other.lines)
                .all(|(a, b)| a.y == b.y && Arc::ptr_eq(&a.line, &b.line))
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}
