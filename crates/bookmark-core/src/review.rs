//! What a second reader says about a chapter.
//!
//! A remark quotes a passage and proposes another one in its place. The author accepts or
//! refuses it: nothing else changes the text. A remark lives as long as its quote is in the
//! chapter, so it can never be applied to a text it was not made for.

use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    book::{Book, shortened},
    id::{ChapterId, RemarkId},
    passage,
};

/// Enough to help, few enough to be read.
pub const MAX_REMARKS: usize = 6;
const MAX_NOTE: usize = 260;
/// Beyond that it is not a correction any more.
const MAX_QUOTE: usize = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemarkKind {
    /// Says something else than an earlier chapter or the story memory.
    Contradiction,
    /// A word, an image or an idea that comes back too soon.
    Repetition,
    /// A cliché, an explanation, a sentence that says nothing.
    Flat,
    /// The reader does not know who, where or why.
    Unclear,
}

impl RemarkKind {
    pub const ALL: [Self; 4] = [Self::Contradiction, Self::Repetition, Self::Flat, Self::Unclear];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Contradiction => "contradiction",
            Self::Repetition => "repetition",
            Self::Flat => "flat",
            Self::Unclear => "unclear",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

/// What a reader proposes, before it is checked against the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub kind: RemarkKind,
    pub note: String,
    pub quote: String,
    /// Empty to remove the quote.
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Remark {
    pub id: RemarkId,
    pub chapter: ChapterId,
    pub kind: RemarkKind,
    pub note: String,
    /// Exactly as in the chapter, where it appears once.
    pub quote: String,
    pub replacement: String,
    /// The author said no. Kept so that it is not proposed again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refused: bool,
}

/// An accepted remark, with what it takes to go back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub remark: Remark,
    pub before: String,
    pub after: String,
}

impl Book {
    /// Remarks waiting for an answer, in the order of the book.
    pub fn open_remarks(&self) -> impl Iterator<Item = &Remark> {
        self.chapters.iter().flat_map(|chapter| {
            self.remarks.iter().filter(|remark| !remark.refused && remark.chapter == chapter.id)
        })
    }

    pub fn remark(&self, id: &RemarkId) -> Result<&Remark> {
        self.remarks.iter().find(|r| &r.id == id).ok_or(Error::NotFound { what: "remark" })
    }

    /// Replaces the open remarks on a chapter, and says how many there are now. Suggestions
    /// that cannot be used are left out; when none can, the error says why.
    pub fn review(
        &mut self,
        chapter: &ChapterId,
        content: &str,
        suggestions: Vec<Suggestion>,
    ) -> Result<usize> {
        self.chapter(chapter)?;
        self.remarks.retain(|remark| &remark.chapter != chapter || remark.refused);
        let refused: Vec<_> =
            self.remarks_on(chapter).filter_map(|r| passage::only(content, &r.quote)).collect();
        let mut taken: Vec<std::ops::Range<usize>> = Vec::new();
        let mut problems = Vec::new();
        for (index, suggestion) in suggestions.into_iter().enumerate() {
            if taken.len() == MAX_REMARKS {
                break;
            }
            let (quote, replacement) = (suggestion.quote.trim(), suggestion.replacement.trim());
            let found = passage::occurrences(content, quote);
            let range = match found.as_slice() {
                _ if quote.is_empty() => Err("the quote is empty"),
                _ if quote.chars().count() > MAX_QUOTE => {
                    Err("the quote is too long: take only the sentences to change")
                }
                _ if quote.contains("](image:") => Err("pictures cannot be corrected"),
                _ if quote == replacement => Err("the new text is the same as the quote"),
                [] => Err("the quote is not in the chapter: copy it exactly"),
                [range] => Ok(range.clone()),
                _ => Err("the quote appears several times: make it longer"),
            };
            let range = match range {
                Ok(range) => range,
                Err(problem) => {
                    problems.push(format!("Remark {}: {problem}.", index + 1));
                    continue;
                }
            };
            let touches =
                |other: &std::ops::Range<usize>| other.start < range.end && range.start < other.end;
            if refused.iter().any(touches) || taken.iter().any(touches) {
                continue;
            }
            self.remarks.push(Remark {
                id: RemarkId::new(),
                chapter: chapter.clone(),
                kind: suggestion.kind,
                note: shortened(&suggestion.note, MAX_NOTE),
                quote: content[range.clone()].to_owned(),
                replacement: replacement.to_owned(),
                refused: false,
            });
            taken.push(range);
        }
        if taken.is_empty() && !problems.is_empty() {
            return Err(Error::Invalid(problems.join(" ")));
        }
        self.sort_remarks(content);
        Ok(taken.len())
    }

