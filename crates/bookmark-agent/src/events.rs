use bookmark_core::id::ChapterId;
use serde::{Deserialize, Serialize};

/// Progress of a run, sent to the interface as it happens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", rename_all_fields = "camelCase", tag = "type")]
pub enum AgentEvent {
    /// Words addressed to the author.
    Text {
        delta: String,
    },
    /// The model started asking for a tool. Its arguments may still be arriving.
    ToolStarted {
        tool: String,
    },
    ToolFinished {
        tool: String,
        target: String,
        ok: bool,
    },
    /// Prose being written, before it is saved.
    Prose {
        chapter: ChapterId,
        mode: ProseMode,
        delta: String,
    },
    /// Something was saved and should be read again.
    Changed {
        change: Change,
    },
    Finished {
        cost: f64,
        step_limit_reached: bool,
    },
    Cancelled,
    Failed {
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProseMode {
    Replace,
    Append,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Change {
    /// The manifest: details, cover or list of chapters.
    Book,
    /// The text of a chapter, and the manifest.
    Chapter {
        id: ChapterId,
    },
    Context,
}
