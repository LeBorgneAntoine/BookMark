//! Portraits of the characters.
//!
//! They are drawn apart from what the writer does, for as long as it takes: nobody waits for
//! them, and a picture that fails is not a failure of the text.

use bookmark_core::{
    Error, Result,
    ai::ImageShape,
    book::Book,
    context::{ContextData, ContextKind},
    id::{BookId, ContextId},
    settings::AiSettings,
};

use crate::{run::Agent, skills::SkillRegistry, tools::picture};

/// More of the notes about somebody would only bury what they look like.
const LONGEST_NOTES: usize = 1500;
const LONGEST_SYNOPSIS: usize = 500;

impl Agent {
    /// Draws a character from what is remembered about them, in place of the portrait they
    /// may already have.
    pub async fn draw_portrait(
        &self,
        book: &BookId,
        character: &ContextId,
        settings: &AiSettings,
    ) -> Result<()> {
        let skills = SkillRegistry::default();
        let context = self.context(book, settings, &skills);
        let entries = context.library.context(book)?;
        let entry = entries
            .iter()
            .find(|entry| &entry.id == character && entry.data.kind == ContextKind::Character)
            .ok_or_else(|| Error::Invalid("there is no such character".into()))?;
        let prompt = describe(&context.load_book()?, &entry.data);
        let image = picture(&context, &prompt, ImageShape::Square).await?;
        context.library.set_portrait(book, character, Some((&image.bytes, &prompt, &image.model)))
    }
}

/// The same frame, light and manner for everybody: side by side, they belong to one book.
fn describe(book: &Book, character: &ContextData) -> String {
    let mut prompt = format!(
        "Portrait of {}, a character of a book. Head and shoulders, alone, facing slightly to \
         one side, in the middle of the picture, against a plain muted background. Soft light \
         from a window. A painted illustration with visible brushwork, natural colours and a \
         true, individual face.\n\nWho they are: {}",
        character.name,
        if character.summary.is_empty() { "nothing is known yet" } else { &character.summary },
    );
    let notes: String = character.details.chars().take(LONGEST_NOTES).collect();
    if !notes.is_empty() {
        prompt.push_str("\n\nNotes of the author, of which only the looks matter:\n");
        prompt.push_str(&notes);
    }
    let details = &book.details;
    let synopsis: String = details.synopsis.chars().take(LONGEST_SYNOPSIS).collect();
    for (label, value) in [
        ("Kind of book", details.genre.as_str()),
        ("The story, only to know its time and place", &synopsis),
    ] {
        if !value.trim().is_empty() {
            prompt.push_str(&format!("\n\n{label}: {}", value.trim()));
        }
    }
    prompt.push_str(
        "\n\nDress them for their time, trade and age. Show how they look on an ordinary day, \
         and nothing of their secrets or of what happens to them. No text, no letters, no \
         frame, no other person.",
    );
    prompt
}
