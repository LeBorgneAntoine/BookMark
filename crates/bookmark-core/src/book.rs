use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    auto::AutoStory,
    cast::Cast,
    id::{BookId, ChapterId, ImageId},
    review::Remark,
};

/// Version of the on-disk book format. Bump it when a change needs a migration.
pub const SCHEMA_VERSION: u32 = 1;

/// Number of generated cover palettes the interface provides.
pub const COVER_PALETTES: u8 = 8;

const MAX_TITLE_CHARS: usize = 200;

/// How many ways to go on are offered to the author at once.
pub const DIRECTIONS: usize = 3;
// They have to fit on one page.
const MAX_DIRECTION_TITLE: usize = 60;
const MAX_DIRECTION_TEXT: usize = 180;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    pub schema_version: u32,
    pub id: BookId,
    #[serde(flatten)]
    pub details: BookDetails,
    pub cover: Cover,
    #[serde(default)]
    pub chapters: Vec<ChapterMeta>,
    #[serde(default)]
    pub images: Vec<ImageMeta>,
    /// The author decided that the story ends with its last chapter.
    #[serde(default)]
    pub finished: bool,
    /// Where the story could go. Read it with [`Book::directions`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossroads: Option<Crossroads>,
    /// What a second reader said. Read them with [`Book::open_remarks`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<Remark>,
    /// Whether and how the story goes on by itself. See [`Book::next_part`].
    #[serde(default, skip_serializing_if = "AutoStory::is_default")]
    pub auto: AutoStory,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What a book is made of. Decides how the opening of each chapter is labelled and how its
/// text is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Division {
    #[default]
    Chapter,
    Story,
    Poem,
    Scene,
    Letter,
    /// Of a diary.
    Entry,
}

impl Division {
    pub const ALL: [Self; 6] =
        [Self::Chapter, Self::Story, Self::Poem, Self::Scene, Self::Letter, Self::Entry];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chapter => "chapter",
            Self::Story => "story",
            Self::Poem => "poem",
            Self::Scene => "scene",
            Self::Letter => "letter",
            Self::Entry => "entry",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|division| division.as_str() == name)
    }
}

/// The part of a book its author edits directly.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BookDetails {
    pub title: String,
    pub author: String,
    pub genre: String,
    pub synopsis: String,
    /// Tone, point of view, tense: how the prose should sound.
    pub style_guide: String,
    /// BCP 47 tag of the language the story is written in.
    pub language: String,
    pub division: Division,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cover {
    pub image: Option<ImageId>,
    pub palette: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterMeta {
    pub id: ChapterId,
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub word_count: u32,
    /// Who is in it, once somebody has asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cast: Option<Cast>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub id: ChapterId,
    /// Markdown.
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageMeta {
    pub id: ImageId,
    pub media_type: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub model: String,
}

/// Something that could happen next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Direction {
    pub title: String,
    #[serde(default)]
    pub text: String,
}

/// The directions offered at the end of a chapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Crossroads {
    /// The chapter they follow, and how long it was.
    pub after: ChapterId,
    pub word_count: u32,
    pub directions: Vec<Direction>,
}

/// What the library needs to draw a book on the shelf.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookSummary {
    pub id: BookId,
    pub title: String,
    pub author: String,
    pub genre: String,
    pub cover: Cover,
    pub chapter_count: u32,
    pub word_count: u32,
    pub updated_at: Timestamp,
}

impl BookDetails {
    /// Trims every field and checks the invariants.
    pub fn normalized(mut self) -> Result<Self> {
        for field in [
            &mut self.title,
            &mut self.author,
            &mut self.genre,
            &mut self.synopsis,
            &mut self.style_guide,
            &mut self.language,
        ] {
            *field = field.trim().to_owned();
        }
        self.title = valid_title(&self.title)?;
        if self.language.is_empty() {
            self.language = "en".into();
        }
        Ok(self)
    }
}

impl Book {
    pub fn new(details: BookDetails, palette: u8) -> Result<Self> {
        let now = Timestamp::now();
        Ok(Self {
            schema_version: SCHEMA_VERSION,
            id: BookId::new(),
            details: details.normalized()?,
            cover: Cover { image: None, palette: palette % COVER_PALETTES },
            chapters: Vec::new(),
            images: Vec::new(),
            finished: false,
            crossroads: None,
            remarks: Vec::new(),
            auto: AutoStory::default(),
            created_at: now,
            updated_at: now,
        })
    }

    pub fn touch(&mut self) {
        self.updated_at = Timestamp::now();
    }

    pub fn chapter(&self, id: &ChapterId) -> Result<&ChapterMeta> {
        self.chapters.iter().find(|c| &c.id == id).ok_or(Error::NotFound { what: "chapter" })
    }

