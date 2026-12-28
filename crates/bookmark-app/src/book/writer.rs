//! An agent at work on a book, as seen by the author.

use std::sync::{Arc, Mutex, PoisonError};

use bookmark_agent::{
    APPEND_TO_CHAPTER, AgentEvent, Change, OFFER_DIRECTIONS, ProseMode, RunRequest, WRITE_CHAPTER,
};
use bookmark_core::{attachment::Attachment, conversation::ActionRecord, id::ChapterId};
use gpui::{Context, Task};
use tokio_util::sync::CancellationToken;

use crate::services::{RunGuard, Services};

/// Prose not yet saved, shown on the pages as it arrives.
#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub chapter: ChapterId,
    pub mode: ProseMode,
    pub text: String,
    /// The chapter was saved: the draft goes away once the saved text is loaded.
    pub saved: bool,
}

impl Draft {
    /// What the chapter looks like with this draft.
    pub fn over(&self, content: &str) -> Arc<str> {
        match self.mode {
            ProseMode::Replace => self.text.as_str().into(),
            ProseMode::Append if content.trim().is_empty() => self.text.as_str().into(),
            ProseMode::Append => format!("{}\n\n{}", content.trim_end(), self.text).into(),
        }
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Finished {
        step_limit_reached: bool,
    },
    Cancelled,
    /// The code of an error.
    Failed(String),
}

#[derive(Debug, Default)]
pub struct Progress {
    pub prompt: String,
    pub files: Vec<Attachment>,
    pub text: String,
    /// Tool being used.
    pub activity: Option<String>,
    pub actions: Vec<ActionRecord>,
    pub draft: Option<Draft>,
}

/// What the view has to do after an event.
#[derive(Debug, Clone, PartialEq)]
pub enum Reaction {
    None,
    /// Lay the pages out again.
    Compose,
    /// Load the book again: something was saved.
    Reload,
    End(Outcome),
}

impl Progress {
    pub fn new(prompt: String, files: Vec<Attachment>) -> Self {
        Self { prompt, files, ..Self::default() }
    }

    /// Whether prose went into the book.
    pub fn has_written(&self) -> bool {
        self.has_used(&[WRITE_CHAPTER, APPEND_TO_CHAPTER])
    }

    /// Whether the author was given directions to choose from.
    pub fn has_offered(&self) -> bool {
        self.has_used(&[OFFER_DIRECTIONS])
    }

    fn has_used(&self, tools: &[&str]) -> bool {
        self.actions.iter().any(|action| action.ok && tools.contains(&action.tool.as_str()))
    }

