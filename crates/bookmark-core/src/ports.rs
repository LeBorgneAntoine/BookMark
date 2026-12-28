//! Interfaces the infrastructure crates implement.

use crate::{
    Result,
    book::Book,
    context::ContextEntry,
    conversation::ConversationEntry,
    id::{BookId, ChapterId, CheckpointId, DocumentId, ImageId},
    image::ImageFormat,
    settings::Settings,
    spending::Expense,
};

/// Persistence of books. Implementations only store and load: the rules live in
/// [`crate::Library`], which also serialises concurrent changes.
pub trait BookStore: Send + Sync {
    fn list(&self) -> Result<Vec<Book>>;
    fn load(&self, id: &BookId) -> Result<Book>;
    /// Creates or replaces the book's manifest.
    fn save(&self, book: &Book) -> Result<()>;
    /// Moves the book out of the library. It must stay recoverable.
    fn trash(&self, id: &BookId) -> Result<()>;

    fn load_chapter(&self, book: &BookId, chapter: &ChapterId) -> Result<String>;
    fn save_chapter(&self, book: &BookId, chapter: &ChapterId, content: &str) -> Result<()>;
    fn delete_chapter(&self, book: &BookId, chapter: &ChapterId) -> Result<()>;

    fn load_context(&self, book: &BookId) -> Result<Vec<ContextEntry>>;
    fn save_context(&self, book: &BookId, entries: &[ContextEntry]) -> Result<()>;

    fn load_conversation(&self, book: &BookId) -> Result<Vec<ConversationEntry>>;
    fn save_conversation(&self, book: &BookId, entries: &[ConversationEntry]) -> Result<()>;

    fn load_image(&self, book: &BookId, image: &ImageId, format: ImageFormat) -> Result<Vec<u8>>;
    fn save_image(
        &self,
        book: &BookId,
        image: &ImageId,
        format: ImageFormat,
        bytes: &[u8],
    ) -> Result<()>;

    /// The text of a document the author gave.
    fn load_document(&self, book: &BookId, document: &DocumentId) -> Result<String>;
    fn save_document(&self, book: &BookId, document: &DocumentId, text: &str) -> Result<()>;
    /// Deletes every document but these.
    fn keep_documents(&self, book: &BookId, documents: &[DocumentId]) -> Result<()>;

    /// Copies the manifest, chapters and context so they can be restored.
    fn create_checkpoint(&self, book: &BookId) -> Result<CheckpointId>;
    fn restore_checkpoint(&self, book: &BookId, checkpoint: &CheckpointId) -> Result<()>;
}

pub trait SettingsStore: Send + Sync {
    fn load(&self) -> Result<Settings>;
    fn save(&self, settings: &Settings) -> Result<()>;
}

/// The record of what requests cost.
pub trait ExpenseStore: Send + Sync {
    fn load(&self) -> Result<Vec<Expense>>;
    fn add(&self, expenses: &[Expense]) -> Result<()>;
}

/// Keeps the API key in the operating system's credential vault.
pub trait SecretStore: Send + Sync {
    fn api_key(&self) -> Result<Option<String>>;
    fn set_api_key(&self, key: &str) -> Result<()>;
    fn delete_api_key(&self) -> Result<()>;
}
