//! Turns a book into files others can read.
//!
//! - [`epub`]: the text itself, which e-readers lay out again to fit their screen.
//! - [`pdf`]: the pages of the application, exactly, to print or to read on a computer.
//!
//! Both only make bytes: the caller gathers the book and writes the file.

mod epub;
mod pdf;
mod picture;
mod xhtml;

use bookmark_core::id::BookId;
use jiff::Timestamp;

pub use epub::{EpubBook, EpubChapter, epub};
pub use pdf::{PdfBook, PdfPage, pdf};
pub use picture::cover;

/// What libraries and catalogues show.
#[derive(Debug, Clone)]
pub struct Info {
    pub id: BookId,
    pub title: String,
    pub author: String,
    pub genre: String,
    /// BCP 47 tag.
    pub language: String,
    pub modified: Timestamp,
    /// A JPEG, see [`cover`].
    pub cover: Vec<u8>,
}
