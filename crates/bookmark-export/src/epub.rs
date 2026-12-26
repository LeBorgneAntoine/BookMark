//! EPUB 3, with what older readers need.

use std::{
    fmt::Write as _,
    io::{Cursor, Write as _},
};

use bookmark_core::{Error, Result};
use bookmark_typeset::{Block, BlockKind, Images};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{
    Info,
    picture::jpeg,
    xhtml::{blocks, document, escape},
};

const STYLE: &str = include_str!("style.css");
const CONTAINER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
    <container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n\
    <rootfiles><rootfile full-path=\"book/content.opf\" \
    media-type=\"application/oebps-package+xml\"/></rootfiles>\n</container>\n";

pub struct EpubBook<'a> {
    pub info: Info,
    pub contents_heading: String,
    pub chapters: Vec<EpubChapter<'a>>,
    /// Printed after a finished story, such as "The End".
    pub ending: Option<String>,
    /// Indent paragraphs. Otherwise they are separated by space.
    pub indent: bool,
}

pub struct EpubChapter<'a> {
    /// Above the title: "Chapter 1".
    pub label: &'a str,
    pub title: &'a str,
    pub blocks: &'a [Block],
}

struct Item {
    id: String,
    file: String,
    media: &'static str,
    properties: &'static str,
    /// In the order of reading.
    read: bool,
}

struct Package {
    zip: ZipWriter<Cursor<Vec<u8>>>,
    items: Vec<Item>,
}

impl Package {
    fn file(&mut self, name: &str, bytes: &[u8], method: CompressionMethod) -> Result<()> {
        let options = SimpleFileOptions::default().compression_method(method);
        self.zip.start_file(name, options).map_err(Error::storage)?;
        self.zip.write_all(bytes).map_err(Error::storage)
    }

    fn text(&mut self, item: Item, text: &str) -> Result<()> {
        self.file(&format!("book/{}", item.file), text.as_bytes(), CompressionMethod::Deflated)?;
        self.items.push(item);
        Ok(())
    }

    fn page(&mut self, id: &str, properties: &'static str, text: &str) -> Result<()> {
        let item = Item {
            id: id.into(),
            file: format!("{id}.xhtml"),
            media: "application/xhtml+xml",
            properties,
            read: true,
        };
        self.text(item, text)
    }

    fn picture(&mut self, id: String, properties: &'static str, bytes: &[u8]) -> Result<String> {
        let file = format!("images/{id}.jpg");
        self.file(&format!("book/{file}"), bytes, CompressionMethod::Stored)?;
        let item = Item { id, file: file.clone(), media: "image/jpeg", properties, read: false };
        self.items.push(item);
        Ok(file)
    }
}

pub fn epub(book: &EpubBook<'_>, images: &dyn Images) -> Result<Vec<u8>> {
    let info = &book.info;
    let language = &info.language;
    let mut package = Package { zip: ZipWriter::new(Cursor::default()), items: Vec::new() };
    // Must come first and as it is: that is how a reader recognises the format.
    package.file("mimetype", b"application/epub+zip", CompressionMethod::Stored)?;
    package.file("META-INF/container.xml", CONTAINER.as_bytes(), CompressionMethod::Deflated)?;

    let style = Item {
        id: "style".into(),
        file: "style.css".into(),
        media: "text/css",
        properties: "",
        read: false,
    };
    let spacing = if book.indent { "" } else { "p { text-indent: 0; margin: 0 0 0.7em; }\n" };
    package.text(style, &format!("{STYLE}{spacing}"))?;

    let cover = package.picture("cover-image".into(), "cover-image", &info.cover)?;
    let title = escape(&info.title);
    let body = format!(
        "<body class=\"cover\" epub:type=\"cover\"><img src=\"{cover}\" alt=\"{title}\"/></body>"
    );
    package.page("cover", "", &document(language, &info.title, &body))?;

    let mut body = format!("<body class=\"title\" epub:type=\"titlepage\">\n<h1>{title}</h1>\n");
    for (class, text) in [("author", &info.author), ("genre", &info.genre)] {
        if !text.is_empty() {
            let _ = writeln!(body, "<p class=\"{class}\">{}</p>", escape(text));
        }
    }
    body.push_str("</body>");
    package.page("title", "", &document(language, &info.title, &body))?;
    package.page("contents", "nav", &navigation(book))?;

    let mut pictures: Vec<(&str, String)> = Vec::new();
    for (index, chapter) in book.chapters.iter().enumerate() {
        for block in chapter.blocks {
            if let BlockKind::Image { id, .. } = &block.kind
                && pictures.iter().all(|(known, _)| known != id)
                && let Some(picture) = images.get(id)
            {
                let name = format!("picture-{}", pictures.len() + 1);
                pictures.push((id, package.picture(name, "", &jpeg(&picture)?)?));
            }
        }
        let file = |id: &str| {
            pictures.iter().find(|(known, _)| *known == id).map(|(_, file)| file.clone())
        };
        let mut body = String::from("<body epub:type=\"chapter\">\n<header>\n");
        if !chapter.label.is_empty() {
            let _ = writeln!(body, "<p class=\"label\">{}</p>", escape(chapter.label));
        }
        let _ = writeln!(body, "<h1>{}</h1>\n</header>", escape(chapter.title));
        body.push_str(&blocks(chapter.blocks, file));
        body.push_str("</body>");
        let text = document(language, chapter.title, &body);
        package.page(&chapter_id(index), "", &text)?;
    }
    if let Some(ending) = &book.ending {
        let body =
            format!("<body class=\"title\">\n<p class=\"end\">{}</p>\n</body>", escape(ending));
        package.page("end", "", &document(language, ending, &body))?;
    }

    let ncx = Item {
        id: "ncx".into(),
        file: "toc.ncx".into(),
        media: "application/x-dtbncx+xml",
        properties: "",
        read: false,
    };
    package.text(ncx, &old_navigation(book))?;
    let content = content(info, &package.items);
    package.file("book/content.opf", content.as_bytes(), CompressionMethod::Deflated)?;
    Ok(package.zip.finish().map_err(Error::storage)?.into_inner())
}

