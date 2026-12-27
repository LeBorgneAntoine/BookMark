//! The pages of a whole book, in order.
//!
//! Pages come in pairs: `2 * spread` is on the left and `2 * spread + 1` on the right. The
//! closed book is spread −1.

use std::{cell::RefCell, collections::HashMap, ops::Range, sync::Arc};

use bookmark_core::{
    Library,
    book::{Book, Division},
    id::{BookId, ChapterId, ImageId},
};
use bookmark_typeset::{
    Block, Entry, Format, Images, Opening, Page, PageStyle, RgbaImage, Typesetter,
};
use gpui::SharedString;

use super::closing::{Choice, Closing};
use crate::{i18n::supported, tr};

/// The spread of a closed book.
pub const CLOSED: i32 = -1;
/// Pictures are kept at most this large, enough for a full page on a dense screen.
const MAX_PICTURE: u32 = 1600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The inside of the cover.
    Endpaper,
    Title,
    Contents,
    Message,
    Chapter(usize),
    /// After the last chapter: what to do next.
    Closing,
    Blank,
}

#[derive(Debug, Clone)]
pub struct Face {
    pub kind: Kind,
    pub page: Option<Arc<Page>>,
    pub folio: Option<String>,
}

impl Face {
    fn new(kind: Kind, page: Page) -> Self {
        Self { kind, page: Some(Arc::new(page)), folio: None }
    }

    fn empty(kind: Kind) -> Self {
        Self { kind, page: None, folio: None }
    }

    /// Whether both would be drawn the same.
    pub fn is_same(&self, other: &Self) -> bool {
        self.folio == other.folio
            && (self.kind == Kind::Endpaper) == (other.kind == Kind::Endpaper)
            && match (&self.page, &other.page) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.is_same(b),
                (None, None) => true,
                _ => false,
            }
    }
}

#[derive(Debug)]
pub struct ChapterLayout {
    pub id: ChapterId,
    pub source: Arc<str>,
    pub blocks: Vec<Block>,
    pages: Vec<Arc<Page>>,
}

/// What a book is made of.
pub struct Manuscript {
    pub title: String,
    pub author: String,
    pub genre: String,
    pub chapters: Vec<ManuscriptChapter>,
    /// Shown in place of chapters while there are none.
    pub invitation: String,
    pub contents_heading: String,
    /// The page after the last one.
    pub closing: Option<Closing>,
}

impl Manuscript {
    /// `content` gives the text of a printed chapter, by position.
    pub fn of(book: &Book, closing: Option<Closing>, content: impl Fn(usize) -> Arc<str>) -> Self {
        let details = &book.details;
        let language = supported(&details.language);
        let chapters = book.printed_chapters().iter().enumerate();
        Self {
            closing,
            title: details.title.clone(),
            author: details.author.clone(),
            genre: details.genre.clone(),
            chapters: chapters
                .map(|(index, chapter)| ManuscriptChapter {
                    id: chapter.id.clone(),
                    label: opening_label(details.division, language, index + 1),
                    title: chapter.title.clone(),
                    content: content(index),
                })
                .collect(),
            invitation: tr!("page.invitation").into(),
            contents_heading: tr!("page.contents", locale = language).into(),
        }
    }
}

/// "Chapter 3", in the language of the book. Empty for what only has a title.
fn opening_label(division: Division, language: &str, number: usize) -> String {
    match division {
        Division::Chapter => tr!("page.chapter", locale = language, number = number).into(),
        Division::Scene => tr!("page.scene", locale = language, number = number).into(),
        Division::Letter => tr!("page.letter", locale = language, number = number).into(),
        Division::Story | Division::Poem | Division::Entry => String::new(),
    }
}

pub struct ManuscriptChapter {
    pub id: ChapterId,
    /// "Chapter 1", in the language of the book.
    pub label: String,
    pub title: String,
    pub content: Arc<str>,
}

#[derive(Debug, Clone, Default)]
pub struct BookLayout {
    pub faces: Vec<Face>,
    pub chapters: Vec<Arc<ChapterLayout>>,
    /// Page on which each chapter starts.
    starts: Vec<usize>,
    /// What the closing page offers, in the order of its entries.
    pub choices: Vec<(Choice, SharedString)>,
    pub style: PageStyle,
}

impl BookLayout {
    /// Number of the last spread.
    pub fn last_spread(&self) -> i32 {
        self.faces.len().div_ceil(2) as i32 - 1
    }

    pub fn clamp(&self, spread: i32) -> i32 {
        spread.clamp(CLOSED, self.last_spread().max(CLOSED))
    }

    pub fn first_page(&self, chapter: usize) -> Option<usize> {
        self.starts.get(chapter).copied()
    }

    pub fn last_page(&self, chapter: usize) -> Option<usize> {
        Some(self.first_page(chapter)? + self.chapters.get(chapter)?.pages.len() - 1)
    }