    pub fn apply(&mut self, event: AgentEvent) -> Reaction {
        match event {
            AgentEvent::Text { delta } => {
                self.text.push_str(&delta);
                Reaction::None
            }
            AgentEvent::ToolStarted { tool } => {
                self.activity = Some(tool);
                Reaction::None
            }
            AgentEvent::ToolFinished { tool, target, ok } => {
                self.activity = None;
                self.actions.push(ActionRecord { tool, target, ok });
                // A refused text must not stay on the pages.
                if !ok && self.draft.take_if(|draft| !draft.saved).is_some() {
                    return Reaction::Compose;
                }
                Reaction::None
            }
            AgentEvent::Prose { chapter, mode, delta } => {
                match &mut self.draft {
                    Some(draft)
                        if !draft.saved && draft.chapter == chapter && draft.mode == mode =>
                    {
                        draft.text.push_str(&delta);
                    }
                    draft => *draft = Some(Draft { chapter, mode, text: delta, saved: false }),
                }
                Reaction::Compose
            }
            AgentEvent::Changed { change } => {
                if let (Change::Chapter { id }, Some(draft)) = (&change, &mut self.draft)
                    && draft.chapter == *id
                {
                    draft.saved = true;
                }
                Reaction::Reload
            }
            AgentEvent::Finished { step_limit_reached, .. } => {
                Reaction::End(Outcome::Finished { step_limit_reached })
            }
            AgentEvent::Cancelled => Reaction::End(Outcome::Cancelled),
            AgentEvent::Failed { code, message } => {
                tracing::warn!(%code, %message, "the agent failed");
                Reaction::End(Outcome::Failed(code))
            }
        }
    }
}

/// Starts an agent. `on_events` receives its events in order, several at a time when the
/// interface is busy.
pub fn start<V: 'static>(
    services: &Arc<Services>,
    guard: RunGuard,
    request: RunRequest,
    settings: bookmark_core::settings::AiSettings,
    cx: &mut Context<V>,
    on_events: impl Fn(&mut V, Vec<AgentEvent>, &mut Context<V>) + 'static,
) -> Task<()> {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let worker = services.clone();
    services.spawn(async move {
        let cancel: CancellationToken = guard.token.clone();
        let skills = worker.skills().without(&settings.disabled_skills);
        // The book must be free by the time the view hears that the run is over.
        let last = Mutex::new(None);
        let emit = |event: AgentEvent| match event {
            AgentEvent::Finished { .. } | AgentEvent::Cancelled | AgentEvent::Failed { .. } => {
                *last.lock().unwrap_or_else(PoisonError::into_inner) = Some(event);
            }
            event => {
                let _ = sender.send(event);
            }
        };
        worker.agent.run(request, &settings, &skills, &cancel, &emit).await;
        drop(guard);
        if let Some(event) = last.into_inner().unwrap_or_else(PoisonError::into_inner) {
            let _ = sender.send(event);
        }
    });
    cx.spawn(async move |this, cx| {
        let mut events = Vec::new();
        while receiver.recv_many(&mut events, 64).await > 0 {
            let events = std::mem::take(&mut events);
            if this.update(cx, |this, cx| on_events(this, events, cx)).is_err() {
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prose(chapter: &ChapterId, mode: ProseMode, delta: &str) -> AgentEvent {
        AgentEvent::Prose { chapter: chapter.clone(), mode, delta: delta.into() }
    }

    #[test]
    fn prose_is_shown_over_the_chapter_until_it_is_saved() {
        let chapter = ChapterId::new();
        let mut progress = Progress::default();
        assert_eq!(progress.apply(prose(&chapter, ProseMode::Append, "The ")), Reaction::Compose);
        progress.apply(prose(&chapter, ProseMode::Append, "sea."));
        let draft = progress.draft.clone().unwrap();
        assert_eq!(&*draft.over("Night.\n"), "Night.\n\nThe sea.");
        assert_eq!(&*draft.over(""), "The sea.");

        let change = Change::Chapter { id: chapter.clone() };
        assert_eq!(progress.apply(AgentEvent::Changed { change }), Reaction::Reload);
        assert!(progress.draft.as_ref().unwrap().saved);
        // The next text starts afresh rather than continuing the saved one.
        progress.apply(prose(&chapter, ProseMode::Replace, "Dawn."));
        assert_eq!(&*progress.draft.unwrap().over("Night."), "Dawn.");
    }

    #[test]
    fn a_refused_text_leaves_the_pages() {
        let chapter = ChapterId::new();
        let mut progress = Progress::default();
        progress.apply(prose(&chapter, ProseMode::Replace, "Half"));
        let failed = AgentEvent::ToolFinished {
            tool: "write_chapter".into(),
            target: String::new(),
            ok: false,
        };
        assert_eq!(progress.apply(failed), Reaction::Compose);
        assert_eq!(progress.draft, None);
        assert!(!progress.has_written());
        progress.apply(AgentEvent::ToolFinished {
            tool: "append_to_chapter".into(),
            target: String::new(),
            ok: true,
        });
        assert!(progress.has_written());
    }

    #[test]
    fn every_ending_is_reported() {
        let mut progress = Progress::default();
        assert_eq!(progress.apply(AgentEvent::Cancelled), Reaction::End(Outcome::Cancelled));
        let failed = AgentEvent::Failed { code: "network".into(), message: String::new() };
        assert_eq!(progress.apply(failed), Reaction::End(Outcome::Failed("network".into())));
    }
}
