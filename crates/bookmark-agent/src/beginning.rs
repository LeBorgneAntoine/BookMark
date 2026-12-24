//! Beginning a book from an idea.
//!
//! Small models stop half-way, and all of them keep inventing the same lighthouse. So the
//! run checks what is still missing before it ends, and chance decides a few things.

use std::hash::{BuildHasher as _, Hasher as _, RandomState};

use bookmark_core::{
    book::{Book, Division},
    context::{ContextEntry, ContextKind},
};

/// The skill that turns an idea into a book.
pub const START_BOOK: &str = "start-book";
/// How many times in a row the model may be sent back to work without any progress.
const PATIENCE: usize = 2;

/// What a book needs before its beginning is complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    Details,
    Characters,
    Text,
    Cover,
}

impl Need {
    fn instruction(self) -> &'static str {
        match self {
            Self::Details => {
                "`update_book`: a real title, the genre, the synopsis and the style guide"
            }
            Self::Characters => "`save_context`: the main characters",
            Self::Text => {
                "`create_chapter`, then `write_chapter`: the text itself. It belongs in the \
                 book, not in your reply"
            }
            Self::Cover => "`create_cover`: one picture for the cover",
        }
    }
}

/// Follows a book until its beginning is complete.
pub struct Beginning {
    /// The title it was created with, to be replaced. `None` when the book already has a
    /// genre: somebody has thought about it.
    placeholder: Option<String>,
    last: Vec<Need>,
    stuck: usize,
}

impl Beginning {
    pub fn of(book: &Book) -> Self {
        let fresh = book.details.genre.is_empty();
        Self { placeholder: fresh.then(|| book.details.title.clone()), last: Vec::new(), stuck: 0 }
    }

    fn needs(&self, book: &Book, context: &[ContextEntry], drew_cover: bool) -> Vec<Need> {
        let details = &book.details;
        let unnamed = self.placeholder.as_ref().is_some_and(|title| *title == details.title);
        let mut needs = Vec::new();
        if unnamed || details.genre.is_empty() || details.synopsis.is_empty() {
            needs.push(Need::Details);
        }
        if details.division != Division::Poem
            && !context.iter().any(|e| e.data.kind == ContextKind::Character)
        {
            needs.push(Need::Characters);
        }
        if book.chapters.iter().all(|chapter| chapter.word_count == 0) {
            needs.push(Need::Text);
        }
        if book.cover.image.is_none() && !drew_cover {
            needs.push(Need::Cover);
        }
        needs
    }

    /// What to tell a model that believes it is done, or `None` when it is, or when
    /// insisting is useless. `drew_cover` is whether it tried: a picture that cannot be
    /// made must not hold back the rest.
    pub fn reminder(
        &mut self,
        book: &Book,
        context: &[ContextEntry],
        drew_cover: bool,
    ) -> Option<String> {
        let needs = self.needs(book, context, drew_cover);
        self.stuck = if needs == self.last { self.stuck + 1 } else { 1 };
        if needs.is_empty() || self.stuck > PATIENCE {
            return None;
        }
        let list: String = needs.iter().map(|need| format!("- {}\n", need.instruction())).collect();
        self.last = needs;
        Some(format!(
            "The book is not finished yet. Still missing:\n{list}\nDo it now with your tools. Do \
             not ask me anything: decide yourself."
        ))
    }
}

const PLACES: [&str; 20] = [
    "a motorway service area at night",
    "a swimming pool being emptied",
    "the customs office of a small port",
    "a block of flats whose lift is out of order",
    "a market garden under glass",
    "a hospital laundry",
    "a cable car station out of season",
    "a wholesale fish market",
    "a school during the holidays",
    "a campsite in November",
    "a sorting office",
    "a salt mine open to visitors",
    "a ferry that makes the same crossing six times a day",
    "a bankrupt circus's winter quarters",
    "an archive in a former slaughterhouse",
    "a housing estate built around an airfield",
    "a vineyard after the hail",
    "a night bus depot",
    "a retirement home for musicians",
    "a quarry filled with water",
];

const TRADES: [&str; 20] = [
    "a piano mover",
    "a court interpreter",
    "a driving examiner",
    "a dental technician",
    "a lift engineer",
    "a beekeeper in debt",
    "a crossword setter",
    "a school cook",
    "a loss adjuster",
    "a wedding photographer",
    "a dog groomer",
    "a crane operator",
    "a sign-language teacher",
    "a pharmacist on night duty",
    "a chimney sweep",
    "a football referee",
    "a seed merchant",
    "a land surveyor",
    "a dubbing actor",
    "a locksmith",
];

