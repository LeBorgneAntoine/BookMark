//! The writing agent.
//!
//! A run is a loop: the model answers, asks for tools, sees their results and
//! goes on until it has nothing left to do. See [`Agent::run`].
//!
//! - [`skills`]: written instructions the model loads when a task calls for them.
//! - [`tools`]: what the model can do to a book. Add a capability by adding a tool.
//! - [`prompt`]: what the model knows about the book when a run starts.

mod args;
mod auto;
mod beginning;
mod cast;
mod crossroads;
mod draft;
pub mod events;
mod files;
mod insist;
mod portrait;
mod prompt;
mod review;
mod run;
pub mod skills;
mod text;
mod tools;
mod unsettled;

pub use auto::{AUTO_SKILL, CONTINUE_STORY};
pub use beginning::START_BOOK;
pub use crossroads::{END_STORY, OFFER_SKILL};
pub use events::{AgentEvent, Change, ProseMode};
pub use review::{REPORT_REMARKS, REVIEW_SKILL};
pub use run::{Agent, RunRequest};
pub use skills::{Skill, SkillInfo, SkillRegistry};
pub use tools::{APPEND_TO_CHAPTER, OFFER_DIRECTIONS, WRITE_CHAPTER, changes_book};
