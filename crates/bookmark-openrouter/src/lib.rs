//! OpenRouter implementation of the text and image ports.
//!
//! API reference: <https://openrouter.ai/docs/api-reference/overview>

mod catalog;
mod chat;
mod client;
mod images;
mod search;
mod sse;
mod usage;

pub use client::OpenRouter;
