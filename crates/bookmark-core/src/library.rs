//! Use cases on books. The interface and the agents both go through here.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{
    Error, Result,
    attachment::{Attachment, Content, Given},
    auto::{AutoStory, ENDING_PARTS, WrittenPart},
    book::{
        Book, BookDetails, BookSummary, COVER_PALETTES, Chapter, ChapterMeta, Direction, ImageMeta,
        count_words, valid_title,
    },
    cast::Cast,
    context::{ContextData, ContextEntry},
    conversation::{ConversationEntry, Role},
    id::{BookId, ChapterId, CheckpointId, ContextId, DocumentId, ImageId, RemarkId},
    image::ImageFormat,
    passage,
    ports::BookStore,
    review::{Correction, Suggestion},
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

    /// Offers the author ways to go on after the last written chapter.
    pub fn offer_directions(&self, id: &BookId, directions: Vec<Direction>) -> Result<()> {
        self.update(id, |book| book.offer(directions))
    }

    /// Forgets the directions that followed a chapter, because it does not end the same way
    /// any more.
    pub fn withdraw_directions(&self, id: &BookId, chapter: &ChapterId) -> Result<()> {
        self.update(id, |book| {
            book.crossroads.take_if(|crossroads| &crossroads.after == chapter);
            Ok(())
        })
    }

    // Auto story

    /// Lets the story go on by itself, after what is written. Returns a checkpoint to undo
    /// everything that follows.
    pub fn start_auto(&self, id: &BookId) -> Result<CheckpointId> {
        self.update(id, |book| {
            let checkpoint = self.store.create_checkpoint(id)?;
            book.finished = false;
            book.auto = AutoStory { on: true, ..AutoStory::default() };
            Ok(checkpoint)
        })
    }

    pub fn stop_auto(&self, id: &BookId) -> Result<()> {
        self.update(id, |book| {
            book.auto = AutoStory::default();
            Ok(())
        })
    }

    /// Something the author would like to happen in the next pages.
    pub fn wish(&self, id: &BookId, wish: &str) -> Result<()> {
        self.update(id, |book| {
            let wish = wish.trim();
            if !wish.is_empty() {
                book.auto.wishes.push(wish.to_owned());
            }
            Ok(())
        })
    }

    /// Has a story that goes on by itself come to its end.
    pub fn end_auto(&self, id: &BookId) -> Result<()> {
        self.update(id, |book| {
            book.auto.ending = book.auto.ending.or(Some(ENDING_PARTS));
            Ok(())
        })
    }

    /// Adds a part to the story, and prepares the next one. See [`Book::next_part`].
    pub fn save_part(
        &self,
        book: &BookId,
        chapter: &ChapterId,
        part: &WrittenPart,
        complete: bool,
    ) -> Result<()> {
        self.update(book, |b| {
            // The place of this part depends on what the chapter was before it.
            b.advance(chapter, part, complete);
            let content = self.store.load_chapter(book, chapter)?;
            let content = passage::append_block(&content, &part.text.replace("\r\n", "\n"));
            let meta = b.chapter_mut(chapter)?;
            meta.word_count = count_words(&content);
            if !part.summary.trim().is_empty() {
                meta.summary = part.summary.trim().to_owned();
            }
            b.crossroads = None;
            self.store.save_chapter(book, chapter, &content)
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
            b.settle_remarks(chapter, &content);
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
            b.remarks.retain(|remark| &remark.chapter != chapter);
            self.store.delete_chapter(book, chapter)?;
            Ok(checkpoint)
        })
    }

    // Second reader

    /// Keeps what a reader said about a chapter, in place of its earlier remarks. Returns how
    /// many remarks there are.
    pub fn review_chapter(
        &self,
        book: &BookId,
        chapter: &ChapterId,
        suggestions: Vec<Suggestion>,
    ) -> Result<usize> {
        self.update(book, |b| {
            let content = self.store.load_chapter(book, chapter)?;
            b.review(chapter, &content, suggestions)
        })
    }

    /// Puts the proposed text in the chapter.
    pub fn accept_remark(&self, book: &BookId, remark: &RemarkId) -> Result<Correction> {
        let remark = self.store.load(book)?.remark(remark)?.clone();
        let (mut before, mut after) = (String::new(), String::new());
        self.edit_chapter(book, &remark.chapter, |current| {
            let range = passage::only(current, &remark.quote)
                .ok_or_else(|| Error::Invalid("the passage has changed".into()))?;
            before = current.to_owned();
            after = passage::replace(current, &range, &remark.replacement);
            Ok(after.clone())
        })?;
        Ok(Correction { remark, before, after })
    }

    /// Undoes an accepted remark, which waits for an answer again. Refused once the chapter
    /// has changed.
    pub fn take_back(&self, book: &BookId, correction: &Correction) -> Result<()> {
        let chapter = &correction.remark.chapter;
        self.edit_chapter(book, chapter, |current| {
            if current == correction.after {
                Ok(correction.before.clone())
            } else {
                Err(Error::Invalid("the chapter has changed".into()))
            }
        })?;
        self.update(book, |b| {
            b.remarks.push(correction.remark.clone());
            b.sort_remarks(&correction.before);
            Ok(())
        })
    }

    /// Leaves the text as it is, for one remark or for all of them.
    pub fn refuse_remarks(&self, book: &BookId, remark: Option<&RemarkId>) -> Result<()> {
        self.update(book, |b| {
            if let Some(id) = remark {
                b.remark(id)?;
            }
            for other in &mut b.remarks {
                other.refused |= remark.is_none_or(|id| &other.id == id);
            }
            Ok(())
        })
    }

    /// Keeps what was noted about the scenes of a chapter. The story is still the same: the
    /// book is no more recent than before.
    pub fn set_cast(&self, book: &BookId, chapter: &ChapterId, cast: Cast) -> Result<()> {
        let _guard = self.guard();
        let mut b = self.store.load(book)?;
        b.chapter_mut(chapter)?.cast = Some(cast);
        self.store.save(&b)
    }

    // Context

    pub fn context(&self, book: &BookId) -> Result<Vec<ContextEntry>> {
        self.store.load_context(book)
    }

    /// Creates an entry, or replaces the one with the given id. A portrait stays with its
    /// character: see [`Self::set_portrait`].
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
            let mut entry = ContextEntry { id: id.unwrap_or_else(ContextId::new), data };
            match entries.iter_mut().find(|e| e.id == entry.id) {
                Some(existing) => {
                    entry.data.portrait = existing.data.portrait.take();
                    *existing = entry.clone();
                }
                None => entries.push(entry.clone()),
            }
            self.store.save_context(book, &entries)?;
            Ok(entry)
        })
    }

    /// Gives an entry a picture with its prompt and the model that drew it, or takes it away.
    pub fn set_portrait(
        &self,
        book: &BookId,
        id: &ContextId,
        picture: Option<(&[u8], &str, &str)>,
    ) -> Result<()> {
        self.update(book, |b| {
            let mut entries = self.store.load_context(book)?;
            // It may have been forgotten while it was being drawn.
            let entry = entries
                .iter_mut()
                .find(|entry| &entry.id == id)
                .ok_or(Error::NotFound { what: "context entry" })?;
            entry.data.portrait = match picture {
                Some((bytes, prompt, model)) => {
                    let image = self.store_image(b, bytes, prompt, model)?;
                    Some(image.id)
                }
                None => None,
            };
            self.store.save_context(book, &entries)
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
        self.update(book, |b| self.store_image(b, bytes, prompt, model))
    }

    fn store_image(
        &self,
        book: &mut Book,
        bytes: &[u8],
        prompt: &str,
        model: &str,
    ) -> Result<ImageMeta> {
        let format = ImageFormat::sniff(bytes)?;
        let meta = ImageMeta {
            id: ImageId::new(),
            media_type: format.media_type().into(),
            prompt: prompt.trim().into(),
            model: model.into(),
        };
        self.store.save_image(&book.id, &meta.id, format, bytes)?;
        book.images.push(meta.clone());
        Ok(meta)
    }

    /// Keeps a file the author gives with a request.
    pub fn keep_file(&self, book: &BookId, name: &str, given: &Given) -> Result<Attachment> {
        let content = match given {
            Given::Picture(bytes) => Content::Picture(self.add_image(book, bytes, "", "")?.id),
            Given::Document(text) => {
                let id = DocumentId::new();
                let _guard = self.guard();
                self.store.save_document(book, &id, text)?;
                Content::Document(id)
            }
        };
        Ok(Attachment { name: name.into(), content })
    }

    pub fn document(&self, book: &BookId, document: &DocumentId) -> Result<String> {
        self.store.load_document(book, document)
    }

    /// Forgets the documents no request speaks of any more. Pictures stay: the book may
    /// show them.
    fn forget_documents(&self, book: &BookId, conversation: &[ConversationEntry]) -> Result<()> {
        let files = conversation.iter().flat_map(ConversationEntry::files);
        let kept: Vec<_> = files.filter_map(Attachment::document).cloned().collect();
        self.store.keep_documents(book, &kept)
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
        self.store.save_conversation(book, &entries)?;
        if excess > 0 {
            self.forget_documents(book, &entries)?;
        }
        Ok(())
    }

    /// Forgets the last request and its answer, before the request is sent again.
    pub fn forget_last_turn(&self, book: &BookId) -> Result<()> {
        let _guard = self.guard();
        let mut entries = self.store.load_conversation(book)?;
        let asked = entries.iter().rposition(|entry| entry.role == Role::User);
        entries.truncate(asked.unwrap_or_default());
        self.store.save_conversation(book, &entries)
    }

    pub fn clear_conversation(&self, book: &BookId) -> Result<()> {
        let _guard = self.guard();
        self.store.save_conversation(book, &[])?;
        self.forget_documents(book, &[])
    }

    pub fn checkpoint(&self, book: &BookId) -> Result<CheckpointId> {
        let _guard = self.guard();
        self.store.create_checkpoint(book)
    }

    /// Restores a checkpoint and returns one of the state it replaced. The turn it belongs to
    /// keeps that one, so what has been undone can be put back.
    pub fn restore(&self, book: &BookId, checkpoint: &CheckpointId) -> Result<CheckpointId> {
        let _guard = self.guard();
        let Book { images, auto, .. } = self.store.load(book)?;
        let faces = self.store.load_context(book)?;
        let previous = self.store.create_checkpoint(book)?;
        self.store.restore_checkpoint(book, checkpoint)?;
        // A portrait drawn since was paid for, and is not what is being undone.
        let mut entries = self.store.load_context(book)?;
        for entry in entries.iter_mut().filter(|entry| entry.data.portrait.is_none()) {
            let known = faces.iter().find(|known| known.id == entry.id);
            entry.data.portrait = known.and_then(|known| known.data.portrait.clone());
        }
        self.store.save_context(book, &entries)?;
        // Image files are never part of a checkpoint, so keep every known image.
        let mut restored = self.store.load(book)?;
        for image in images {
            if restored.image(&image.id).is_err() {
                restored.images.push(image);
            }
        }
        // Undoing something else must not start it again.
        restored.auto.on &= auto.on;
        restored.touch();
        self.store.save(&restored)?;
        let mut entries = self.store.load_conversation(book)?;
        let turn = entries.iter_mut().find(|e| e.checkpoint.as_ref() == Some(checkpoint));
        if let Some(turn) = turn {
            turn.checkpoint = Some(previous.clone());
            turn.undone = !turn.undone;
            self.store.save_conversation(book, &entries)?;
        }
        Ok(previous)
    }
}
