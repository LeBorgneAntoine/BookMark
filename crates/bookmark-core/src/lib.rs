//! Domain model, business rules and ports of BookMark.
//!
//! This crate performs no I/O. Everything that touches the disk, the network or
//! the operating system sits behind a trait in [`ports`] or [`ai`].

pub mod ai;
pub mod attachment;
pub mod auto;
pub mod book;
pub mod cast;
pub mod context;
pub mod conversation;
pub mod error;
pub mod id;
pub mod image;
pub mod library;
pub mod passage;
pub mod ports;
pub mod review;
pub mod settings;
pub mod spending;

pub use error::{Error, Result};
pub use library::Library;