const TROUBLES: [&str; 20] = [
    "somebody returns a thing that was never lent",
    "a promise made as a joke is taken seriously",
    "two people receive the same inheritance",
    "a mistake is rewarded",
    "a stranger knows the family recipe",
    "a door has been repainted overnight",
    "somebody has to be replaced for one day only",
    "a photograph shows one person too many",
    "a debt is paid by the wrong person",
    "an enemy asks for shelter",
    "a list of names has one that should not be there",
    "somebody who left comes back under another name",
    "a harmless lie saves a life and must be kept up",
    "the only witness changes their mind",
    "a gift cannot be refused",
    "an animal keeps coming back to the same house",
    "somebody confesses to a thing that did not happen",
    "a letter arrives for the previous tenant, again",
    "the wrong coat is taken home",
    "a rule nobody remembers is suddenly applied",
];

/// Initials that begin names in most languages.
const INITIALS: [&str; 16] =
    ["A", "B", "C", "D", "F", "G", "H", "I", "J", "N", "O", "P", "R", "S", "T", "V"];

/// Different at every call.
pub fn chance() -> u64 {
    RandomState::new().build_hasher().finish()
}

/// What chance decides for a new book. Names banned one by one are only replaced by the
/// next most common ones, whereas an imposed initial moves the model off its habits. The
/// story itself is drawn only when the author had no idea.
pub fn drawn_by_lot(mut seed: u64, has_idea: bool) -> String {
    // SplitMix64.
    let mut next = |bound: usize| {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % bound as u64) as usize
    };
    let mut left = INITIALS.to_vec();
    let initials: Vec<_> = (0..4).map(|_| left.swap_remove(next(left.len()))).collect();
    let mut text = format!(
        "First letters for the people you invent, in this order: {}. People the author named \
         keep their names.",
        initials.join(", ")
    );
    if !has_idea {
        text.push_str(&format!(
            "\n\nThe author gave no idea, so build the story on these three. Join them in a way \
             nobody expects, and move them to the time and country you like:\n- a place: {}\n- \
             the hero's trade: {}\n- the trouble: {}",
            PLACES[next(PLACES.len())],
            TRADES[next(TRADES.len())],
            TROUBLES[next(TROUBLES.len())],
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use bookmark_core::book::BookDetails;

    use super::*;

    fn book() -> Book {
        let details = BookDetails { title: "Untitled".into(), ..Default::default() };
        Book::new(details, 0).unwrap()
    }

    #[test]
    fn a_new_book_needs_everything() {
        let text = Beginning::of(&book()).reminder(&book(), &[], false).unwrap();
        for tool in ["update_book", "save_context", "write_chapter", "create_cover"] {
            assert!(text.contains(tool), "{tool}");
        }
    }

    #[test]
    fn it_insists_only_while_something_moves() {
        let mut beginning = Beginning::of(&book());
        assert!(beginning.reminder(&book(), &[], false).is_some());
        assert!(beginning.reminder(&book(), &[], false).is_some());
        assert!(beginning.reminder(&book(), &[], false).is_none(), "nothing changed twice");
        // The cover was tried, which is progress.
        assert!(beginning.reminder(&book(), &[], true).is_some());
    }

    #[test]
    fn poems_need_no_characters() {
        let mut poems = book();
        poems.details.division = Division::Poem;
        assert!(!Beginning::of(&poems).needs(&poems, &[], true).contains(&Need::Characters));
    }

    #[test]
    fn a_title_chosen_before_is_kept() {
        let mut titled = book();
        titled.details.genre = "Mystery".into();
        titled.details.synopsis = "A key.".into();
        let needs = Beginning::of(&titled).needs(&titled, &[], false);
        assert!(!needs.contains(&Need::Details));
    }

    #[test]
    fn chance_varies_and_respects_the_author() {
        let lots: HashSet<_> = (0..50).map(|seed| drawn_by_lot(seed, false)).collect();
        assert!(lots.len() > 45);
        assert!(drawn_by_lot(1, false).contains("the trouble: "));
        assert!(!drawn_by_lot(1, true).contains("trouble"));
        assert_ne!(chance(), chance());
    }
}
