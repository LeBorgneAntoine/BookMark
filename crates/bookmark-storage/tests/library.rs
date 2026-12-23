//! The library use cases, exercised against real files.

// Helpers outside test functions are not covered by `allow-unwrap-in-tests`.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use bookmark_core::{
    Error, Library,
    book::{Book, BookDetails},
    context::{ContextData, ContextKind},
    conversation::ConversationEntry,
};
use bookmark_storage::FileBookStore;
use tempfile::TempDir;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

fn library() -> (TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    let library = Library::new(Arc::new(FileBookStore::new(dir.path()).unwrap()));
    (dir, library)
}

fn book(library: &Library, title: &str) -> Book {
    library.create_book(BookDetails { title: title.into(), ..Default::default() }).unwrap()
}

fn character(name: &str) -> ContextData {
    ContextData {
        kind: ContextKind::Character,
        name: name.into(),
        summary: String::new(),
        details: String::new(),
        pinned: false,
        related: Vec::new(),
    }
}

#[test]
fn books_are_listed_by_last_change() {
    let (_dir, library) = library();
    let first = book(&library, "First");
    book(&library, "Second");
    library.create_chapter(&first.id, "One", "", None).unwrap();
    let titles: Vec<_> = library.books().unwrap().into_iter().map(|b| b.title).collect();
    assert_eq!(titles, ["First", "Second"]);
}

#[test]
fn a_damaged_book_does_not_hide_the_others() {
    let (dir, library) = library();
    let broken = book(&library, "Broken");
    book(&library, "Fine");
    std::fs::write(dir.path().join(broken.id.as_str()).join("book.json"), "oops").unwrap();
    assert_eq!(library.books().unwrap().len(), 1);
}

#[test]
fn a_book_from_a_newer_version_is_refused_untouched() {
    let (dir, library) = library();
    let b = book(&library, "Future");
    let path = dir.path().join(b.id.as_str()).join("book.json");
    let newer = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\"schemaVersion\": 1", "\"schemaVersion\": 99");
    std::fs::write(&path, &newer).unwrap();
    assert!(matches!(library.book(&b.id), Err(Error::NewerSchema)));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
}

#[test]
fn writing_a_chapter_updates_its_word_count() {
    let (_dir, library) = library();
    let b = book(&library, "Words");
    let chapter = library.create_chapter(&b.id, "One", "", None).unwrap();
    library.write_chapter(&b.id, &chapter.id, "It was late.\r\n\r\nVery late.").unwrap();
    assert_eq!(library.book(&b.id).unwrap().chapters[0].word_count, 5);
    assert_eq!(library.chapter(&b.id, &chapter.id).unwrap().content, "It was late.\n\nVery late.");
}

#[test]
fn trashed_books_stay_on_disk() {
    let (dir, library) = library();
    let b = book(&library, "Gone");
    library.trash_book(&b.id).unwrap();
    assert!(library.books().unwrap().is_empty());
    assert!(dir.path().join(".trash").join(b.id.as_str()).join("book.json").exists());
}

#[test]
fn deleting_a_chapter_can_be_undone() {
    let (_dir, library) = library();
    let b = book(&library, "Undo");
    let chapter = library.create_chapter(&b.id, "One", "", None).unwrap();
    library.write_chapter(&b.id, &chapter.id, "Precious.").unwrap();
    let checkpoint = library.delete_chapter(&b.id, &chapter.id).unwrap();
    assert!(library.book(&b.id).unwrap().chapters.is_empty());
    library.restore(&b.id, &checkpoint).unwrap();
    assert_eq!(library.chapter(&b.id, &chapter.id).unwrap().content, "Precious.");
}

#[test]
fn restoring_can_itself_be_undone_and_keeps_images() {
    let (_dir, library) = library();
    let b = book(&library, "Twice");
    let chapter = library.create_chapter(&b.id, "One", "", None).unwrap();
    library.write_chapter(&b.id, &chapter.id, "before").unwrap();
    let checkpoint = library.checkpoint(&b.id).unwrap();
    library.write_chapter(&b.id, &chapter.id, "after").unwrap();
    library.save_context(&b.id, None, character("Ada")).unwrap();
    let image = library.add_image(&b.id, PNG, "a lamp", "test").unwrap();

    let undo = library.restore(&b.id, &checkpoint).unwrap();
    assert_eq!(library.chapter(&b.id, &chapter.id).unwrap().content, "before");
    assert!(library.context(&b.id).unwrap().is_empty());
    assert_eq!(library.image(&b.id, &image.id).unwrap().1, PNG);

    library.restore(&b.id, &undo).unwrap();
    assert_eq!(library.chapter(&b.id, &chapter.id).unwrap().content, "after");
    assert_eq!(library.context(&b.id).unwrap().len(), 1);
}

#[test]
fn deleting_context_removes_links_to_it() {
    let (_dir, library) = library();
    let b = book(&library, "Links");
    let ada = library.save_context(&b.id, None, character("Ada")).unwrap();
    let mut data = character("Ada and Tom");
    data.related = vec![ada.id.clone()];
    library.save_context(&b.id, None, data).unwrap();
    library.delete_context(&b.id, &ada.id).unwrap();
    let left = library.context(&b.id).unwrap();
    assert_eq!(left.len(), 1);
    assert!(left[0].data.related.is_empty());
}

#[test]
fn covers_must_belong_to_the_book() {
    let (_dir, library) = library();
    let (a, b) = (book(&library, "A"), book(&library, "B"));
    let image = library.add_image(&a.id, PNG, "", "").unwrap();
    assert!(library.set_cover(&b.id, Some(image.id.clone()), None).is_err());
    assert_eq!(
        library.set_cover(&a.id, Some(image.id.clone()), None).unwrap().cover.image,
        Some(image.id)
    );
}

#[test]
fn the_conversation_is_kept_with_the_book() {
    let (_dir, library) = library();
    let b = book(&library, "Talk");
    library.record_turn(&b.id, vec![ConversationEntry::user("hi")]).unwrap();
    assert_eq!(library.conversation(&b.id).unwrap()[0].text, "hi");
    library.clear_conversation(&b.id).unwrap();
    assert!(library.conversation(&b.id).unwrap().is_empty());
}
