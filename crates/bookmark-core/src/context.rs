//! The story bible: what the agents must remember about a book.

use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    id::{ContextId, ImageId},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextKind {
    Character,
    Place,
    Relationship,
    Event,
    Object,
    Lore,
    Note,
}

impl ContextKind {
    pub const ALL: [Self; 7] = [
        Self::Character,
        Self::Place,
        Self::Relationship,
        Self::Event,
        Self::Object,
        Self::Lore,
        Self::Note,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Character => "character",
            Self::Place => "place",
            Self::Relationship => "relationship",
            Self::Event => "event",
            Self::Object => "object",
            Self::Lore => "lore",
            Self::Note => "note",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextEntry {
    pub id: ContextId,
    #[serde(flatten)]
    pub data: ContextData,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextData {
    pub kind: ContextKind,
    pub name: String,
    /// One line, always sent to the agents.
    #[serde(default)]
    pub summary: String,
    /// Full notes. Sent when pinned, otherwise read on demand.
    #[serde(default)]
    pub details: String,
    #[serde(default)]
    pub pinned: bool,
    /// Other entries this one is about, such as both sides of a relationship.
    #[serde(default)]
    pub related: Vec<ContextId>,
    /// What a character looks like.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portrait: Option<ImageId>,
}

impl ContextData {
    pub fn normalized(mut self) -> Result<Self> {
        self.name = self.name.split_whitespace().collect::<Vec<_>>().join(" ");
        self.summary = self.summary.trim().to_owned();
        self.details = self.details.trim().to_owned();
        if self.name.is_empty() {
            return Err(Error::Invalid("a name is required".into()));
        }
        Ok(self)
    }
}

pub fn find_by_name<'a>(entries: &'a [ContextEntry], name: &str) -> Option<&'a ContextEntry> {
    let name = name.trim().to_lowercase();
    entries.iter().find(|e| e.data.name.to_lowercase() == name)
}