    pub fn chapter_mut(&mut self, id: &ChapterId) -> Result<&mut ChapterMeta> {
        self.chapters.iter_mut().find(|c| &c.id == id).ok_or(Error::NotFound { what: "chapter" })
    }

    pub fn image(&self, id: &ImageId) -> Result<&ImageMeta> {
        self.images.iter().find(|i| &i.id == id).ok_or(Error::NotFound { what: "image" })
    }

    /// Inserts a chapter at `position` (0-based), or at the end. A story that gets longer
    /// is not finished any more.
    pub fn insert_chapter(
        &mut self,
        title: &str,
        summary: &str,
        position: Option<usize>,
    ) -> Result<ChapterMeta> {
        let chapter = ChapterMeta {
            id: ChapterId::new(),
            title: valid_title(title)?,
            summary: summary.trim().to_owned(),
            word_count: 0,
            cast: None,
        };
        let at = position.unwrap_or(self.chapters.len()).min(self.chapters.len());
        self.finished &= at < self.chapters.len();
        self.chapters.insert(at, chapter.clone());
        Ok(chapter)
    }

    /// Chapters that belong in the printed book. A finished story ends with its last written
    /// chapter: those planned after it are kept, in case it goes on.
    pub fn printed_chapters(&self) -> &[ChapterMeta] {
        let written = self.chapters.iter().rposition(|chapter| chapter.word_count > 0);
        match written {
            Some(last) if self.finished => &self.chapters[..=last],
            _ => &self.chapters,
        }
    }

    /// The last chapter with a text.
    pub fn last_written(&self) -> Option<&ChapterMeta> {
        self.chapters.iter().rev().find(|chapter| chapter.word_count > 0)
    }

    /// Where the story could go from its last written chapter. Empty when nothing was
    /// offered, or when the story has moved on since: another chapter follows, or this one
    /// has grown or shrunk by more than a tenth.
    pub fn directions(&self) -> &[Direction] {
        match (&self.crossroads, self.last_written()) {
            (Some(crossroads), Some(last))
                if !self.finished
                    && crossroads.after == last.id
                    && crossroads.word_count.abs_diff(last.word_count)
                        <= crossroads.word_count / 10 =>
            {
                &crossroads.directions
            }
            _ => &[],
        }
    }

    /// Offers directions after the last written chapter, in place of those it had.
    pub fn offer(&mut self, directions: Vec<Direction>) -> Result<()> {
        let Some(last) = self.last_written() else {
            return Err(Error::Invalid("the book has no text to continue".into()));
        };
        let mut offered: Vec<Direction> = Vec::new();
        for direction in directions {
            let title = shortened(&direction.title, MAX_DIRECTION_TITLE);
            let text = shortened(&direction.text, MAX_DIRECTION_TEXT);
            if !title.is_empty() && offered.iter().all(|other| other.title != title) {
                offered.push(Direction { title, text });
            }
        }
        offered.truncate(DIRECTIONS);
        if offered.len() < DIRECTIONS {
            return Err(Error::Invalid(format!(
                "{DIRECTIONS} different directions are needed, each with a title"
            )));
        }
        self.crossroads = Some(Crossroads {
            after: last.id.clone(),
            word_count: last.word_count,
            directions: offered,
        });
        Ok(())
    }

    pub fn move_chapter(&mut self, id: &ChapterId, position: usize) -> Result<()> {
        let from = self
            .chapters
            .iter()
            .position(|c| &c.id == id)
            .ok_or(Error::NotFound { what: "chapter" })?;
        let chapter = self.chapters.remove(from);
        self.chapters.insert(position.min(self.chapters.len()), chapter);
        Ok(())
    }

    pub fn summary(&self) -> BookSummary {
        BookSummary {
            id: self.id.clone(),
            title: self.details.title.clone(),
            author: self.details.author.clone(),
            genre: self.details.genre.clone(),
            cover: self.cover.clone(),
            chapter_count: self.chapters.len() as u32,
            word_count: self.chapters.iter().map(|c| c.word_count).sum(),
            updated_at: self.updated_at,
        }
    }
}

pub fn valid_title(title: &str) -> Result<String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        return Err(Error::Invalid("a title is required".into()));
    }
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(Error::Invalid("the title is too long".into()));
    }
    Ok(title)
}

