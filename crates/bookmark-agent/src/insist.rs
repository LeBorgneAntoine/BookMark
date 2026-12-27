//! What to do when a model believes it is done and nothing has changed in the book.
//!
//! Small models announce a chapter without writing it, write it in the conversation, or think
//! until nothing is left for the answer. The author has paid all the same, so the model gets
//! one more chance.

use bookmark_core::{ai::Completion, book::count_words};

use crate::{
    crossroads::OFFER_SKILL,
    run::Transcript,
    tools::{CREATE_COVER, ILLUSTRATE_CHAPTER, LOAD_SKILL, changes_book},
};

/// Its work is an answer, not a change.
const CHECK_SKILL: &str = "check-continuity";

/// An answer to the author takes a few sentences. A longer one may be a text for the book.
const LONG_ANSWER: u32 = 150;

const EMPTY: &str = "\
Your answer was empty: the author sees nothing, and the book has not changed. Think briefly this \
time, then do what the author asked with your tools, or answer them.";

const UNSAVED: &str = "\
Nothing has changed in the book. What you write to the author is not printed in it. If they asked \
for a text or a change, make it now with your tools, such as `write_chapter` or \
`append_to_chapter`, and give the whole text. If they only wanted an answer, say in one short \
sentence that the book is unchanged.";

/// What to tell a model whose last answer is `completion`, or `None` when there is nothing to
/// add. `request` and `skill` are what the author wrote and chose.
pub fn reminder(
    completion: &Completion,
    transcript: &Transcript,
    request: &str,
    skill: Option<&str>,
) -> Option<&'static str> {
    let actions = &transcript.actions;
    if actions.iter().any(|action| action.ok && changes_book(&action.tool)) {
        return None;
    }
    let answer = completion.text.trim();
    if answer.is_empty() {
        return Some(EMPTY);
    }
    // A picture that cannot be drawn would fail again, and may be paid again.
    let gave_up = actions.last().is_some_and(|action| {
        !action.ok && [CREATE_COVER, ILLUSTRATE_CHAPTER].contains(&action.tool.as_str())
    });
    if gave_up || answer.ends_with('?') {
        return None;
    }
    let works = |skill: &str| ![OFFER_SKILL, CHECK_SKILL].contains(&skill);
    let loaded = actions.iter().rfind(|action| action.ok && action.tool == LOAD_SKILL);
    let at_work = skill.or(loaded.map(|action| action.target.as_str())).is_some_and(works);
    // A question may only want an answer, whereas an instruction is about the book.
    let is_suspect = !request.contains('?') || count_words(answer) >= LONG_ANSWER;
    (at_work || (is_suspect && skill.is_none() && loaded.is_none())).then_some(UNSAVED)
}

#[cfg(test)]
mod tests {
    use bookmark_core::conversation::ActionRecord;

    use super::*;

    fn told(
        text: &str,
        request: &str,
        actions: &[(&str, &str, bool)],
        skill: Option<&str>,
    ) -> Option<&'static str> {
        let record = |&(tool, target, ok): &(&str, &str, bool)| ActionRecord {
            tool: tool.into(),
            target: target.into(),
            ok,
        };
        let transcript =
            Transcript { text: text.into(), actions: actions.iter().map(record).collect() };
        let completion = Completion { text: text.into(), ..Default::default() };
        reminder(&completion, &transcript, request, skill)
    }

    #[test]
    fn a_model_that_forgot_the_work_is_reminded() {
        let (write, ask) = ("Write the next pages.", "Can you write the next pages?");
        let loaded = [("load_skill", "write-chapter", true)];
        assert_eq!(told("I will write it now!", write, &[], None), Some(UNSAVED));
        assert_eq!(told("I will write it now.", ask, &loaded, None), Some(UNSAVED));
        assert_eq!(told("Here it is.", ask, &[], Some("write-chapter")), Some(UNSAVED));
        assert_eq!(told(&"word ".repeat(200), ask, &[], None), Some(UNSAVED));
        let failed = [("write_chapter", "", false)];
        assert_eq!(told("Sorry.", write, &failed, None), Some(UNSAVED));
        assert_eq!(told(" ", ask, &[("read_chapter", "Dusk", true)], None), Some(EMPTY));
    }

    #[test]
    fn answers_and_finished_work_are_left_alone() {
        let write = "Write the next pages.";
        assert_eq!(told("Her name is Ada.", "What is her name?", &[], None), None);
        let loaded = [("load_skill", "write-chapter", true)];
        assert_eq!(told("Which chapter?", write, &loaded, None), None);
        let wrote = [("load_skill", "write-chapter", true), ("write_chapter", "Dusk", true)];
        assert_eq!(told("", write, &wrote, None), None);
        let checked = [("load_skill", "check-continuity", true)];
        assert_eq!(told("Ada is blonde, then dark.", "Check it.", &checked, None), None);
        assert_eq!(told(&"word ".repeat(200), "Check it.", &[], Some(CHECK_SKILL)), None);
        assert_eq!(told("It failed.", "Draw it.", &[(CREATE_COVER, "", false)], None), None);
    }
}
