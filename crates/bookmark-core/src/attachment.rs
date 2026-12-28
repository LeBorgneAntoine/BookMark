//! Files the author gives with a request.

use serde::{Deserialize, Serialize};

use crate::id::{DocumentId, ImageId};

/// A file as it is remembered: its name, and where the book keeps what was in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Content {
    /// One of the pictures of the book, which can also be printed in it.
    Picture(ImageId),
    /// The text of a document, whatever its format was.
    Document(DocumentId),
}

/// What was read in a file, before a book keeps it.
#[derive(Debug, Clone, PartialEq)]
pub enum Given {
    Picture(Vec<u8>),
    Document(String),
}

impl Attachment {
    pub fn picture(&self) -> Option<&ImageId> {
        match &self.content {
            Content::Picture(id) => Some(id),
            Content::Document(_) => None,
        }
    }

    pub fn document(&self) -> Option<&DocumentId> {
        match &self.content {
            Content::Document(id) => Some(id),
            Content::Picture(_) => None,
        }
    }
}
