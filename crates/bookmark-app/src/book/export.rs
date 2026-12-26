//! Saving a book as a file that others can open.

use std::{path::Path, sync::Arc};

use bookmark_core::{
    Error, Library, Result,
    book::{Book, BookSummary},
};
use bookmark_export::{EpubBook, EpubChapter, Info, PdfBook, PdfPage, cover, epub, pdf};
use bookmark_typeset::{Cover, PageStyle, RgbaImage, Typesetter, parse};
use directories::UserDirs;
use gpui::{App, AppContext as _, Window};
use gpui_component::{Sizable as _, WindowExt as _, button::Button, notification::Notification};

use super::{
    closing::Closing,
    layout::{Composer, Manuscript},
};
use crate::{
    dialogs::report,
    i18n::supported,
    preferences::{book_style, settings},
    services::services,
    tr,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// For e-readers and phones.
    Epub,
    /// To print, or to read on a computer.
    Pdf,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Pdf => "pdf",
        }
    }
}

/// Asks where to save a book, then saves it there.
pub fn export(book: &BookSummary, format: Format, window: &mut Window, cx: &mut App) {
    let folder = UserDirs::new()
        .and_then(|user| Some(user.document_dir()?.to_owned()))
        .unwrap_or_else(|| services(cx).paths.library.clone());
    let name = format!("{}.{}", file_name(&book.title), format.extension());
    let chosen = cx.prompt_for_new_path(&folder, Some(&name));
    let id = book.id.clone();
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(mut path))) = chosen.await else { return };
            if path.extension().is_none() {
                path.set_extension(format.extension());
            }
            let Ok(work) = cx.update(|_, cx| {
                let (library, settings) = (services(cx).library.clone(), settings(cx).clone());
                let path = path.clone();
                cx.background_spawn(async move {
                    let book = library.book(&id)?;
                    let style = book_style(&settings, &book.details);
                    save(&path, &make(&library, book, &style, format)?)
                })
            }) else {
                return;
            };
            let result = work.await;
            let _ = cx.update(|window, cx| match result {
                Ok(()) => {
                    let done = Notification::success(tr!("export.done"))
                        .action(move |_, _, cx| {
                            let path = path.clone();
                            Button::new("show").small().label(tr!("export.show")).on_click(
                                cx.listener(move |message, _, window, cx| {
                                    cx.reveal_path(&path);
                                    message.dismiss(window, cx);
                                }),
                            )
                        })
                        .autohide(true);
                    window.push_notification(done, cx);
                }
                Err(error) => {
                    tracing::warn!(%error, "a book could not be exported");
                    report(&error, window, cx);
                }
            });
        })
        .detach();
}

/// Writes next to the file first: a failure must not cost the author the previous one.
fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".part");
    let part = path.with_file_name(name);
    let written = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map_err(Error::storage)
}

/// A title as a file name that Windows accepts.
fn file_name(title: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(100)
        .collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    match name.trim_end_matches('.').trim_end() {
        "" => "BookMark".into(),
        name => name.to_owned(),
    }
}

