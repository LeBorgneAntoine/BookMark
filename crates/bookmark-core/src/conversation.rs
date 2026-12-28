//! The exchange between the author and the agents, kept with each book.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{
    ai::Source,
    attachment::Attachment,
    id::{ChapterId, CheckpointId},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationEntry {
    pub role: Role,
    pub text: String,
    #[serde(default)]
    pub actions: Vec<ActionRecord>,
    /// Pages found on the web during the turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    /// State of the book before this turn, when the turn changed something. Once it is
    /// undone, the state it had brought about.
    #[serde(default)]
    pub checkpoint: Option<CheckpointId>,
    /// Whether the author took back what this turn changed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undone: bool,
    /// What the author's words were about, so they can be sent again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<Subject>,
    /// Why the turn ended before its time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interruption: Option<Interruption>,
    /// Cost of the turn in US dollars, as reported by OpenRouter.
    #[serde(default)]
    pub cost: f64,
    pub at: Timestamp,
}

/// Where the author was, and what they chose, when they asked for something.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Subject {
    pub chapter: Option<ChapterId>,
    pub selection: Option<String>,
    pub surroundings: Option<String>,
    pub skill: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interruption {
    /// By the author.
    Stopped,
    /// The agent took all the steps it may take.
    StepLimit,
    /// The code of an error.
    Failed(String),
}

/// One tool call, summarised for display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionRecord {
    pub tool: String,
    /// What the tool acted on: a chapter title, a character name…
    pub target: String,
    pub ok: bool,
}

impl ConversationEntry {
    /// The files the author gave with these words.
    pub fn files(&self) -> &[Attachment] {
        self.subject.as_ref().map_or(&[], |subject| &subject.files)
    }

    /// Whether nothing came out of this turn that is still worth talking about.
    pub fn is_void(&self) -> bool {
        self.undone
            || (self.interruption.is_some()
                && self.text.trim().is_empty()
                && !self.actions.iter().any(|action| action.ok))
    }

    pub fn user(text: impl Into<String>) -> Self {
        Self::new(Role::User, text)
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self::new(Role::Assistant, text)
    }

    fn new(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            text: text.into(),
            actions: Vec::new(),
            sources: Vec::new(),
            checkpoint: None,
            undone: false,
            subject: None,
            interruption: None,
            cost: 0.0,
            at: Timestamp::now(),
        }
    }
}
