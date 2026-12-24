//! The page after the last one, where the author decides whether the story goes on.

use bookmark_core::book::{Book, Division};
use bookmark_typeset as typeset;
use gpui::SharedString;

use crate::{i18n::supported, tr};

/// What the author can do once they have read everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// Have the AI write what comes next.
    Continue,
    /// Have the AI write the ending.
    End,
    /// The last chapter is the ending: nothing more to write.
    Finish,
    /// Go on with a finished story.
    Reopen,
}

impl Choice {
    /// What the AI is asked, for the choices that need it: a request and a skill.
    pub fn request(self, division: Division) -> Option<(SharedString, &'static str)> {
        match self {
            Self::Continue => {
                let skill = match division {
                    Division::Chapter => "write-chapter",
                    _ => "write-other-forms",
                };
                Some((tr!("prompt.continue"), skill))
            }
            Self::End => Some((tr!("prompt.end"), "end-story")),
            Self::Finish | Self::Reopen => None,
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
        aside: (Choice, SharedString),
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
            Some(Choice::End) => Self::Writing(tr!("closing.writing_end")),
            Some(_) => Self::Writing(tr!("closing.writing")),
            None if book.finished => Self::Choices {
                heading: tr!("page.the_end", locale = supported(&book.details.language)),
                note: SharedString::default(),
                framed: Vec::new(),
                aside: (Choice::Reopen, tr!("closing.reopen")),
            },
            None => Self::Choices {
                heading: tr!("closing.title"),
                note: tr!("closing.note"),
                framed: vec![
                    (Choice::Continue, tr!("closing.continue"), tr!("closing.continue_hint")),
                    (Choice::End, tr!("closing.end"), tr!("closing.end_hint")),
                ],
                aside: (Choice::Finish, tr!("closing.finish")),
            },
        })
    }

    pub fn page(
        &self,
        typesetter: &mut typeset::Typesetter,
        style: &typeset::PageStyle,
    ) -> typeset::Page {
        match self {
            Self::Writing(message) => typesetter.message_page(style, message),
            Self::Choices { heading, note, framed, aside } => {
                let choices: Vec<_> =
                    framed.iter().map(|(_, label, hint)| (label.as_ref(), hint.as_ref())).collect();
                let closing =
                    typeset::Closing { heading, note, choices: &choices, aside: &aside.1 };
                typesetter.closing_page(style, &closing)
            }
        }
    }

    /// Choices in the order of the entries of the page.
    pub fn choices(&self) -> Vec<(Choice, SharedString)> {
        match self {
            Self::Writing(_) => Vec::new(),
            Self::Choices { framed, aside, .. } => framed
                .iter()
                .map(|(choice, label, _)| (*choice, label.clone()))
                .chain([aside.clone()])
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use bookmark_core::book::BookDetails;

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
        assert_eq!(choices(&book), [Choice::Continue, Choice::End, Choice::Finish]);
        book.finished = true;
        assert_eq!(choices(&book), [Choice::Reopen]);
        let writing = Closing::of(&book, Some(Choice::Continue)).unwrap();
        assert!(writing.choices().is_empty());
    }

    #[test]
    fn the_ai_is_asked_only_when_there_is_something_to_write() {
        let skill = |choice: Choice, division| choice.request(division).map(|(_, skill)| skill);
        assert_eq!(skill(Choice::Continue, Division::Chapter), Some("write-chapter"));
        assert_eq!(skill(Choice::Continue, Division::Poem), Some("write-other-forms"));
        assert_eq!(skill(Choice::End, Division::Chapter), Some("end-story"));
        assert_eq!(skill(Choice::Finish, Division::Chapter), None);
        assert_eq!(skill(Choice::Reopen, Division::Chapter), None);
    }
}
