//! Whole files, as the programs that authors use write them.

// Helpers outside test functions are not covered by `allow-unwrap-in-tests`.
#![allow(clippy::unwrap_used)]

use std::io::{Cursor, Write as _};

use bookmark_import::{Given, Unreadable, read};
use zip::{ZipWriter, write::SimpleFileOptions};

fn archive(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn text(bytes: &[u8]) -> String {
    match read(bytes).unwrap() {
        Given::Document(text) => text,
        Given::Picture(_) => panic!("a picture"),
    }
}

/// A PDF of one page, with the places of its parts worked out.
fn pdf(content: &str) -> Vec<u8> {
    let parts = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]/Contents 4 0 R\
         /Resources<</Font<</F1 5 0 R>>>>>>"
            .to_owned(),
        format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_owned(),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut places = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        places.push(out.len());
        out.push_str(&format!("{} 0 obj{part}endobj\n", index + 1));
    }
    let table = out.len();
    out.push_str("xref\n0 6\n0000000000 65535 f \n");
    for place in places {
        out.push_str(&format!("{place:010} 00000 n \n"));
    }
    out.push_str(&format!("trailer<</Size 6/Root 1 0 R>>\nstartxref\n{table}\n%%EOF"));
    out.into_bytes()
}

#[test]
fn reads_word() {
    let document = r#"<?xml version="1.0"?>
<w:document xmlns:w="w" xmlns:mc="mc" xmlns:wp="wp"><w:body>
  <w:p><w:pPr><w:pStyle w:val="Titre1"/><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t>Le phare</w:t></w:r></w:p>
  <w:p><w:r><w:t xml:space="preserve">Ada &amp; </w:t></w:r><w:r><w:t>Marec</w:t><w:br/><w:t>partent.</w:t></w:r>
    <w:r><w:instrText> PAGE </w:instrText></w:r><w:del><w:r><w:delText>demain</w:delText></w:r></w:del>
    <mc:AlternateContent><mc:Choice><wp:posOffset>914400</wp:posOffset><w:p><w:r><w:t>Note</w:t></w:r></w:p></mc:Choice>
    <mc:Fallback><w:p><w:r><w:t>Note</w:t></w:r></w:p></mc:Fallback></mc:AlternateContent></w:p>
  <w:p/>
</w:body></w:document>"#;
    let file = archive(&[("[Content_Types].xml", "<Types/>"), ("word/document.xml", document)]);
    assert_eq!(text(&file), "# Le phare\n\nAda & Marec\npartent.\n\nNote");
}

#[test]
fn reads_writer_but_not_its_spreadsheets() {
    let content = r#"<office:document-content xmlns:office="o" xmlns:text="t"><office:body><office:text>
<text:h text:outline-level="2">Two</text:h>
<text:p>A<text:s/>line<office:annotation><text:p>remark</text:p></office:annotation>,
   and <text:span>more</text:span>.</text:p></office:text></office:body></office:document-content>"#;
    let kind = "application/vnd.oasis.opendocument.text";
    let file = archive(&[("mimetype", kind), ("content.xml", content)]);
    assert_eq!(text(&file), "## Two\n\nA line, and more.");
    let kind = "application/vnd.oasis.opendocument.spreadsheet";
    let file = archive(&[("mimetype", kind), ("content.xml", content)]);
    assert_eq!(read(&file), Err(Unreadable::Unknown));
}

#[test]
fn reads_books_in_the_order_of_their_pages() {
    let container =
        r#"<container><rootfiles><rootfile full-path="OEBPS/book.opf"/></rootfiles></container>"#;
    let package = r#"<package><manifest><item id="b" href="part%20two.xhtml"/><item id="a" href="one.xhtml"/></manifest>
<spine><itemref idref="a"/><itemref idref="missing"/><itemref idref="b"/></spine></package>"#;
    let page = |body: &str| {
        format!("<!DOCTYPE html><html><head><title>No</title></head><body>{body}</body></html>")
    };
    let file = archive(&[
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", container),
        ("OEBPS/book.opf", package),
        ("OEBPS/part two.xhtml", &page("<p>Second&nbsp;page.</p>")),
        ("OEBPS/one.xhtml", &page("<h1>First</h1><p>It <em>begins</em><br/>here.</p>")),
    ]);
    assert_eq!(text(&file), "# First\n\nIt begins\nhere.\n\nSecond\u{a0}page.");
}

#[test]
fn reads_pdf_and_says_when_it_is_only_scanned() {
    let file = pdf("BT /F1 18 Tf 20 200 Td (Ada sails at dawn) Tj ET");
    assert_eq!(text(&file), "Ada sails at dawn");
    assert_eq!(read(&pdf("0 0 100 100 re f")), Err(Unreadable::Empty));
    assert_eq!(read(b"%PDF-1.7 and nothing else"), Err(Unreadable::Damaged));
}

#[test]
fn refuses_what_it_cannot_read() {
    assert_eq!(read(b""), Err(Unreadable::Empty));
    assert_eq!(read(b"  \r\n "), Err(Unreadable::Empty));
    assert_eq!(read(&archive(&[("notes.bin", "x")])), Err(Unreadable::Unknown));
    assert_eq!(read(b"PK\x03\x04broken"), Err(Unreadable::Damaged));
    assert_eq!(read(b"MZ\x90\x00\x03\x00"), Err(Unreadable::Unknown));
    // It begins like a picture.
    assert_eq!(text(b"BMW, the car"), "BMW, the car");
}
