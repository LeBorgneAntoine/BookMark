//! Documents that are folders in disguise: Word, LibreOffice Writer and e-books.

use std::io::{Cursor, Read as _};

use zip::ZipArchive;

use crate::{
    MAX_FILE, Unreadable,
    markup::{self, Dialect},
};

struct Archive<'a>(ZipArchive<Cursor<&'a [u8]>>);

impl Archive<'_> {
    fn has(&self, name: &str) -> bool {
        self.0.index_for_name(name).is_some()
    }

    fn file(&mut self, name: &str) -> Result<String, Unreadable> {
        let file = self.0.by_name(name).map_err(|_| Unreadable::Damaged)?;
        let mut text = Vec::new();
        // The size a file claims to have once unpacked is not to be trusted.
        file.take(MAX_FILE + 1).read_to_end(&mut text).map_err(|_| Unreadable::Damaged)?;
        if text.len() as u64 > MAX_FILE {
            return Err(Unreadable::TooLarge);
        }
        String::from_utf8(text).map_err(|_| Unreadable::Damaged)
    }
}

pub fn text(bytes: &[u8]) -> Result<String, Unreadable> {
    let archive = ZipArchive::new(Cursor::new(bytes)).map_err(|_| Unreadable::Damaged)?;
    let mut archive = Archive(archive);
    if archive.has("word/document.xml") {
        markup::text(&archive.file("word/document.xml")?, Dialect::Word)
    } else if archive.has("META-INF/container.xml") {
        book(&mut archive)
    } else if archive.has("content.xml") && is_writer(&mut archive) {
        markup::text(&archive.file("content.xml")?, Dialect::Writer)
    } else {
        Err(Unreadable::Unknown)
    }
}

/// Spreadsheets and presentations have a `content.xml` too.
fn is_writer(archive: &mut Archive<'_>) -> bool {
    archive.file("mimetype").is_ok_and(|kind| kind.contains("opendocument.text"))
}

/// The name of a file in an address, where a space is `%20`.
fn unescape(address: &str) -> String {
    let mut bytes = Vec::with_capacity(address.len());
    let mut rest = address.as_bytes();
    while let [first, tail @ ..] = rest {
        let code = tail.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|code| u8::from_str_radix(str::from_utf8(code).ok()?, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The chapters of an e-book, in the order they are read.
fn book(archive: &mut Archive<'_>) -> Result<String, Unreadable> {
    let container = archive.file("META-INF/container.xml")?;
    let package = markup::attributes(&container, "rootfile", ["full-path", "media-type"])?;
    let [package, _] = package.into_iter().next().ok_or(Unreadable::Damaged)?;
    let folder = package.rsplit_once('/').map_or("", |(folder, _)| folder).to_owned();
    let package = archive.file(&package)?;
    let items = markup::attributes(&package, "item", ["id", "href"])?;
    let mut text = String::new();
    for [id, _] in markup::attributes(&package, "itemref", ["idref", "linear"])? {
        let Some([_, file]) = items.iter().find(|[known, _]| *known == id) else { continue };
        let file = unescape(file);
        let path = if folder.is_empty() { file } else { format!("{folder}/{file}") };
        // One page that cannot be read does not spoil the others.
        let Ok(page) = archive.file(&path) else { continue };
        let Ok(page) = markup::text(&page, Dialect::Web) else { continue };
        text.push_str(&page);
        text.push_str("\n\n");
        if text.len() as u64 > MAX_FILE {
            return Err(Unreadable::TooLarge);
        }
    }
    Ok(text)
}
