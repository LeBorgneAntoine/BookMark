//! Prose on its way into the book.

use std::collections::BTreeMap;

use bookmark_core::{Library, Result, ai::StreamEvent, book::Book, id::BookId};

use crate::{
    args::PartialArgs,
    events::{AgentEvent, ProseMode},
    text::{append_block, whole_sentences},
    tools::{APPEND_TO_CHAPTER, WRITE_CHAPTER, chapter_by_number},
};

/// Follows the writing tools of one model response while they are being generated.
#[derive(Default)]
pub struct Drafts {
    drafts: BTreeMap<usize, Draft>,
}

struct Draft {
    mode: ProseMode,
    args: PartialArgs,
    sent: usize,
}

impl Drafts {
    /// Returns the event that shows newly written prose, if there is any.
    pub fn observe(&mut self, event: &StreamEvent, book: &Book) -> Option<AgentEvent> {
        match event {
            StreamEvent::Accepted { .. } | StreamEvent::Text(_) => None,
            StreamEvent::ToolCallStarted { index, name } => {
                let mode = match name.as_str() {
                    WRITE_CHAPTER => ProseMode::Replace,
                    APPEND_TO_CHAPTER => ProseMode::Append,
                    _ => return None,
                };
                self.drafts.insert(*index, Draft { mode, args: PartialArgs::default(), sent: 0 });
                None
            }
            StreamEvent::ToolCallArguments { index, fragment } => {
                let draft = self.drafts.get_mut(index)?;
                draft.args.push(fragment);
                let chapter = draft.chapter(book)?;
                let content = draft.args.get("content")?;
                let delta = content[draft.sent..].to_owned();
                draft.sent = content.len();
                (!delta.is_empty()).then_some(AgentEvent::Prose {
                    chapter,
                    mode: draft.mode,
                    delta,
                })
            }
        }
    }

    /// Saves what an interrupted response had already written. A replacement is only
    /// kept when the chapter was empty, so half a text never overwrites a full one.
    pub fn rescue(self, library: &Library, id: &BookId, book: &Book) -> Result<bool> {
        let mut rescued = false;
        for draft in self.drafts.into_values() {
            let (Some(chapter), Some(content)) = (draft.chapter(book), draft.args.get("content"))
            else {
                continue;
            };
            let current = library.chapter(id, &chapter)?.content;
            let keep = draft.mode == ProseMode::Append || current.trim().is_empty();
            if keep && !content.trim().is_empty() {
                library.write_chapter(id, &chapter, &append_block(&current, content))?;
                rescued = true;
            }
        }
        Ok(rescued)
    }

    /// Arguments for what arrived of the call at `index`, whose own could not be read, up to
    /// its last whole sentence. `None` when saving that would cost the chapter its text.
    pub fn salvage(
        &self,
        index: usize,
        library: &Library,
        id: &BookId,
    ) -> Result<Option<serde_json::Value>> {
        let Some(draft) = self.drafts.get(&index) else { return Ok(None) };
        let book = library.book(id)?;
        let Some(chapter) = draft.chapter(&book) else { return Ok(None) };
        let content = whole_sentences(draft.args.get("content").unwrap_or_default().trim());
        let keep = draft.mode == ProseMode::Append
            || library.chapter(id, &chapter)?.content.trim().is_empty();
        let number = draft.args.get("chapter");
        Ok((keep && !content.is_empty())
            .then(|| serde_json::json!({"chapter": number, "content": content})))
    }

    /// The text of the call at `index` was dealt with.
    pub fn forget(&mut self, index: usize) {
        self.drafts.remove(&index);
    }

    pub fn has_prose(&self) -> bool {
        self.drafts.values().any(|draft| draft.sent > 0)
    }
}

impl Draft {
    fn chapter(&self, book: &Book) -> Option<bookmark_core::id::ChapterId> {
        // The number is complete once the next field has started.
        self.args.get("content")?;
        let number = self.args.get("chapter")?.parse().ok()?;
        chapter_by_number(book, number).ok().map(|chapter| chapter.id.clone())
    }
}
