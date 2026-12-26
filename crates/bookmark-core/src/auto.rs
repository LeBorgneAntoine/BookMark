//! A story that is written part by part, a few pages ahead of its reader.
//!
//! What a part does to its chapter is decided here rather than by the model: small models
//! lose count of how long a chapter is and never close it.

use serde::{Deserialize, Serialize};

use crate::{
    book::{Book, Division},
    id::ChapterId,
};

/// Words asked for in one part: two or three pages.
pub const PART_WORDS: u32 = 400;

/// How many parts bring a story to its end.
pub const ENDING_PARTS: u32 = 3;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoStory {
    pub on: bool,
    /// The chapter it is in the middle of. A chapter it did not begin is never continued.
    pub chapter: Option<ChapterId>,
    /// What the writer has in mind for the next parts. Never shown: it gives the story away.
    pub notes: String,
    /// What the author would like to happen, until a part has made use of it.
    pub wishes: Vec<String>,
    /// Parts left to write, once the author asked for the end.
    pub ending: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// After the last words of a chapter.
    Middle(ChapterId),
    /// In a chapter that was planned and has no text yet.
    Planned(ChapterId),
    /// In a chapter to create after the last one.
    New,
}

/// What the next part has to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextPart {
    pub place: Place,
    /// Whether the chapter ends with it.
    pub closes: bool,
    /// Parts left before the end of the story, this one included, once it is asked for.
    pub ending: Option<u32>,
}

/// A part on its way into the book.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WrittenPart {
    pub text: String,
    /// What happened in the chapter so far. Empty to keep the summary it has.
    pub summary: String,
    /// Empty to keep the notes there are.
    pub notes: String,
    /// How many wishes, the oldest first, the writer knew about.
    pub wishes: usize,
}

/// Words after which a chapter should close. Zero when each part stands on its own.
fn chapter_words(division: Division) -> u32 {
    match division {
        Division::Chapter | Division::Story => 1_600,
        Division::Scene => 900,
        Division::Letter | Division::Entry => 700,
        Division::Poem => 0,
    }
}

