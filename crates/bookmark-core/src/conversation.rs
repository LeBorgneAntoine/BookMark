//! The exchange between the author and the agents, kept with each book.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{ai::Source, id::CheckpointId};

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
    /// State of the book before this turn, when the turn changed something.
    #[serde(default)]
    pub checkpoint: Option<CheckpointId>,
    /// Cost of the turn in US dollars, as reported by OpenRouter.
    #[serde(default)]
    pub cost: f64,
    pub at: Timestamp,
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
            cost: 0.0,
            at: Timestamp::now(),
        }
    }
}
