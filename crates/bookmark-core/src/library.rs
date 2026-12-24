//! Use cases on books. The interface and the agents both go through here.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{
    Result,
    book::{
        Book, BookDetails, BookSummary, COVER_PALETTES, Chapter, ChapterMeta, ImageMeta,
        count_words, valid_title,
    },
    context::{ContextData, ContextEntry},
    conversation::ConversationEntry,
    id::{BookId, ChapterId, CheckpointId, ContextId, ImageId},
    image::ImageFormat,
    ports::BookStore,
};

const MAX_CONVERSATION_ENTRIES: usize = 200;

pub struct Library {
    store: Arc<dyn BookStore>,
    /// Every change is a read-modify-write of small files, so one lock is enough.
    lock: Mutex<()>,
}

impl Library {
    pub fn new(store: Arc<dyn BookStore>) -> Self {
        Self { store, lock: Mutex::new(()) }
    }

    fn guard(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update<T>(&self, id: &BookId, change: impl FnOnce(&mut Book) -> Result<T>) -> Result<T> {
        let _guard = self.guard();
        let mut book = self.store.load(id)?;
        let value = change(&mut book)?;
        book.touch();
        self.store.save(&book)?;
        Ok(value)
    }

    // Books

    /// Most recently edited first.
    pub fn books(&self) -> Result<Vec<BookSummary>> {
        let mut books: Vec<_> = self.store.list()?.iter().map(Book::summary).collect();
        books.sort_by_key(|book| std::cmp::Reverse(book.updated_at));
        Ok(books)
    }

    pub fn book(&self, id: &BookId) -> Result<Book> {
        self.store.load(id)
    }

    pub fn create_book(&self, details: BookDetails) -> Result<Book> {
        let _guard = self.guard();
        let palette = (self.store.list()?.len() % usize::from(COVER_PALETTES)) as u8;
        let book = Book::new(details, palette)?;
        self.store.save(&book)?;
        Ok(book)
    }

    pub fn update_details(&self, id: &BookId, details: BookDetails) -> Result<Book> {
        let details = details.normalized()?;
        self.update(id, |book| {
            book.details = details;
            Ok(book.clone())
        })
    }

    /// Whether the story ends with its last chapter.
    pub fn set_finished(&self, id: &BookId, finished: bool) -> Result<()> {
        self.update(id, |book| {
            book.finished = finished;
            Ok(())
        })
    }

    pub fn trash_book(&self, id: &BookId) -> Result<()> {
        let _guard = self.guard();
        self.store.trash(id)
    }

    // Chapters

    pub fn chapter(&self, book: &BookId, chapter: &ChapterId) -> Result<Chapter> {
        Ok(Chapter { id: chapter.clone(), content: self.store.load_chapter(book, chapter)? })
    }

    pub fn chapters(&self, book: &BookId) -> Result<Vec<Chapter>> {
        self.store.load(book)?.chapters.iter().map(|meta| self.chapter(book, &meta.id)).collect()
    }

    pub fn create_chapter(
        &self,
        book: &BookId,
        title: &str,
        summary: &str,
        position: Option<usize>,
    ) -> Result<ChapterMeta> {
        self.update(book, |b| {
            let chapter = b.insert_chapter(title, summary, position)?;
            self.store.save_chapter(book, &chapter.id, "")?;
            Ok(chapter)
        })
    }

    pub fn update_chapter(
        &self,
        book: &BookId,
        chapter: &ChapterId,
        title: Option<&str>,
        summary: Option<&str>,
    ) -> Result<ChapterMeta> {
        self.update(book, |b| {
            let meta = b.chapter_mut(chapter)?;
            if let Some(title) = title {
                meta.title = valid_title(title)?;
            }
            if let Some(summary) = summary {
                meta.summary = summary.trim().to_owned();
            }
            Ok(meta.clone())
        })
    }

    pub fn write_chapter(&self, book: &BookId, chapter: &ChapterId, content: &str) -> Result<()> {
        self.edit_chapter(book, chapter, |_| Ok(content.to_owned()))
    }

    /// Rewrites a chapter from its current content, atomically.
    pub fn edit_chapter(
        &self,
        book: &BookId,
        chapter: &ChapterId,
        edit: impl FnOnce(&str) -> Result<String>,
    ) -> Result<()> {
        self.update(book, |b| {
            let meta = b.chapter_mut(chapter)?;
            let content = edit(&self.store.load_chapter(book, chapter)?)?.replace("\r\n", "\n");
            meta.word_count = count_words(&content);
            self.store.save_chapter(book, chapter, &content)
        })
    }

    pub fn move_chapter(&self, book: &BookId, chapter: &ChapterId, position: usize) -> Result<()> {
        self.update(book, |b| b.move_chapter(chapter, position))
    }

    /// Takes a checkpoint first, so a deletion can be undone.
    pub fn delete_chapter(&self, book: &BookId, chapter: &ChapterId) -> Result<CheckpointId> {
        self.update(book, |b| {
            b.chapter(chapter)?;
            let checkpoint = self.store.create_checkpoint(book)?;
            b.chapters.retain(|c| &c.id != chapter);
            self.store.delete_chapter(book, chapter)?;
            Ok(checkpoint)
        })
    }

    // Context

    pub fn context(&self, book: &BookId) -> Result<Vec<ContextEntry>> {
        self.store.load_context(book)
    }

    /// Creates an entry, or replaces the one with the given id.
    pub fn save_context(
        &self,
        book: &BookId,
        id: Option<ContextId>,
        data: ContextData,
    ) -> Result<ContextEntry> {
        let mut data = data.normalized()?;
        self.update(book, |_| {
            let mut entries = self.store.load_context(book)?;
            data.related.retain(|r| Some(r) != id.as_ref() && entries.iter().any(|e| &e.id == r));
            let entry = ContextEntry { id: id.unwrap_or_else(ContextId::new), data };
            match entries.iter_mut().find(|e| e.id == entry.id) {
                Some(existing) => *existing = entry.clone(),
                None => entries.push(entry.clone()),
            }
            self.store.save_context(book, &entries)?;
            Ok(entry)
        })
    }

    pub fn delete_context(&self, book: &BookId, id: &ContextId) -> Result<()> {
        self.update(book, |_| {
            let mut entries = self.store.load_context(book)?;
            entries.retain(|e| &e.id != id);
            for entry in &mut entries {
                entry.data.related.retain(|r| r != id);
            }
            self.store.save_context(book, &entries)
        })
    }

    // Images

    pub fn add_image(
        &self,
        book: &BookId,
        bytes: &[u8],
        prompt: &str,
        model: &str,
    ) -> Result<ImageMeta> {
        let format = ImageFormat::sniff(bytes)?;
        self.update(book, |b| {
            let meta = ImageMeta {
                id: ImageId::new(),
                media_type: format.media_type().into(),
                prompt: prompt.trim().into(),
                model: model.into(),
            };
            self.store.save_image(book, &meta.id, format, bytes)?;
            b.images.push(meta.clone());
            Ok(meta)
        })
    }

    pub fn image(&self, book: &BookId, image: &ImageId) -> Result<(ImageMeta, Vec<u8>)> {
        let meta = self.store.load(book)?.image(image)?.clone();
        let format = ImageFormat::from_media_type(&meta.media_type)?;
        let bytes = self.store.load_image(book, image, format)?;
        Ok((meta, bytes))
    }

    /// Uses one of the book's images as its cover, or goes back to the generated one.
    pub fn set_cover(
        &self,
        book: &BookId,
        image: Option<ImageId>,
        palette: Option<u8>,
    ) -> Result<Book> {
        self.update(book, |b| {
            if let Some(id) = &image {
                b.image(id)?;
            }
            b.cover.image = image;
            if let Some(palette) = palette {
                b.cover.palette = palette % COVER_PALETTES;
            }
            Ok(b.clone())
        })
    }

    // Conversation and history

    pub fn conversation(&self, book: &BookId) -> Result<Vec<ConversationEntry>> {
        self.store.load_conversation(book)
    }

    pub fn record_turn(&self, book: &BookId, turn: Vec<ConversationEntry>) -> Result<()> {
        let _guard = self.guard();
        let mut entries = self.store.load_conversation(book)?;
        entries.extend(turn);
        let excess = entries.len().saturating_sub(MAX_CONVERSATION_ENTRIES);
        entries.drain(..excess);
        self.store.save_conversation(book, &entries)
    }

    pub fn clear_conversation(&self, book: &BookId) -> Result<()> {
        let _guard = self.guard();
        self.store.save_conversation(book, &[])
    }

    pub fn checkpoint(&self, book: &BookId) -> Result<CheckpointId> {
        let _guard = self.guard();
        self.store.create_checkpoint(book)
    }

    /// Restores a checkpoint and returns one of the state it replaced.
    pub fn restore(&self, book: &BookId, checkpoint: &CheckpointId) -> Result<CheckpointId> {
        let _guard = self.guard();
        let images = self.store.load(book)?.images;
        let previous = self.store.create_checkpoint(book)?;
        self.store.restore_checkpoint(book, checkpoint)?;
        // Image files are never part of a checkpoint, so keep every known image.
        let mut restored = self.store.load(book)?;
        for image in images {
            if restored.image(&image.id).is_err() {
                restored.images.push(image);
            }
        }
        restored.touch();
        self.store.save(&restored)?;
        // What has been undone is no longer offered to be undone.
        let mut entries = self.store.load_conversation(book)?;
        let mut spent = false;
        for entry in &mut entries {
            if entry.checkpoint.as_ref() == Some(checkpoint) {
                entry.checkpoint = None;
                spent = true;
            }
        }
        if spent {
            self.store.save_conversation(book, &entries)?;
        }
        Ok(previous)
    }
}
