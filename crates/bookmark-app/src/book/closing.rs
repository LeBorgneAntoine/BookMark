//! The page after the last one, where the author decides whether the story goes on.

use bookmark_agent::{END_STORY, OFFER_SKILL};
use bookmark_core::book::{Book, Division};
use bookmark_typeset as typeset;
use gpui::SharedString;

use crate::{i18n::supported, tr};

/// What the author can do once they have read everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Have the AI offer directions, or others.
    Offer,
    /// Have the AI write what comes next, in one of the directions of the book.
    Follow(usize),
    /// Have the AI decide what comes next and write it.
    Continue,
    /// Let the story go on by itself while it is read.
    Auto,
    /// Have the AI write the ending.
    End,
    /// The last chapter is the ending: nothing more to write.
    Finish,
    /// Go on with a finished story.
    Reopen,
}

impl Choice {
    /// What the AI is asked, for the choices that need it: a request and a skill.
    pub fn request(self, book: &Book) -> Option<(SharedString, &'static str)> {
        let writing = match book.details.division {
            Division::Chapter => "write-chapter",
            _ => "write-other-forms",
        };
        match self {
            Self::Offer if book.directions().is_empty() => Some((tr!("prompt.offer"), OFFER_SKILL)),
            Self::Offer => {
                let titles: Vec<_> =
                    book.directions().iter().map(|d| format!("“{}”", d.title)).collect();
                Some((tr!("prompt.offer_others", titles = titles.join(", ")), OFFER_SKILL))
            }
            Self::Follow(index) => {
                let way = book.directions().get(index)?;
                Some((tr!("prompt.follow", title = way.title, text = way.text), writing))
            }
            Self::Continue => Some((tr!("prompt.continue"), writing)),
            Self::End => Some((tr!("prompt.end"), END_STORY)),
            Self::Auto | Self::Finish | Self::Reopen => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Closing {
    /// Printed while the AI writes what was chosen.
    Writing(SharedString),
    Choices {
        heading: SharedString,
        note: SharedString,
        /// With what each does.
        framed: Vec<(Choice, SharedString, SharedString)>,
        asides: Vec<(Choice, SharedString)>,
    },
}

impl Closing {
    /// The page `book` ends with, or `None` while there is nothing to continue. `writing`
    /// is what the AI is doing because of this page.
    pub fn of(book: &Book, writing: Option<Choice>) -> Option<Self> {
        if book.chapters.iter().all(|chapter| chapter.word_count == 0) {
            return None;
        }
        Some(match writing {
            Some(Choice::Offer) => Self::Writing(tr!("closing.offering")),
            Some(Choice::End) => Self::Writing(tr!("closing.writing_end")),
            Some(Choice::Auto) if !book.finished => Self::Writing(tr!("closing.auto")),
            Some(choice) if choice != Choice::Auto => Self::Writing(tr!("closing.writing")),
            _ if book.finished => Self::Choices {
                heading: tr!("page.the_end", locale = supported(&book.details.language)),
                note: SharedString::default(),
                framed: Vec::new(),
                asides: vec![(Choice::Reopen, tr!("closing.reopen"))],
            },
            _ if !book.directions().is_empty() => Self::Choices {
                heading: tr!("closing.title"),
                note: tr!("closing.choose"),
                framed: book
                    .directions()
                    .iter()
                    .enumerate()
                    .map(|(index, way)| {
                        (Choice::Follow(index), way.title.clone().into(), way.text.clone().into())
                    })
                    .collect(),
                asides: vec![
                    (Choice::Continue, tr!("closing.decide")),
                    (Choice::Offer, tr!("closing.others")),
                    (Choice::Auto, tr!("closing.go_auto")),
                    (Choice::End, tr!("closing.end")),
                    (Choice::Finish, tr!("closing.finish")),
                ],
            },
            _ => Self::Choices {
                heading: tr!("closing.title"),
                note: tr!("closing.note"),
                framed: vec![
                    (Choice::Offer, tr!("closing.offer"), tr!("closing.offer_hint")),
                    (Choice::Continue, tr!("closing.continue"), tr!("closing.continue_hint")),
                    (Choice::End, tr!("closing.end"), tr!("closing.end_hint")),
                ],
                asides: vec![
                    (Choice::Auto, tr!("closing.go_auto")),
                    (Choice::Finish, tr!("closing.finish")),
                ],
            },
        })
    }

    /// The last page of a finished story, for readers: nothing to choose.
    pub fn ending(heading: SharedString) -> Self {
        let note = SharedString::default();
        Self::Choices { heading, note, framed: Vec::new(), asides: Vec::new() }
    }

    pub fn page(
        &self,
        typesetter: &mut typeset::Typesetter,
        style: &typeset::PageStyle,
    ) -> typeset::Page {
        match self {
            Self::Writing(message) => typesetter.message_page(style, message),
            Self::Choices { heading, note, framed, asides } => {
                let choices: Vec<_> =
                    framed.iter().map(|(_, label, hint)| (label.as_ref(), hint.as_ref())).collect();
                let asides: Vec<_> = asides.iter().map(|(_, label)| label.as_ref()).collect();
                let closing =
                    typeset::Closing { heading, note, choices: &choices, asides: &asides };
                typesetter.closing_page(style, &closing)
            }
        }
    }

    /// Choices in the order of the entries of the page.
    pub fn choices(&self) -> Vec<(Choice, SharedString)> {
        match self {
            Self::Writing(_) => Vec::new(),
            Self::Choices { framed, asides, .. } => framed
                .iter()
                .map(|(choice, label, _)| (*choice, label.clone()))
                .chain(asides.iter().cloned())
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use bookmark_core::book::{BookDetails, Direction};

    use super::*;

    fn choices(book: &Book) -> Vec<Choice> {
        let closing = Closing::of(book, None);
        closing.iter().flat_map(Closing::choices).map(|(choice, _)| choice).collect()
    }

    #[test]
    fn a_written_story_can_go_on_or_end_and_a_finished_one_can_be_reopened() {
        let details = BookDetails { title: "Salt".into(), ..Default::default() };
        let mut book = Book::new(details, 0).unwrap();
        assert_eq!(Closing::of(&book, None), None);
        book.insert_chapter("Tide", "", None).unwrap();
        assert_eq!(Closing::of(&book, None), None, "a chapter without a word");
        book.chapters[0].word_count = 900;
        assert_eq!(
            choices(&book),
            [Choice::Offer, Choice::Continue, Choice::End, Choice::Auto, Choice::Finish]
        );
        let alone = Closing::of(&book, Some(Choice::Auto)).unwrap();
        assert!(alone.choices().is_empty(), "nothing to choose while it goes on by itself");
        book.finished = true;
        assert_eq!(choices(&book), [Choice::Reopen]);
        let writing = Closing::of(&book, Some(Choice::Continue)).unwrap();
        assert!(writing.choices().is_empty());
    }

    #[test]
    fn directions_take_the_first_place_on_the_page() {
        let details = BookDetails { title: "Salt".into(), ..Default::default() };
        let mut book = Book::new(details, 0).unwrap();
        book.insert_chapter("Tide", "", None).unwrap();
        book.chapters[0].word_count = 900;
        let way = |title: &str| Direction { title: title.into(), text: "Somebody waits.".into() };
        book.offer(["Run", "Stay", "Ask"].map(way).into()).unwrap();
        let offered = Closing::of(&book, None).unwrap().choices();
        assert_eq!(offered[1], (Choice::Follow(1), "Stay".into()));
        assert_eq!(offered.len(), 8);
        let (prompt, skill) = Choice::Follow(1).request(&book).unwrap();
        assert!(prompt.contains("Stay") && prompt.contains("Somebody waits."));
        assert_eq!(skill, "write-chapter");
        assert_eq!(Choice::Follow(9).request(&book), None);
        // Others must not be the same again.
        assert!(Choice::Offer.request(&book).unwrap().0.contains("“Run”, “Stay”, “Ask”"));
    }

    #[test]
    fn the_ai_is_asked_only_when_there_is_something_to_write() {
        let details = BookDetails { title: "Salt".into(), ..Default::default() };
        let mut book = Book::new(details, 0).unwrap();
        let skill = |choice: Choice, book: &Book| choice.request(book).map(|(_, skill)| skill);
        assert_eq!(skill(Choice::Continue, &book), Some("write-chapter"));
        assert_eq!(skill(Choice::End, &book), Some("end-story"));
        assert_eq!(skill(Choice::Offer, &book), Some("offer-directions"));
        assert_eq!(skill(Choice::Finish, &book), None);
        assert_eq!(skill(Choice::Reopen, &book), None);
        book.details.division = Division::Poem;
        assert_eq!(skill(Choice::Continue, &book), Some("write-other-forms"));
    }
}