impl AutoStory {
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Book {
    pub fn next_part(&self) -> NextPart {
        let last = self.chapters.iter().rposition(|chapter| chapter.word_count > 0);
        let middle = last
            .map(|index| &self.chapters[index])
            .filter(|chapter| self.auto.chapter.as_ref() == Some(&chapter.id));
        let planned = self.chapters.get(last.map_or(0, |index| index + 1));
        let place = match (middle, planned) {
            (Some(chapter), _) => Place::Middle(chapter.id.clone()),
            (None, Some(chapter)) => Place::Planned(chapter.id.clone()),
            (None, None) => Place::New,
        };
        let words = middle.map_or(0, |chapter| chapter.word_count);
        let ending = self.auto.ending.map(|parts| parts.max(1));
        // Closes with this part if another one would make it much too long.
        let closes = words + PART_WORDS * 3 / 2 > chapter_words(self.details.division);
        NextPart { place, closes: closes || ending == Some(1), ending }
    }

    /// Moves on after `part` was added to `chapter`. `complete` is false when the writer was
    /// interrupted: what it was asked for is still to be done.
    pub(crate) fn advance(&mut self, chapter: &ChapterId, part: &WrittenPart, complete: bool) {
        let next = self.next_part();
        if !complete {
            self.auto.chapter = Some(chapter.clone());
            return;
        }
        self.auto.chapter = (!next.closes).then(|| chapter.clone());
        let used = part.wishes.min(self.auto.wishes.len());
        self.auto.wishes.drain(..used);
        if !part.notes.trim().is_empty() {
            self.auto.notes = part.notes.trim().to_owned();
        }
        match next.ending {
            Some(1) => {
                self.finished = true;
                self.auto = AutoStory::default();
            }
            Some(parts) => self.auto.ending = Some(parts - 1),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::BookDetails;

    fn book(division: Division) -> Book {
        let details = BookDetails { title: "Salt".into(), division, ..Default::default() };
        Book::new(details, 0).unwrap()
    }

    /// Plays parts of `PART_WORDS` words and tells which chapter each went to.
    fn play(book: &mut Book, parts: usize) -> Vec<usize> {
        let mut chapters = Vec::new();
        for _ in 0..parts {
            let id = match book.next_part().place {
                Place::Middle(id) | Place::Planned(id) => id,
                Place::New => book.insert_chapter("Next", "", None).unwrap().id,
            };
            // Its place does not change once its chapter exists.
            assert_ne!(book.next_part().place, Place::New);
            let closes = book.next_part().closes;
            book.advance(&id, &WrittenPart::default(), true);
            book.chapter_mut(&id).unwrap().word_count += PART_WORDS;
            assert_eq!(book.auto.chapter.is_none(), closes);
            chapters.push(book.chapters.iter().position(|c| c.id == id).unwrap());
        }
        chapters
    }

    #[test]
    fn chapters_close_and_follow_each_other() {
        assert_eq!(play(&mut book(Division::Chapter), 9), [0, 0, 0, 0, 1, 1, 1, 1, 2]);
        assert_eq!(play(&mut book(Division::Letter), 4), [0, 0, 1, 1]);
        assert_eq!(play(&mut book(Division::Poem), 3), [0, 1, 2]);
    }

    #[test]
    fn what_the_author_wrote_is_never_continued() {
        let mut book = book(Division::Chapter);
        book.insert_chapter("Mine", "", None).unwrap();
        book.chapters[0].word_count = 120;
        assert_eq!(book.next_part().place, Place::New);
        // A chapter that is planned comes first.
        let planned = book.insert_chapter("Planned", "They meet.", None).unwrap().id;
        assert_eq!(book.next_part().place, Place::Planned(planned));
        assert_eq!(play(&mut book, 1), [1]);
        // Somebody added a text after the one in progress.
        book.insert_chapter("Mine too", "", None).unwrap();
        book.chapters[2].word_count = 50;
        assert_eq!(book.next_part().place, Place::New);
    }

    #[test]
    fn an_interrupted_part_leaves_everything_to_do() {
        let mut book = book(Division::Chapter);
        let id = book.insert_chapter("One", "", None).unwrap().id;
        book.auto.wishes = vec!["Rain".into()];
        book.auto.ending = Some(1);
        book.advance(&id, &WrittenPart { wishes: 1, ..Default::default() }, false);
        assert_eq!(book.auto.chapter, Some(id));
        assert_eq!((book.auto.wishes.len(), book.auto.ending, book.finished), (1, Some(1), false));
    }

    #[test]
    fn the_end_comes_in_a_few_parts() {
        let mut book = book(Division::Chapter);
        book.auto = AutoStory { on: true, ending: Some(ENDING_PARTS), ..Default::default() };
        play(&mut book, ENDING_PARTS as usize - 1);
        assert_eq!(book.next_part().ending, Some(1));
        assert!(book.next_part().closes);
        assert!(!book.finished);
        play(&mut book, 1);
        assert!(book.finished && !book.auto.on);
    }

    #[test]
    fn only_wishes_the_writer_knew_are_granted() {
        let mut book = book(Division::Chapter);
        let id = book.insert_chapter("One", "", None).unwrap().id;
        book.auto.wishes = vec!["Rain".into(), "A dog".into()];
        let part =
            WrittenPart { wishes: 1, notes: " The dog bites. ".into(), ..Default::default() };
        book.advance(&id, &part, true);
        assert_eq!(book.auto.wishes, ["A dog"]);
        assert_eq!(book.auto.notes, "The dog bites.");
        book.advance(&id, &WrittenPart::default(), true);
        assert_eq!(book.auto.notes, "The dog bites.", "forgotten notes are kept");
    }
}
