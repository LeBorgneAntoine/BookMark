//! The library use cases, exercised against real files.

// Helpers outside test functions are not covered by `allow-unwrap-in-tests`.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use bookmark_core::{
    Error, Library,
    attachment::{Attachment, Given},
    book::{Book, BookDetails},
    context::{ContextData, ContextKind},
    conversation::{ConversationEntry, Subject},
    review::{RemarkKind, Suggestion},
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

#[test]
fn a_story_goes_on_part_by_part_and_can_be_undone() {
    use bookmark_core::auto::{Place, WrittenPart};
    let (_dir, library) = library();
    let id = book(&library, "Salt").id;
    let mine = library.create_chapter(&id, "Mine", "", None).unwrap().id;
    library.write_chapter(&id, &mine, "The sea was flat.").unwrap();
    let before = library.start_auto(&id).unwrap();
    assert_eq!(library.book(&id).unwrap().next_part().place, Place::New);

    let next = library.create_chapter(&id, "Next", "", None).unwrap().id;
    let part = |text: &str| WrittenPart { text: text.into(), ..Default::default() };
    library.wish(&id, " Rain ").unwrap();
    library.save_part(&id, &next, &part("One."), true).unwrap();
    library.save_part(&id, &next, &part("Two."), true).unwrap();
    assert_eq!(library.chapter(&id, &next).unwrap().content, "One.\n\nTwo.");
    let now = library.book(&id).unwrap();
    assert_eq!(now.next_part().place, Place::Middle(next));
    assert_eq!((now.auto.wishes, now.chapters[1].word_count), (vec!["Rain".to_owned()], 2));

    // Undoing another change after it was stopped does not start it again.
    let later = library.checkpoint(&id).unwrap();
    library.stop_auto(&id).unwrap();
    library.restore(&id, &later).unwrap();
    assert!(!library.book(&id).unwrap().auto.on);
    library.restore(&id, &before).unwrap();
    assert_eq!(library.book(&id).unwrap().chapters.len(), 1);
}