fn chapter_id(index: usize) -> String {
    format!("chapter-{}", index + 1)
}

/// "Chapter 1. The Crossing".
fn heading(chapter: &EpubChapter<'_>) -> String {
    match chapter.label {
        "" => escape(chapter.title),
        label => format!("{}. {}", escape(label), escape(chapter.title)),
    }
}

fn navigation(book: &EpubBook<'_>) -> String {
    let heading_text = escape(&book.contents_heading);
    let mut body =
        format!("<body>\n<nav epub:type=\"toc\" id=\"toc\">\n<h1>{heading_text}</h1>\n<ol>\n");
    for (index, chapter) in book.chapters.iter().enumerate() {
        let id = chapter_id(index);
        let _ = writeln!(body, "<li><a href=\"{id}.xhtml\">{}</a></li>", heading(chapter));
    }
    body.push_str("</ol>\n</nav>\n</body>");
    document(&book.info.language, &book.contents_heading, &body)
}

/// The table of contents of EPUB 2.
fn old_navigation(book: &EpubBook<'_>) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\">\n\
         <head><meta name=\"dtb:uid\" content=\"{}\"/></head>\n\
         <docTitle><text>{}</text></docTitle>\n<navMap>\n",
        urn(&book.info),
        escape(&book.info.title)
    );
    for (index, chapter) in book.chapters.iter().enumerate() {
        let _ = writeln!(
            out,
            "<navPoint id=\"point-{0}\" playOrder=\"{0}\"><navLabel><text>{1}</text></navLabel>\
             <content src=\"{2}.xhtml\"/></navPoint>",
            index + 1,
            heading(chapter),
            chapter_id(index)
        );
    }
    out.push_str("</navMap>\n</ncx>\n");
    out
}

/// The same for every export of a book, so a new version replaces the old one.
fn urn(info: &Info) -> String {
    let id = info.id.as_str();
    format!("urn:uuid:{}-{}-{}-{}-{}", &id[..8], &id[8..12], &id[12..16], &id[16..20], &id[20..])
}

fn content(info: &Info, items: &[Item]) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" \
         unique-identifier=\"book-id\">\n\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
         <dc:identifier id=\"book-id\">{}</dc:identifier>\n<dc:title>{}</dc:title>\n\
         <dc:language>{}</dc:language>\n",
        urn(info),
        escape(&info.title),
        escape(&info.language)
    );
    for (name, value) in [("creator", &info.author), ("subject", &info.genre)] {
        if !value.is_empty() {
            let _ = writeln!(out, "<dc:{name}>{}</dc:{name}>", escape(value));
        }
    }
    let modified = info.modified.strftime("%Y-%m-%dT%H:%M:%SZ");
    let _ = writeln!(out, "<meta property=\"dcterms:modified\">{modified}</meta>");
    out.push_str("<meta name=\"cover\" content=\"cover-image\"/>\n</metadata>\n<manifest>\n");
    for Item { id, file, media, properties, .. } in items {
        let _ = write!(out, "<item id=\"{id}\" href=\"{file}\" media-type=\"{media}\"");
        if !properties.is_empty() {
            let _ = write!(out, " properties=\"{properties}\"");
        }
        out.push_str("/>\n");
    }
    out.push_str("</manifest>\n<spine toc=\"ncx\">\n");
    for item in items.iter().filter(|item| item.read) {
        let _ = writeln!(out, "<itemref idref=\"{}\"/>", item.id);
    }
    out.push_str("</spine>\n</package>\n");
    out
}