    /// The chapter being read when `spread` is open: the last one that starts on it or
    /// before it.
    pub fn chapter_at(&self, spread: i32) -> Option<usize> {
        let right = usize::try_from(spread).ok()? * 2 + 1;
        self.starts.iter().rposition(|start| *start <= right)
    }

    /// Pages between what is on screen and the end of a chapter.
    pub fn pages_after(&self, spread: i32, chapter: usize) -> usize {
        let seen = usize::try_from(spread).map_or(0, |spread| spread * 2 + 1);
        self.last_page(chapter).map_or(0, |last| last.saturating_sub(seen))
    }

    /// Where the text on `spread` is in a newer layout of the same book, when it moved
    /// because pages were added or removed before it.
    pub fn follow(&self, spread: i32, newer: &Self) -> i32 {
        let Some(left) = usize::try_from(spread).ok().map(|spread| spread * 2) else {
            return spread;
        };
        let found = [left, left + 1].into_iter().find_map(|page| {
            let index = self.starts.iter().rposition(|start| *start <= page)?;
            Some((page - self.starts[index], &self.chapters[index].id))
        });
        let moved = found.and_then(|(offset, chapter)| {
            Some(spread_of(newer.first_page(newer.index_of(chapter)?)? + offset))
        });
        moved.unwrap_or(spread)
    }

    /// The page on which a position of a chapter is printed.
    pub fn page_showing(&self, chapter: usize, at: usize) -> Option<usize> {
        let (first, last) = (self.first_page(chapter)?, self.last_page(chapter)?);
        let shows = |page: &usize| {
            let text = self.faces[*page].page.as_ref().and_then(|page| page.text());
            text.is_some_and(|text| text.start <= at)
        };
        Some((first..=last).rev().find(shows).unwrap_or(first))
    }

    /// The first words of a chapter printed on these pages.
    pub fn words_on(&self, pages: [usize; 2]) -> Option<(usize, usize)> {
        pages.into_iter().find_map(|page| {
            let face = self.faces.get(page)?;
            let Kind::Chapter(chapter) = face.kind else { return None };
            let text = face.page.as_ref().and_then(|page| page.text());
            Some((chapter, text.map_or(0, |text| text.start)))
        })
    }

    pub fn index_of(&self, chapter: &ChapterId) -> Option<usize> {
        self.chapters.iter().position(|layout| &layout.id == chapter)
    }
}

pub fn spread_of(page: usize) -> i32 {
    (page / 2) as i32
}

/// Lays out one book, again and again as it changes. Keeps chapters that did not change.
pub struct Composer {
    pictures: Pictures,
    chapters: HashMap<ChapterId, (String, Arc<ChapterLayout>)>,
    style: PageStyle,
}

impl Composer {
    pub fn new(library: Arc<Library>, book: BookId) -> Self {
        Self {
            pictures: Pictures { library, book, loaded: RefCell::default() },
            chapters: HashMap::new(),
            style: PageStyle::default(),
        }
    }

    pub fn images(&self) -> &dyn Images {
        &self.pictures
    }