fn character(name: &str) -> ContextData {
    ContextData {
        kind: ContextKind::Character,
        name: name.into(),
        summary: String::new(),
        details: String::new(),
        pinned: false,
        related: Vec::new(),
        portrait: None,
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

#[test]
fn remarks_are_accepted_taken_back_or_refused() {
    let (_dir, library) = library();
    let b = book(&library, "Remarks");
    let chapter = library.create_chapter(&b.id, "One", "", None).unwrap().id;
    let text = "The sea was flat. She felt fear.\n\nHe waited.";
    library.write_chapter(&b.id, &chapter, text).unwrap();
    let suggest = |quote: &str, replacement: &str| Suggestion {
        kind: RemarkKind::Flat,
        note: String::new(),
        quote: quote.into(),
        replacement: replacement.into(),
    };
    let three = vec![
        suggest("She felt fear.", ""),
        suggest("He waited.", "He left."),
        suggest("flat", "low"),
    ];
    assert_eq!(library.review_chapter(&b.id, &chapter, three).unwrap(), 3);
    let content = || library.chapter(&b.id, &chapter).unwrap().content;
    let open = || -> Vec<_> { library.book(&b.id).unwrap().open_remarks().cloned().collect() };

    let fear = open()[1].clone();
    let correction = library.accept_remark(&b.id, &fear.id).unwrap();
    assert_eq!(content(), "The sea was flat.\n\nHe waited.");
    assert_eq!(library.book(&b.id).unwrap().chapters[0].word_count, 6);
    assert_eq!(open().len(), 2);
    assert!(library.accept_remark(&b.id, &fear.id).is_err(), "already done");
    library.take_back(&b.id, &correction).unwrap();
    assert_eq!(content(), text);
    assert_eq!(open()[1], fear, "back in its place");

    // Not once something else has changed.
    let correction = library.accept_remark(&b.id, &fear.id).unwrap();
    library.refuse_remarks(&b.id, Some(&open()[0].id)).unwrap();
    library.write_chapter(&b.id, &chapter, "The sea was flat.\n\nHe ran.").unwrap();
    assert!(library.take_back(&b.id, &correction).is_err());
    assert!(open().is_empty(), "one is refused, the other has lost its passage");
    assert_eq!(library.book(&b.id).unwrap().remarks.len(), 1);

    library.review_chapter(&b.id, &chapter, vec![suggest("He ran.", "He fell.")]).unwrap();
    library.refuse_remarks(&b.id, None).unwrap();
    assert!(open().is_empty());
    library.delete_chapter(&b.id, &chapter).unwrap();
    assert!(library.book(&b.id).unwrap().remarks.is_empty());
}

#[test]
fn a_portrait_stays_with_its_character() {
    let (_dir, library) = library();
    let id = book(&library, "Salt").id;
    let ada = library.save_context(&id, None, character("Ada")).unwrap();
    let before = library.checkpoint(&id).unwrap();
    library.set_portrait(&id, &ada.id, Some((PNG, " A face ", "painter"))).unwrap();
    let portrait = |library: &Library| library.context(&id).unwrap()[0].data.portrait.clone();
    let drawn = portrait(&library).unwrap();
    let (meta, bytes) = library.image(&id, &drawn).unwrap();
    assert_eq!((&*meta.prompt, &*meta.model, &*bytes), ("A face", "painter", PNG));

    // Neither an edit nor going back to an older text loses it.
    library.save_context(&id, Some(ada.id.clone()), character("Ada Kerr")).unwrap();
    assert_eq!(portrait(&library), Some(drawn.clone()));
    library.restore(&id, &before).unwrap();
    assert_eq!(library.context(&id).unwrap()[0].data.name, "Ada");
    assert_eq!(portrait(&library), Some(drawn));

    library.set_portrait(&id, &ada.id, None).unwrap();
    assert_eq!(portrait(&library), None);
    library.delete_context(&id, &ada.id).unwrap();
    let images = library.book(&id).unwrap().images.len();
    assert!(library.set_portrait(&id, &ada.id, Some((PNG, "", ""))).is_err());
    assert_eq!(library.book(&id).unwrap().images.len(), images);
}

#[test]
fn notes_on_the_cast_do_not_make_a_book_more_recent() {
    use bookmark_core::cast::{Cast, Presence, Scene, Standing};
    let (_dir, library) = library();
    let id = book(&library, "Salt").id;
    let chapter = library.create_chapter(&id, "One", "", None).unwrap().id;
    library.write_chapter(&id, &chapter, "Ada waits.").unwrap();
    let before = library.book(&id).unwrap();
    let standing = Standing { main: true, role: "Keeper".into(), tie: String::new() };
    let present = vec![Presence { name: "Ada".into(), why: "Waits".into(), standing }];
    let cast = Cast::new("Ada waits.", vec![Scene { start: "Ada".into(), present }]).unwrap();
    library.set_cast(&id, &chapter, cast.clone()).unwrap();
    let after = library.book(&id).unwrap();
    assert_eq!(after.updated_at, before.updated_at);
    assert_eq!(after.chapters[0].cast, Some(cast));
}

#[test]
fn documents_live_as_long_as_the_requests_they_came_with() {
    let (dir, library) = library();
    let id = book(&library, "Files").id;
    let give = |name: &str| {
        library.keep_file(&id, name, &Given::Document(format!("In {name}: “é”\r\n"))).unwrap()
    };
    let ask = |files: Vec<Attachment>| {
        let mut asked = ConversationEntry::user("Read this.");
        asked.subject = Some(Subject { files, ..Default::default() });
        library.record_turn(&id, vec![asked, ConversationEntry::assistant("Done.")]).unwrap();
    };
    let read = |file: &Attachment| library.document(&id, file.document().unwrap());

    let first = give("one.txt");
    ask(vec![first.clone()]);
    assert_eq!(read(&first).unwrap(), "In one.txt: “é”\r\n");
    // Sending it again must find it again.
    library.forget_last_turn(&id).unwrap();
    ask(vec![first.clone()]);

    // Something else in the folder is none of its business.
    let stranger = dir.path().join(id.as_str()).join("files").join("mine.txt");
    std::fs::write(&stranger, "Keep").unwrap();
    let last = give("two.txt");
    for _ in 0..99 {
        ask(vec![last.clone()]);
    }
    assert!(read(&first).is_ok());
    ask(vec![last.clone()]);
    assert!(read(&first).is_err(), "its request is no longer remembered");
    assert!(read(&last).is_ok() && stranger.exists());

    library.clear_conversation(&id).unwrap();
    assert!(read(&last).is_err());
    // A book without any file has no folder for them.
    library.clear_conversation(&book(&library, "Other").id).unwrap();
}
