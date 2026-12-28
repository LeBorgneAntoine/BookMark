//! One folder per book:
//!
//! ```text
//! <library>/<book id>/book.json          manifest
//!                     chapters/<id>.md   prose, in Markdown
//!                     context.json       story bible
//!                     conversation.json  exchange with the agents
//!                     images/<id>.png    cover and illustrations
//!                     files/<id>.txt     text of the documents the author gave
//!                     history/<id>/      checkpoints
//! <library>/.trash/                      deleted books
//! ```

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use bookmark_core::{
    Error, Result,
    book::{Book, SCHEMA_VERSION},
    context::ContextEntry,
    conversation::ConversationEntry,
    id::{BookId, ChapterId, CheckpointId, DocumentId, ImageId},
    image::ImageFormat,
    ports::BookStore,
};

use crate::atomic;

const MANIFEST: &str = "book.json";
const CONTEXT: &str = "context.json";
const CONVERSATION: &str = "conversation.json";
const CHAPTERS: &str = "chapters";
const DOCUMENTS: &str = "files";
const MAX_CHECKPOINTS: usize = 30;

pub struct FileBookStore {
    root: PathBuf,
}

impl FileBookStore {
    pub fn new(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root).map_err(Error::storage)?;
        Ok(Self { root })
    }

    fn dir(&self, book: &BookId) -> PathBuf {
        self.root.join(book.as_str())
    }

    fn chapter_path(&self, book: &BookId, chapter: &ChapterId) -> PathBuf {
        self.dir(book).join(CHAPTERS).join(format!("{chapter}.md"))
    }

    fn image_path(&self, book: &BookId, image: &ImageId, format: ImageFormat) -> PathBuf {
        self.dir(book).join("images").join(format!("{image}.{}", format.extension()))
    }

    fn document_path(&self, book: &BookId, document: &DocumentId) -> PathBuf {
        self.dir(book).join(DOCUMENTS).join(format!("{document}.txt"))
    }

    fn history_dir(&self, book: &BookId) -> PathBuf {
        self.dir(book).join("history")
    }

    fn prune_checkpoints(&self, book: &BookId) -> Result<()> {
        let mut checkpoints: Vec<(SystemTime, PathBuf)> = fs::read_dir(self.history_dir(book))
            .map_err(Error::storage)?
            .filter_map(|entry| {
                let entry = entry.ok()?;
                Some((entry.metadata().ok()?.modified().ok()?, entry.path()))
            })
            .collect();
        checkpoints.sort();
        let excess = checkpoints.len().saturating_sub(MAX_CHECKPOINTS);
        for (_, path) in checkpoints.drain(..excess) {
            fs::remove_dir_all(path).map_err(Error::storage)?;
        }
        Ok(())
    }
}