    pub fn compose(
        &mut self,
        typesetter: &mut Typesetter,
        book: &Manuscript,
        style: &PageStyle,
    ) -> BookLayout {
        if self.style != *style {
            self.chapters.clear();
            self.style = style.clone();
        }
        // A text that scrolls has neither covers, nor numbers, nor two sides.
        let paged = !style.is_scroll();
        let title = typesetter.title_page(style, &book.title, &book.author, &book.genre);
        let mut faces = Vec::new();
        if paged {
            // Nothing is seen of the cover around pages that fill the screen.
            let whole = matches!(style.format, Format::Sheet { .. });
            faces.push(Face::empty(if whole { Kind::Blank } else { Kind::Endpaper }));
        }
        faces.push(Face::new(Kind::Title, title));
        let mut chapters = Vec::with_capacity(book.chapters.len());
        let mut kept = HashMap::with_capacity(book.chapters.len());
        for chapter in &book.chapters {
            let heading = format!("{}\n{}", chapter.label, chapter.title);
            let layout = match self.chapters.remove(&chapter.id) {
                Some((before, layout)) if before == heading && layout.source == chapter.content => {
                    layout
                }
                _ => {
                    let opening = Opening { label: &chapter.label, title: &chapter.title };
                    let (blocks, pages) =
                        typesetter.chapter(style, &opening, &chapter.content, &self.pictures);
                    Arc::new(ChapterLayout {
                        id: chapter.id.clone(),
                        source: chapter.content.clone(),
                        blocks,
                        pages: pages.into_iter().map(Arc::new).collect(),
                    })
                }
            };
            kept.insert(chapter.id.clone(), (heading, layout.clone()));
            chapters.push(layout);
        }
        self.chapters = kept;

        if chapters.is_empty() {
            let page = typesetter.message_page(style, &book.invitation);
            faces.push(Face::new(Kind::Message, page));
        } else {
            // Folios count from the first page of the first chapter.
            let mut folio = 1;
            let mut entries = Vec::with_capacity(chapters.len());
            for (chapter, layout) in book.chapters.iter().zip(&chapters) {
                let page = if paged { folio.to_string() } else { String::new() };
                entries.push(Entry { title: chapter.title.clone(), page });
                folio += layout.pages.len();
            }
            let contents = typesetter.contents(style, &book.contents_heading, &entries);
            faces.extend(contents.into_iter().map(|page| Face::new(Kind::Contents, page)));
            // The text begins on a right page, as in any book. It also keeps its side when
            // the contents get longer.
            if paged && faces.len().is_multiple_of(2) {
                faces.push(Face::empty(Kind::Blank));
            }
        }
        let mut starts = Vec::with_capacity(chapters.len());
        let mut folio = 1;
        for (index, layout) in chapters.iter().enumerate() {
            starts.push(faces.len());
            for page in &layout.pages {
                faces.push(Face {
                    kind: Kind::Chapter(index),
                    page: Some(page.clone()),
                    folio: paged.then(|| folio.to_string()),
                });
                folio += 1;
            }
        }
        let closing = book.closing.as_ref().filter(|_| !chapters.is_empty());
        if let Some(closing) = closing {
            faces.push(Face::new(Kind::Closing, closing.page(typesetter, style)));
        }
        if paged && !faces.len().is_multiple_of(2) {
            faces.push(Face::empty(Kind::Blank));
        }
        let choices = closing.map(Closing::choices).unwrap_or_default();
        BookLayout { faces, chapters, starts, choices, style: style.clone() }
    }
}

struct Pictures {
    library: Arc<Library>,
    book: BookId,
    loaded: RefCell<HashMap<String, Option<Arc<RgbaImage>>>>,
}

impl Images for Pictures {
    fn get(&self, id: &str) -> Option<Arc<RgbaImage>> {
        self.loaded
            .borrow_mut()
            .entry(id.to_owned())
            .or_insert_with(|| {
                let id: ImageId = id.parse().ok()?;
                let (_, bytes) = self.library.image(&self.book, &id).ok()?;
                let image = image::load_from_memory(&bytes)
                    .inspect_err(|error| tracing::warn!(%error, "a picture could not be read"))
                    .ok()?;
                let image = if image.width().max(image.height()) > MAX_PICTURE {
                    image.thumbnail(MAX_PICTURE, MAX_PICTURE)
                } else {
                    image
                };
                Some(Arc::new(image.to_rgba8()))
            })
            .clone()
    }
}