/// The text on one line, cut between two words when it is longer than `limit` characters.
pub(crate) fn shortened(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut length = 0;
    for word in text.split_whitespace() {
        // Room for a space before the word and an ellipsis after it.
        length += word.chars().count() + 1;
        if length > limit {
            let kept = out.trim_end_matches(|c: char| !c.is_alphanumeric());
            return format!("{kept}…");
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// Counts words in Markdown, ignoring image lines and bare punctuation.
pub fn count_words(markdown: &str) -> u32 {
    markdown
        .lines()
        .filter(|line| !line.trim_start().starts_with("!["))
        .flat_map(str::split_whitespace)
        .filter(|word| word.chars().any(char::is_alphanumeric))
        .count() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Book {
        Book::new(BookDetails { title: "  The   Lighthouse ".into(), ..Default::default() }, 9)
            .unwrap()
    }

    #[test]
    fn a_finished_story_goes_on_with_a_new_last_chapter_only() {
        let mut book = book();
        book.insert_chapter("One", "", None).unwrap();
        book.finished = true;
        book.insert_chapter("Before", "", Some(0)).unwrap();
        assert!(book.finished);
        book.insert_chapter("After", "", None).unwrap();
        assert!(!book.finished);
    }

    fn directions(titles: &[&str]) -> Vec<Direction> {
        let direction = |title: &&str| Direction { title: title.to_string(), text: "Why.".into() };
        titles.iter().map(direction).collect()
    }

    #[test]
    fn directions_are_offered_until_the_story_moves_on() {
        let mut book = book();
        let three = || directions(&["Run", "Stay", "Ask"]);
        book.insert_chapter("One", "", None).unwrap();
        assert!(book.offer(three()).is_err(), "nothing to continue");
        book.chapters[0].word_count = 1000;
        // A chapter that is only planned does not count.
        book.insert_chapter("Two", "", None).unwrap();
        book.offer(three()).unwrap();
        assert_eq!(book.directions().len(), 3);

        book.chapters[0].word_count = 1080;
        assert_eq!(book.directions().len(), 3, "a correction");
        book.chapters[0].word_count = 1200;
        assert!(book.directions().is_empty(), "a new passage");
        book.chapters[0].word_count = 1000;
        book.finished = true;
        assert!(book.directions().is_empty(), "the end");
        book.finished = false;
        book.chapters[1].word_count = 900;
        assert!(book.directions().is_empty(), "another chapter");
    }

    #[test]
    fn directions_are_three_different_ones_that_fit() {
        let mut book = book();
        book.insert_chapter("One", "", None).unwrap();
        book.chapters[0].word_count = 100;
        assert!(book.offer(directions(&["Run", "Run", " Run ", "Stay"])).is_err());
        assert!(book.offer(directions(&["Run", "", "Stay"])).is_err());
        let mut four = directions(&["Run", "Stay", "Ask", "Wait"]);
        four[0].text = "She  opens\nthe door, ".repeat(20);
        book.offer(four).unwrap();
        let offered = book.directions();
        assert_eq!(offered.len(), DIRECTIONS);
        assert!(offered[0].text.starts_with("She opens the door, She"));
        assert!(offered[0].text.ends_with("…") && offered[0].text.chars().count() <= 180);
    }

    #[test]
    fn a_finished_story_is_printed_without_the_chapters_planned_after_its_end() {
        let mut book = book();
        for title in ["One", "Two", "Three"] {
            book.insert_chapter(title, "", None).unwrap();
        }
        book.finished = true;
        assert_eq!(book.printed_chapters().len(), 3, "nothing is written");
        book.chapters[1].word_count = 40;
        assert_eq!(book.printed_chapters().len(), 2);
        book.finished = false;
        assert_eq!(book.printed_chapters().len(), 3);
    }

    #[test]
    fn new_book_is_normalized() {
        let book = book();
        assert_eq!(book.details.title, "The Lighthouse");
        assert_eq!(book.details.language, "en");
        assert_eq!(book.cover.palette, 1);
    }

    #[test]
    fn divisions_have_the_same_name_everywhere() {
        for division in Division::ALL {
            assert_eq!(Division::from_name(division.as_str()), Some(division));
            assert_eq!(serde_json::to_value(division).unwrap(), division.as_str());
        }
        // Books saved before divisions existed are made of chapters.
        let details: BookDetails = serde_json::from_str(r#"{"title":"Salt"}"#).unwrap();
        assert_eq!(details.division, Division::Chapter);
    }

    #[test]
    fn titles_are_validated() {
        assert!(valid_title("   ").is_err());
        assert!(valid_title(&"x".repeat(201)).is_err());
    }

    #[test]
    fn chapters_can_be_inserted_and_moved() {
        let mut book = book();
        let one = book.insert_chapter("One", "", None).unwrap();
        book.insert_chapter("Two", "", None).unwrap();
        book.insert_chapter("Zero", "", Some(0)).unwrap();
        book.move_chapter(&one.id, 99).unwrap();
        let titles: Vec<_> = book.chapters.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Zero", "Two", "One"]);
    }

    #[test]
    fn counts_words_without_markup() {
        assert_eq!(
            count_words("# A title\n\nIt was *dark* — very dark.\n\n***\n\n![a b c](image:x)"),
            7
        );
    }
}
