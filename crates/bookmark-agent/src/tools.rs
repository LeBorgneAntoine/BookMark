//! What the model can do to a book.
//!
//! There is deliberately no tool to delete anything: that stays with the author.

mod chapters;
mod context;
mod directions;
mod files;
mod images;
mod search;
mod skill;

use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use bookmark_core::{
    Error, Library, Result,
    ai::{ImageModel, Source, ToolSpec, Usage, WebSearch},
    attachment::Attachment,
    book::{Book, ChapterMeta},
    id::{BookId, ChapterId, CheckpointId},
    ports::ExpenseStore,
    settings::AiSettings,
    spending::Expense,
};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

use crate::{events::Change, review::REPORT_REMARKS, skills::SkillRegistry};

pub(crate) use images::picture;

pub const WRITE_CHAPTER: &str = "write_chapter";
pub const APPEND_TO_CHAPTER: &str = "append_to_chapter";
pub const CREATE_COVER: &str = "create_cover";
pub const ILLUSTRATE_CHAPTER: &str = "illustrate_chapter";
pub const LOAD_SKILL: &str = "load_skill";
pub const SEARCH_WEB: &str = "search_web";
pub const READ_DOCUMENT: &str = "read_document";
pub const USE_PICTURE: &str = "use_picture";
pub const OFFER_DIRECTIONS: &str = "offer_directions";

#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;

    /// Whether it can be of use, and the author's settings allow it.
    fn is_available(&self, _: &ToolContext<'_>) -> bool {
        true
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput>;
}

pub struct ToolContext<'a> {
    pub library: &'a Library,
    pub images: &'a dyn ImageModel,
    pub web: &'a dyn WebSearch,
    pub settings: &'a AiSettings,
    pub skills: &'a SkillRegistry,
    pub book: &'a BookId,
    pub expenses: &'a dyn ExpenseStore,
    pub ledger: Ledger,
    /// What the author gave in this conversation, the latest first.
    pub files: Vec<Attachment>,
}

/// What a run has spent and found, and how to undo it.
#[derive(Default)]
pub struct Ledger {
    checkpoint: Mutex<Option<CheckpointId>>,
    cost: Mutex<f64>,
    searches: Mutex<Searches>,
    /// Chapters that got a new text, the latest last.
    written: Mutex<Vec<ChapterId>>,
}

#[derive(Default)]
struct Searches {
    count: usize,
    sources: Vec<Source>,
}

impl Ledger {
    fn add_cost(&self, cost: f64) {
        *self.cost.lock().unwrap_or_else(PoisonError::into_inner) += cost;
    }

    pub fn cost(&self) -> f64 {
        *self.cost.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn searches(&self) -> MutexGuard<'_, Searches> {
        self.searches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Counts one more search, if fewer than `limit` were made.
    fn may_search(&self, limit: usize) -> bool {
        let mut searches = self.searches();
        let may = searches.count < limit;
        searches.count += usize::from(may);
        may
    }

    fn add_sources(&self, found: Vec<Source>) {
        let known = &mut self.searches().sources;
        for source in found {
            if known.iter().all(|other| other.url != source.url) {
                known.push(source);
            }
        }
    }

    /// Pages found on the web, once each.
    pub fn sources(&self) -> Vec<Source> {
        self.searches().sources.clone()
    }

    pub(crate) fn add_written(&self, chapter: &ChapterId) {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        written.retain(|other| other != chapter);
        written.push(chapter.clone());
    }

    pub fn written(&self) -> Vec<ChapterId> {
        self.written.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn checkpoint(&self) -> Option<CheckpointId> {
        self.checkpoint.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl ToolContext<'_> {
    pub fn load_book(&self) -> Result<Book> {
        self.library.book(self.book)
    }

    /// Counts a request that has just been paid. Noted at once, so it is not lost if the run
    /// never ends.
    pub fn charge(&self, model: &str, usage: Usage) {
        self.ledger.add_cost(usage.cost);
        let expense = Expense {
            at: jiff::Timestamp::now(),
            book: self.book.clone(),
            model: Some(model.to_owned()),
            usage,
        };
        if let Err(error) = self.expenses.add(&[expense]) {
            tracing::error!(%error, "an expense could not be recorded");
        }
    }

    /// Must be called before the first change, so the whole run can be undone.
    pub fn prepare_change(&self) -> Result<()> {
        let mut checkpoint = self.ledger.checkpoint.lock().unwrap_or_else(PoisonError::into_inner);
        if checkpoint.is_none() {
            *checkpoint = Some(self.library.checkpoint(self.book)?);
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct ToolOutput {
    /// Answer given to the model.
    pub content: String,
    /// What the tool acted on, shown to the author.
    pub target: String,
    pub change: Option<Change>,
}

pub fn all() -> Vec<Box<dyn Tool>> {
    vec![
        Box::new(skill::LoadSkill),
        Box::new(chapters::ReadChapter),
        Box::new(chapters::CreateChapter),
        Box::new(chapters::WriteChapter),
        Box::new(chapters::AppendToChapter),
        Box::new(chapters::ReplacePassage),
        Box::new(chapters::UpdateChapter),
        Box::new(chapters::UpdateBook),
        Box::new(context::ReadContext),
        Box::new(context::SaveContext),
        Box::new(images::IllustrateChapter),
        Box::new(images::CreateCover),
        Box::new(files::ReadDocument),
        Box::new(files::UsePicture),
        Box::new(search::SearchWeb),
        Box::new(directions::OfferDirections),
    ]
}

/// Whether a tool leaves something behind in the book or its memory.
pub fn changes_book(tool: &str) -> bool {
    !tool.starts_with("read_")
        && ![LOAD_SKILL, SEARCH_WEB, OFFER_DIRECTIONS, REPORT_REMARKS].contains(&tool)
}

/// A chapter number. Small models often write it as a text.
fn number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<usize, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Plain(usize),
        Quoted(String),
    }
    match Number::deserialize(deserializer)? {
        Number::Plain(number) => Ok(number),
        Number::Quoted(text) => text.trim().parse().map_err(serde::de::Error::custom),
    }
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args).map_err(|error| Error::Invalid(format!("arguments: {error}")))
}

/// Models refer to chapters by position, starting at 1.
pub fn chapter_by_number(book: &Book, number: usize) -> Result<&ChapterMeta> {
    number.checked_sub(1).and_then(|index| book.chapters.get(index)).ok_or_else(|| {
        Error::Invalid(format!(
            "there is no chapter {number}; the book has {} chapters",
            book.chapters.len()
        ))
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn tool_specs_are_well_formed() {
        let mut names = HashSet::new();
        for tool in all() {
            let spec = tool.spec();
            assert!(names.insert(spec.name), "duplicate tool {}", spec.name);
            assert_eq!(spec.parameters["type"], "object", "{}", spec.name);
            for required in spec.parameters["required"].as_array().into_iter().flatten() {
                let name = required.as_str().unwrap();
                assert!(spec.parameters["properties"].get(name).is_some(), "{}.{name}", spec.name);
            }
        }
        for known in [WRITE_CHAPTER, APPEND_TO_CHAPTER, CREATE_COVER, SEARCH_WEB, OFFER_DIRECTIONS]
        {
            assert!(names.contains(known));
        }
    }
}