/// Replaces a range of a chapter with what the author typed. An empty text removes the
/// paragraph, and one typed after the end becomes a new paragraph.
pub fn splice(source: &str, range: &Range<usize>, text: &str) -> String {
    let text = text.trim();
    let before = source[..range.start].trim_end();
    let after = source[range.end..].trim_start();
    [before, text, after]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use bookmark_core::book::BookDetails;
    use bookmark_storage::FileBookStore;

    use super::*;

    fn composer() -> (tempfile::TempDir, Composer) {
        let folder = tempfile::tempdir().unwrap();
        let store = FileBookStore::new(folder.path()).unwrap();
        let library = Arc::new(Library::new(Arc::new(store)));
        let details = BookDetails { title: "Salt".into(), ..Default::default() };
        let book = library.create_book(details).unwrap();
        (folder, Composer::new(library, book.id))
    }

    fn manuscript(chapters: &[&str]) -> Manuscript {
        Manuscript {
            title: "Salt".into(),
            author: "Ada".into(),
            genre: String::new(),
            chapters: chapters
                .iter()
                .enumerate()
                .map(|(index, content)| ManuscriptChapter {
                    id: ChapterId::new(),
                    label: format!("Chapter {}", index + 1),
                    title: "Tide".into(),
                    content: (*content).into(),
                })
                .collect(),
            invitation: "It starts here.".into(),
            contents_heading: "Contents".into(),
            closing: None,
        }
    }

    #[test]
    fn a_new_book_has_a_title_page_and_an_invitation() {
        let (_folder, mut composer) = composer();
        let layout =
            composer.compose(&mut Typesetter::new(), &manuscript(&[]), &PageStyle::default());
        let kinds: Vec<_> = layout.faces.iter().map(|face| face.kind).collect();
        assert_eq!(kinds, [Kind::Endpaper, Kind::Title, Kind::Message, Kind::Blank]);
        assert_eq!((layout.last_spread(), layout.chapter_at(1)), (1, None));
        assert_eq!((layout.clamp(-5), layout.clamp(9)), (CLOSED, 1));
    }

    #[test]
    fn chapters_follow_each_other_and_can_be_found() {
        let (_folder, mut composer) = composer();
        let long = "The sea was grey and the lamp was out. ".repeat(160);
        let book = manuscript(&[&long, "Short."]);
        let layout = composer.compose(&mut Typesetter::new(), &book, &PageStyle::default());
        assert!(layout.faces.len().is_multiple_of(2));
        assert_eq!(layout.first_page(0), Some(3));
        let second = layout.first_page(1).unwrap();
        assert_eq!(layout.last_page(0), Some(second - 1));
        assert_eq!(layout.faces[3].folio.as_deref(), Some("1"));
        assert_eq!(layout.chapter_at(CLOSED), None);
        assert_eq!(layout.chapter_at(spread_of(3)), Some(0));
        assert_eq!(layout.chapter_at(layout.last_spread()), Some(1));
        assert_eq!(layout.index_of(&book.chapters[1].id), Some(1));
    }

    #[test]
    fn the_reader_keeps_their_page_when_the_book_grows() {
        let (_folder, mut composer) = composer();
        let mut typesetter = Typesetter::new();
        let long = "The sea was grey and the lamp was out. ".repeat(160);
        let mut book = manuscript(&[&long, "Short."]);
        let before = composer.compose(&mut typesetter, &book, &PageStyle::default());
        let second = before.first_page(1).unwrap();
        assert_eq!(before.pages_after(spread_of(second), 1), 0);
        assert_eq!(before.pages_after(CLOSED, 1), second);
        // So many chapters that the contents take more pages.
        book.chapters.extend(manuscript(&["More."; 60]).chapters);
        let after = composer.compose(&mut typesetter, &book, &PageStyle::default());
        assert!(after.first_page(0) > before.first_page(0));
        for page in [before.first_page(0).unwrap(), second] {
            let spread = spread_of(page);
            let moved = before.follow(spread, &after);
            for side in 0..2 {
                let at = |layout: &BookLayout, spread: i32| {
                    layout.faces[spread as usize * 2 + side].clone()
                };
                let face = at(&before, spread);
                if matches!(face.kind, Kind::Chapter(_)) {
                    assert!(face.is_same(&at(&after, moved)), "page {page}, side {side}");
                }
            }
        }
        assert_eq!(before.follow(CLOSED, &after), CLOSED);
        assert_eq!(before.follow(0, &after), 0);
    }

    #[test]
    fn the_closing_page_follows_the_last_chapter() {
        let (_folder, mut composer) = composer();
        let mut book = manuscript(&["One.", "Two."]);
        book.closing = Some(Closing::Choices {
            heading: "What next?".into(),
            note: "".into(),
            framed: vec![(Choice::Continue, "Go on".into(), "More".into())],
            asides: vec![(Choice::Finish, "Done".into())],
        });
        let layout = composer.compose(&mut Typesetter::new(), &book, &PageStyle::default());
        let closing = layout.last_page(1).unwrap() + 1;
        assert_eq!(
            (layout.faces[closing].kind, &layout.faces[closing].folio),
            (Kind::Closing, &None)
        );
        assert_eq!(spread_of(closing), layout.last_spread());
        assert!(layout.faces.len().is_multiple_of(2));
        // Every choice can be found on the page.
        let page = layout.faces[closing].page.as_ref().unwrap();
        assert!((0..layout.choices.len()).all(|entry| page.entry_area(entry).is_some()));
    }

    #[test]
    fn untouched_chapters_are_not_laid_out_again() {
        let (_folder, mut composer) = composer();
        let mut typesetter = Typesetter::new();
        let mut book = manuscript(&["One.", "Two."]);
        let before = composer.compose(&mut typesetter, &book, &PageStyle::default());
        book.chapters[1].content = "Two, and more.".into();
        let after = composer.compose(&mut typesetter, &book, &PageStyle::default());
        assert!(Arc::ptr_eq(&before.chapters[0], &after.chapters[0]));
        assert!(!Arc::ptr_eq(&before.chapters[1], &after.chapters[1]));
        assert!(before.faces[3].is_same(&after.faces[3]));
        assert!(!before.faces[4].is_same(&after.faces[4]));
    }

    #[test]
    fn paragraphs_are_replaced_removed_and_added() {
        let source = "One.\n\nTwo.\n\nThree.";
        assert_eq!(splice(source, &(6..10), "Deux."), "One.\n\nDeux.\n\nThree.");
        assert_eq!(splice(source, &(6..10), "  "), "One.\n\nThree.");
        assert_eq!(
            splice(source, &(source.len()..source.len()), "Four."),
            format!("{source}\n\nFour.")
        );
        assert_eq!(splice("", &(0..0), "First."), "First.");
    }
}
