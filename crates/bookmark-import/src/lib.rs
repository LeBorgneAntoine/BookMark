//! Reads the files an author gives to the AI.
//!
//! Everything comes out as one of two things: a picture small enough to be sent, or plain
//! text. What a file is comes from what is in it, never from its name.
//!
//! It only works on bytes: the caller reads the file and keeps what was found.

mod archive;
mod markup;
mod picture;
mod text;

use std::panic::{AssertUnwindSafe, catch_unwind};

pub use bookmark_core::attachment::Given;
use thiserror::Error;

/// Largest file worth opening.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;
/// Longest text kept: about ten long novels.
const MAX_TEXT: usize = 8 * 1024 * 1024;

/// Why there is nothing to take from a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Unreadable {
    #[error("this kind of file cannot be read")]
    Unknown,
    #[error("the file is too large")]
    TooLarge,
    #[error("there is no text in the file")]
    Empty,
    #[error("the file is damaged or protected")]
    Damaged,
}

/// Takes what can be shown to a model out of a file.
pub fn read(bytes: &[u8]) -> Result<Given, Unreadable> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(Unreadable::TooLarge);
    }
    let text = if bytes.starts_with(b"%PDF-") {
        pdf(bytes)?
    } else if bytes.starts_with(b"PK\x03\x04") {
        archive::text(bytes)?
    } else if let Some(text) = text::decode(bytes) {
        text
    } else {
        return picture::prepare(bytes).map(Given::Picture);
    };
    let text = text::tidy(&text);
    match text.len() {
        0 => Err(Unreadable::Empty),
        length if length > MAX_TEXT => Err(Unreadable::TooLarge),
        _ => Ok(Given::Document(text)),
    }
}

/// A scanned document has pages but no text.
fn pdf(bytes: &[u8]) -> Result<String, Unreadable> {
    // The library panics on some of the odd files that are found in the wild.
    let read = catch_unwind(AssertUnwindSafe(|| pdf_extract::extract_text_from_mem(bytes)));
    read.map_err(|_| Unreadable::Damaged)?.map_err(|_| Unreadable::Damaged)
}
