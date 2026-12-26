//! Offering the author where to go once a chapter is written.
//!
//! Small models forget what comes after the main task, so this is a step of its own: asked
//! for by the run, limited to one tool, and unable to spoil the chapter that is done.

use bookmark_core::{
    book::{Book, Division},
    conversation::ActionRecord,
};

use crate::{
    skills::SkillRegistry,
    tools::{APPEND_TO_CHAPTER, WRITE_CHAPTER},
};

/// The skill that finds three ways to go on.
pub const OFFER_SKILL: &str = "offer-directions";
/// The skill that closes a story: nothing follows it.
pub const END_STORY: &str = "end-story";

/// Whether a run that did `actions` should end by offering directions.
pub fn is_reached(book: &Book, skill: Option<&str>, actions: &[ActionRecord]) -> bool {
    let wrote = actions
        .iter()
        .any(|a| a.ok && [WRITE_CHAPTER, APPEND_TO_CHAPTER].contains(&a.tool.as_str()));
    // Each poem or tale of a collection is complete: its author asks for more if they want.
    let goes_on = !matches!(book.details.division, Division::Poem | Division::Story);
    wrote
        && goes_on
        && !book.finished
        && skill != Some(END_STORY)
        && book.last_written().is_some()
        && book.directions().is_empty()
}

/// What to tell a model that has just written a chapter.
pub fn question(skills: &SkillRegistry) -> String {
    let mut text = String::from(
        "The text is saved. One thing is left: call `offer_directions` with three ways the \
         story could go on after its last chapter. Do nothing else: do not write or change any \
         chapter.",
    );
    if let Some(skill) = skills.get(OFFER_SKILL) {
        text.push_str("\n\n");
        text.push_str(&skill.instructions);
    }
    text
}

#[cfg(test)]
mod tests {
    use bookmark_core::book::{BookDetails, Direction};

    use super::*;

    fn did(tool: &str, ok: bool) -> Vec<ActionRecord> {
        vec![ActionRecord { tool: tool.into(), target: String::new(), ok }]
    }

    #[test]
    fn directions_follow_a_new_text_only() {
        let details = BookDetails { title: "Salt".into(), ..Default::default() };
        let mut book = Book::new(details, 0).unwrap();
        book.insert_chapter("One", "", None).unwrap();
        let wrote = did(WRITE_CHAPTER, true);
        assert!(!is_reached(&book, None, &wrote), "nothing is written");
        book.chapters[0].word_count = 900;
        assert!(is_reached(&book, None, &wrote));
        assert!(is_reached(&book, None, &did(APPEND_TO_CHAPTER, true)));
        assert!(!is_reached(&book, None, &did(WRITE_CHAPTER, false)));
        assert!(!is_reached(&book, None, &did("replace_passage", true)));
        assert!(!is_reached(&book, Some(END_STORY), &wrote));

        let mut poems = book.clone();
        poems.details.division = Division::Poem;
        assert!(!is_reached(&poems, None, &wrote));

        let direction = |title: &str| Direction { title: title.into(), text: String::new() };
        book.offer(["Run", "Stay", "Ask"].map(direction).into()).unwrap();
        assert!(!is_reached(&book, None, &wrote), "already offered");
        book.crossroads = None;
        book.finished = true;
        assert!(!is_reached(&book, None, &wrote));
    }

    #[test]
    fn the_question_brings_its_lesson() {
        let skills = SkillRegistry::load(None);
        assert!(question(&skills).contains("# Offering directions"));
        let without = skills.without(&[OFFER_SKILL.to_owned()]);
        assert!(question(&without).contains("offer_directions"));
    }
}