impl BookStore for FileBookStore {
    /// Skips folders that cannot be read, so one damaged book never hides the others.
    fn list(&self) -> Result<Vec<Book>> {
        let entries = fs::read_dir(&self.root).map_err(Error::storage)?;
        Ok(entries
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<BookId>().ok())
            .filter_map(|id| {
                self.load(&id)
                    .inspect_err(|error| tracing::warn!(%id, %error, "skipping unreadable book"))
                    .ok()
            })
            .collect())
    }

    fn load(&self, id: &BookId) -> Result<Book> {
        let raw: serde_json::Value = atomic::read_json(&self.dir(id).join(MANIFEST), "book")?;
        // Future format changes migrate `raw` here, one version at a time.
        let version = raw.get("schemaVersion").and_then(serde_json::Value::as_u64).unwrap_or(0);
        if version > u64::from(SCHEMA_VERSION) {
            return Err(Error::NewerSchema);
        }
        serde_json::from_value(raw).map_err(Error::storage)
    }

    fn save(&self, book: &Book) -> Result<()> {
        atomic::write_json(&self.dir(&book.id).join(MANIFEST), book)
    }

    fn trash(&self, id: &BookId) -> Result<()> {
        let source = self.dir(id);
        if !source.exists() {
            return Err(Error::NotFound { what: "book" });
        }
        let trash = self.root.join(".trash");
        fs::create_dir_all(&trash).map_err(Error::storage)?;
        fs::rename(source, trash.join(id.as_str())).map_err(Error::storage)
    }

    fn load_chapter(&self, book: &BookId, chapter: &ChapterId) -> Result<String> {
        let bytes = atomic::read(&self.chapter_path(book, chapter), "chapter")?;
        Ok(String::from_utf8_lossy(&bytes).replace("\r\n", "\n"))
    }

    fn save_chapter(&self, book: &BookId, chapter: &ChapterId, content: &str) -> Result<()> {
        atomic::write(&self.chapter_path(book, chapter), content.as_bytes())
    }

    fn delete_chapter(&self, book: &BookId, chapter: &ChapterId) -> Result<()> {
        fs::remove_file(self.chapter_path(book, chapter)).map_err(Error::storage)
    }

    fn load_context(&self, book: &BookId) -> Result<Vec<ContextEntry>> {
        atomic::read_json_or_default(&self.dir(book).join(CONTEXT))
    }

    fn save_context(&self, book: &BookId, entries: &[ContextEntry]) -> Result<()> {
        atomic::write_json(&self.dir(book).join(CONTEXT), entries)
    }

    fn load_conversation(&self, book: &BookId) -> Result<Vec<ConversationEntry>> {
        atomic::read_json_or_default(&self.dir(book).join(CONVERSATION))
    }

    fn save_conversation(&self, book: &BookId, entries: &[ConversationEntry]) -> Result<()> {
        atomic::write_json(&self.dir(book).join(CONVERSATION), entries)
    }

    fn load_image(&self, book: &BookId, image: &ImageId, format: ImageFormat) -> Result<Vec<u8>> {
        atomic::read(&self.image_path(book, image, format), "image")
    }

    fn save_image(
        &self,
        book: &BookId,
        image: &ImageId,
        format: ImageFormat,
        bytes: &[u8],
    ) -> Result<()> {
        atomic::write(&self.image_path(book, image, format), bytes)
    }

    fn load_document(&self, book: &BookId, document: &DocumentId) -> Result<String> {
        let bytes = atomic::read(&self.document_path(book, document), "document")?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn save_document(&self, book: &BookId, document: &DocumentId, text: &str) -> Result<()> {
        atomic::write(&self.document_path(book, document), text.as_bytes())
    }

    fn keep_documents(&self, book: &BookId, documents: &[DocumentId]) -> Result<()> {
        // Most books have none.
        let Ok(files) = fs::read_dir(self.dir(book).join(DOCUMENTS)) else { return Ok(()) };
        for path in files.filter_map(|file| Some(file.ok()?.path())) {
            let id = path.file_stem().and_then(|name| name.to_str()?.parse::<DocumentId>().ok());
            // Only what this store has written.
            if id.is_some_and(|id| !documents.contains(&id)) {
                fs::remove_file(path).map_err(Error::storage)?;
            }
        }
        Ok(())
    }

    fn create_checkpoint(&self, book: &BookId) -> Result<CheckpointId> {
        let id = CheckpointId::new();
        let target = self.history_dir(book).join(id.as_str());
        copy_state(&self.dir(book), &target)?;
        self.prune_checkpoints(book)?;
        Ok(id)
    }

    /// Chapters written after the checkpoint stay on disk, unreferenced: nothing is lost
    /// if the restore is interrupted.
    fn restore_checkpoint(&self, book: &BookId, checkpoint: &CheckpointId) -> Result<()> {
        let source = self.history_dir(book).join(checkpoint.as_str());
        if !source.exists() {
            return Err(Error::NotFound { what: "checkpoint" });
        }
        if !source.join(CONTEXT).exists() {
            atomic::write(&self.dir(book).join(CONTEXT), b"[]")?;
        }
        copy_state(&source, &self.dir(book))
    }
}

/// Copies chapters first and the manifest last, since the manifest refers to them.
fn copy_state(from: &Path, to: &Path) -> Result<()> {
    if let Ok(chapters) = fs::read_dir(from.join(CHAPTERS)) {
        for entry in chapters {
            let entry = entry.map_err(Error::storage)?;
            let bytes = atomic::read(&entry.path(), "chapter")?;
            atomic::write(&to.join(CHAPTERS).join(entry.file_name()), &bytes)?;
        }
    }
    for name in [CONTEXT, MANIFEST] {
        let source = from.join(name);
        if source.exists() {
            atomic::write(&to.join(name), &atomic::read(&source, "book")?)?;
        }
    }
    Ok(())
}