    /// Forgets the remarks on what is not in a chapter any more.
    pub(crate) fn settle_remarks(&mut self, chapter: &ChapterId, content: &str) {
        self.remarks.retain(|remark| {
            &remark.chapter != chapter || content.matches(&remark.quote).count() == 1
        });
    }

    /// In the order of the text. Remarks on other chapters stay in their own order.
    pub(crate) fn sort_remarks(&mut self, content: &str) {
        self.remarks.sort_by_cached_key(|remark| content.find(&remark.quote));
    }

    fn remarks_on(&self, chapter: &ChapterId) -> impl Iterator<Item = &Remark> {
        self.remarks.iter().filter(move |remark| &remark.chapter == chapter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::BookDetails;

    const TEXT: &str = "The sea was flat. The sea was grey.\n\nShe felt a wave of fear. He waited.";

    fn book() -> (Book, ChapterId) {
        let details = BookDetails { title: "Salt".into(), ..Default::default() };
        let mut book = Book::new(details, 0).unwrap();
        let chapter = book.insert_chapter("One", "", None).unwrap();
        (book, chapter.id)
    }

    fn suggest(quote: &str, replacement: &str) -> Suggestion {
        Suggestion {
            kind: RemarkKind::Flat,
            note: " Why. ".into(),
            quote: quote.into(),
            replacement: replacement.into(),
        }
    }

    #[test]
    fn remarks_follow_the_text_and_skip_what_cannot_be_used() {
        let (mut book, chapter) = book();
        let count = book.review(
            &chapter,
            TEXT,
            vec![
                suggest("He waited.", "He read the menu."),
                suggest("The sea", "Water"),
                suggest("The sea was grey.", ""),
                suggest("was grey. ", "was black."),
                suggest("The moon.", "A moon."),
                suggest("The sea was flat.", "The sea was flat."),
            ],
        );
        assert_eq!(count.unwrap(), 2);
        let quotes: Vec<_> = book.open_remarks().map(|r| r.quote.as_str()).collect();
        assert_eq!(quotes, ["The sea was grey.", "He waited."]);
        assert_eq!(book.remarks[0].note, "Why.");
    }

    #[test]
    fn a_review_that_is_all_wrong_says_why() {
        let (mut book, chapter) = book();
        let error = book.review(&chapter, TEXT, vec![suggest("The sea", "Water")]).unwrap_err();
        assert!(error.to_string().contains("Remark 1: the quote appears several times"));
        assert_eq!(book.review(&chapter, TEXT, Vec::new()).unwrap(), 0, "nothing to say");
        assert!(book.review(&ChapterId::new(), TEXT, Vec::new()).is_err());
    }

    #[test]
    fn what_was_refused_is_not_proposed_again() {
        let (mut book, chapter) = book();
        book.review(&chapter, TEXT, vec![suggest("He waited.", "He left.")]).unwrap();
        book.remarks[0].refused = true;
        let again = vec![suggest("He waited.", "He sat."), suggest("The sea was flat.", "Flat.")];
        assert_eq!(book.review(&chapter, TEXT, again).unwrap(), 1);
        assert_eq!(book.open_remarks().count(), 1);
        // Once the passage has changed, there may be something new to say.
        book.settle_remarks(&chapter, "The sea was flat.");
        assert_eq!(book.remarks.len(), 1);
    }

    #[test]
    fn a_reader_does_not_drown_the_author() {
        let (mut book, chapter) = book();
        let words: Vec<String> = (0..20).map(|n| format!("word{n:02}")).collect();
        let suggestions = words.iter().map(|word| suggest(word, "x")).collect();
        assert_eq!(book.review(&chapter, &words.join(" "), suggestions).unwrap(), MAX_REMARKS);
        let text = "long ".repeat(400);
        assert!(book.review(&chapter, &text, vec![suggest(&text, "short")]).is_err());
    }

    #[test]
    fn kinds_have_the_same_name_everywhere() {
        for kind in RemarkKind::ALL {
            assert_eq!(RemarkKind::from_name(kind.as_str()), Some(kind));
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
        }
    }
}
