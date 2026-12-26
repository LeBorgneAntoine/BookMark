//! Whole books. Set `BOOKMARK_WRITE_EXPORTS=<folder>` to open what is made.

#![allow(clippy::unwrap_used)]

use std::{
    collections::HashSet,
    io::{Cursor, Read as _},
    path::PathBuf,
    sync::Arc,
};

use bookmark_core::id::BookId;
use bookmark_export::{EpubBook, EpubChapter, Info, PdfBook, PdfPage, cover, epub, pdf};
use bookmark_typeset::{
    Block, Cover, Entry, Images, Opening, Page, PageStyle, RgbaImage, Typesetter, parse,
};
use zip::{CompressionMethod, ZipArchive};

const TEXT: &str = "La lampe s’éteignit au moment où Mara posait la main sur la rampe. Elle \
    compta les marches, comme son père le lui avait appris : cent quarante-deux, et la dernière \
    plus haute que les autres. L’extraordinaire obstination de son frère & de sa mère \
    l’accompagnait depuis l’enfance, **incompréhensible** et *familière*.\n\n« Tom ? »\n\n***\n\n\
    > Reviens.\n\n![La lampe, avant la \"nuit\"](image:lamp)\n\n## Plus tard\n\nPersonne ne \
    répondit. Le <vent> se leva.";

struct Pictures;

impl Images for Pictures {
    fn get(&self, id: &str) -> Option<Arc<RgbaImage>> {
        (id == "lamp").then(|| {
            Arc::new(RgbaImage::from_fn(600, 400, |x, y| {
                image::Rgba([(x / 3) as u8, (y / 2) as u8, 120, 255])
            }))
        })
    }
}

fn info(typesetter: &mut Typesetter) -> Info {
    let title = "La lampe & la mer";
    let look = Cover { title, author: "Ada Morel", palette: 2, picture: None, bound: false };
    Info {
        id: BookId::new(),
        title: title.into(),
        author: "Ada Morel".into(),
        genre: "Mystère".into(),
        language: "fr".into(),
        modified: "2026-12-26T10:00:00.5Z".parse().unwrap(),
        cover: cover(typesetter, &look).unwrap(),
    }
}

fn save(name: &str, bytes: &[u8]) {
    if let Some(folder) = std::env::var_os("BOOKMARK_WRITE_EXPORTS") {
        std::fs::write(PathBuf::from(folder).join(name), bytes).unwrap();
    }
}

fn an_epub(blocks: &[Block], indent: bool) -> Vec<u8> {
    let book = EpubBook {
        info: info(&mut Typesetter::new()),
        contents_heading: "Table des matières".into(),
        chapters: vec![
            EpubChapter { label: "Chapitre 1", title: "Le <phare>", blocks },
            EpubChapter { label: "", title: "Le bac", blocks },
        ],
        ending: Some("Fin".into()),
        indent,
    };
    epub(&book, &Pictures).unwrap()
}

#[test]
fn an_epub_is_complete_and_well_formed() {
    let bytes = an_epub(&parse(TEXT), true);
    save("test.epub", &bytes);
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let first = zip.by_index(0).unwrap();
    assert_eq!(
        (&*first.name().unwrap(), first.compression()),
        ("mimetype", CompressionMethod::Stored)
    );
    drop(first);

    let names: HashSet<_> = zip.file_names().map(|name| name.unwrap().into_owned()).collect();
    let mut read = |name: &str| {
        let mut text = String::new();
        zip.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        text
    };
    // Every file is listed, every file listed exists, and so does what pages refer to.
    let package = read("book/content.opf");
    let package = roxmltree::Document::parse(&package).unwrap();
    let listed: HashSet<_> = package
        .descendants()
        .filter(|node| node.has_tag_name(("http://www.idpf.org/2007/opf", "item")))
        .map(|item| format!("book/{}", item.attribute("href").unwrap()))
        .collect();
    let others = ["mimetype", "META-INF/container.xml", "book/content.opf"].map(str::to_owned);
    assert_eq!(names, listed.iter().cloned().chain(others).collect());
    assert_eq!(listed.iter().filter(|name| name.starts_with("book/images/")).count(), 2);
    for name in names.iter().filter(|name| name.ends_with("html") || name.ends_with("ncx")) {
        let text = read(name);
        let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let page = roxmltree::Document::parse_with_options(&text, options)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        for node in page.descendants() {
            for link in ["src", "href"].into_iter().filter_map(|key| node.attribute(key)) {
                assert!(names.contains(&format!("book/{link}")), "{name} refers to {link}");
            }
        }
    }
    let chapter = read("book/chapter-1.xhtml");
    assert!(chapter.contains("<p class=\"label\">Chapitre 1</p>\n<h1>Le &lt;phare&gt;</h1>"));
    assert!(chapter.contains("<strong>incompréhensible</strong> et <em>familière</em>"));
    assert!(read("book/content.opf").contains(">2026-12-26T10:00:00Z<"));
    assert!(!read("book/style.css").contains("text-indent: 0; margin: 0 0"));
}

#[test]
fn a_pdf_has_the_pages_of_the_book() {
    let mut typesetter = Typesetter::new();
    let style = PageStyle { hyphenate: Some("fr".into()), ..Default::default() };
    let long = [TEXT; 5].join("\n\n");
    let titles = ["Le phare", "Le bac"];
    let mut chapters: Vec<Vec<Page>> = Vec::new();
    for title in titles {
        let opening = Opening { label: "Chapitre", title };
        chapters.push(typesetter.chapter(&style, &opening, &long, &Pictures).1);
    }
    let entries = titles.map(|title| Entry { title: title.into(), page: "1".into() });
    let contents = typesetter.contents(&style, "Table des matières", &entries);
    let title = typesetter.title_page(&style, "La lampe & la mer", "Ada Morel", "Mystère");
    let mut pages = vec![
        PdfPage::default(),
        PdfPage { page: Some(&title), folio: None },
        PdfPage { page: Some(&contents[0]), folio: None },
    ];
    let mut starts = Vec::new();
    for (name, chapter) in titles.into_iter().zip(&chapters) {
        starts.push((name, pages.len()));
        pages.extend(chapter.iter().map(|page| PdfPage { page: Some(page), folio: Some("7") }));
    }
    let count = pages.len() + 1;
    let info = info(&mut typesetter);
    let book = PdfBook { info, style: &style, pages, chapters: starts };
    let bytes = pdf(&book, &mut typesetter, &Pictures).unwrap();
    save("test.pdf", &bytes);
    assert!(bytes.starts_with(b"%PDF-1."));
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains(&format!("/Count {count}")), "{count} pages");
    // The picture is on many pages and once in the file.
    assert!(bytes.len() < 900_000, "{} bytes", bytes.len());
}