fn make(
    library: &Arc<Library>,
    mut book: Book,
    style: &PageStyle,
    format: Format,
) -> Result<Vec<u8>> {
    // A chapter that is only planned is not for readers.
    book.chapters.retain(|chapter| chapter.word_count > 0);
    if book.chapters.is_empty() {
        return Err(Error::Invalid("the book has no text".into()));
    }
    let mut contents = Vec::with_capacity(book.chapters.len());
    for chapter in &book.chapters {
        contents.push(library.chapter(&book.id, &chapter.id)?.content.into());
    }
    let ending =
        book.finished.then(|| tr!("page.the_end", locale = supported(&book.details.language)));
    let closing = ending.clone().map(Closing::ending);
    let manuscript = Manuscript::of(&book, closing, |index| Arc::clone(&contents[index]));

    // A typesetter of its own, so the pages on screen never wait for it.
    let mut typesetter = Typesetter::new();
    let mut composer = Composer::new(library.clone(), book.id.clone());
    let picture = cover_picture(library, &book);
    let look = Cover {
        title: &manuscript.title,
        author: &manuscript.author,
        palette: book.cover.palette,
        picture: picture.as_ref(),
        bound: false,
    };
    let info = Info {
        id: book.id.clone(),
        title: manuscript.title.clone(),
        author: manuscript.author.clone(),
        genre: manuscript.genre.clone(),
        language: book.details.language.clone(),
        modified: book.updated_at,
        cover: cover(&mut typesetter, &look)?,
    };
    match format {
        Format::Epub => {
            let blocks: Vec<_> =
                manuscript.chapters.iter().map(|chapter| parse(&chapter.content)).collect();
            let chapters = manuscript.chapters.iter().zip(&blocks);
            let book = EpubBook {
                info,
                contents_heading: manuscript.contents_heading.clone(),
                chapters: chapters
                    .map(|(chapter, blocks)| EpubChapter {
                        label: &chapter.label,
                        title: &chapter.title,
                        blocks,
                    })
                    .collect(),
                ending: ending.map(String::from),
                indent: style.indent,
            };
            epub(&book, composer.images())
        }
        Format::Pdf => {
            let layout = composer.compose(&mut typesetter, &manuscript, style);
            let faces = layout
                .faces
                .iter()
                .map(|face| PdfPage { page: face.page.as_deref(), folio: face.folio.as_deref() });
            let mut pages: Vec<_> = faces.collect();
            // On screen, a blank page fills the last spread.
            while pages.pop_if(|last| last.page.is_none()).is_some() {}
            let titles = manuscript.chapters.iter().map(|chapter| chapter.title.as_str());
            let book = PdfBook {
                info,
                style,
                pages,
                chapters: titles
                    .enumerate()
                    .filter_map(|(index, title)| Some((title, layout.first_page(index)?)))
                    .collect(),
            };
            pdf(&book, &mut typesetter, composer.images())
        }
    }
}

fn cover_picture(library: &Library, book: &Book) -> Option<RgbaImage> {
    let (_, bytes) = library.image(&book.id, book.cover.image.as_ref()?).ok()?;
    let picture = image::load_from_memory(&bytes)
        .inspect_err(|error| tracing::warn!(%error, "a cover picture could not be read"))
        .ok()?;
    Some(picture.to_rgba8())
}

#[cfg(test)]
mod tests {
    use bookmark_core::book::BookDetails;
    use bookmark_storage::FileBookStore;

    use super::*;

    #[test]
    fn titles_become_file_names() {
        assert_eq!(file_name("Who? Me: a / story"), "Who Me a story");
        assert_eq!(file_name("L’été…"), "L’été…");
        assert_eq!(file_name("The end..."), "The end");
        assert_eq!(file_name("???"), "BookMark");
        assert_eq!(file_name(&"é".repeat(300)).chars().count(), 100);
    }

    #[test]
    fn a_book_is_exported_without_what_is_only_planned() {
        let folder = tempfile::tempdir().unwrap();
        let store = FileBookStore::new(folder.path()).unwrap();
        let library = Arc::new(Library::new(Arc::new(store)));
        let details = BookDetails { title: "Salt".into(), ..Default::default() };
        let id = library.create_book(details).unwrap().id;
        let load = || library.book(&id).unwrap();
        let style = PageStyle::default();
        assert!(make(&library, load(), &style, Format::Epub).is_err(), "nothing to read");

        library.create_chapter(&id, "Planned", "", None).unwrap();
        let chapter = library.create_chapter(&id, "Tide", "", None).unwrap();
        library.write_chapter(&id, &chapter.id, "The sea was flat.").unwrap();
        library.set_finished(&id, true).unwrap();
        let bytes = make(&library, load(), &style, Format::Epub).unwrap();
        let names = String::from_utf8_lossy(&bytes);
        assert!(names.contains("book/chapter-1.xhtml") && names.contains("book/end.xhtml"));
        assert!(!names.contains("book/chapter-2.xhtml"));
        // Cover, blank, title, contents, chapter, end.
        let bytes = make(&library, load(), &style, Format::Pdf).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("/Count 6"));
    }

    #[test]
    fn saving_replaces_the_previous_file_and_leaves_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Salt.v2.pdf");
        save(&path, b"one").unwrap();
        save(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
        assert!(save(&folder.path().join("missing/Salt.pdf"), b"x").is_err());
    }
}
