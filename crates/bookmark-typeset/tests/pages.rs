//! Whole pages. Set `BOOKMARK_WRITE_PAGES=<folder>` to look at what is drawn.

#![allow(clippy::unwrap_used)]

use std::{path::PathBuf, sync::Arc};

use bookmark_typeset::{
    BlockKind, Closing, Color, Cover, Entry, Format, GlyphRun, Images, Margins, NoImages, Opening,
    PAGE_WIDTH, Page, PageLook, PageStyle, Place, Rect, RgbaImage, Sheet, Side, Typesetter, parse,
};

fn at(number: usize, folio: Option<&str>) -> Place<'_> {
    Place { number, folio }
}

const LOOK: PageLook =
    PageLook { paper: Color(247, 242, 231), ink: Color(43, 38, 34), textured: true };

const FRENCH: &str = "La lampe s’éteignit au moment où Mara posait la main sur la rampe. Elle compta les marches, comme son père le lui avait appris : cent quarante-deux, et la dernière plus haute que les autres. Dehors, la mer s’était tue.\n\n« Tom ? »\n\nPersonne ne répondit. *Il est parti*, pensa-t-elle, **sans même refermer la porte**. L’extraordinaire obstination de son frère l’accompagnait depuis l’enfance, incompréhensible et familière comme le bruit du vent dans les haubans.\n\n***\n\nLe lendemain, le bateau n’était plus là.";

fn prose() -> String {
    [FRENCH; 6].join("\n\n")
}

fn opening() -> Opening<'static> {
    Opening { label: "Chapitre 1", title: "La lampe" }
}

fn french() -> PageStyle {
    PageStyle { hyphenate: Some("fr".into()), ..Default::default() }
}

struct Picture;

impl Images for Picture {
    fn get(&self, _: &str) -> Option<Arc<RgbaImage>> {
        Some(Arc::new(RgbaImage::from_fn(600, 400, |x, y| {
            image::Rgba([(x / 3) as u8, (y / 2) as u8, 120, 255])
        })))
    }
}

/// Collects the words of a page as a PDF would.
#[derive(Default)]
struct Words {
    text: String,
    runs: usize,
    pictures: usize,
}

impl Sheet for Words {
    fn text(&mut self, run: &GlyphRun<'_>) {
        self.runs += 1;
        for glyph in &run.glyphs {
            self.text.push_str(&run.text[glyph.text.clone()]);
        }
    }
    fn rule(&mut self, _: Rect) {}
    fn picture(&mut self, _: &str, _: Rect) {
        self.pictures += 1;
    }
}

fn write(name: &str, image: &RgbaImage) {
    if let Some(folder) = std::env::var_os("BOOKMARK_WRITE_PAGES") {
        image.save(PathBuf::from(folder).join(format!("{name}.png"))).unwrap();
    }
}

fn is_blank(image: &RgbaImage) -> bool {
    image.pixels().all(|pixel| pixel == image.get_pixel(0, 0))
}

#[test]
fn every_word_is_printed_once_and_inside_the_text_area() {
    let mut typesetter = Typesetter::new();
    let source = prose();
    let style = french();
    let (blocks, pages) = typesetter.chapter(&style, &opening(), &source, &NoImages);
    assert!(pages.len() >= 3, "{} pages", pages.len());
    let area = style.text_area(Side::Left);
    let mut seen = vec![false; source.len()];
    for page in &pages {
        for rect in page.areas(&(0..source.len())) {
            // A drop cap may hang slightly in the margin.
            assert!(
                rect.x >= -style.font_size * 0.5 && rect.x + rect.width <= area.width + 1.0,
                "{rect:?}"
            );
            assert!(rect.y >= 0.0 && rect.y + rect.height <= area.height + 0.5, "{rect:?}");
        }
        for (at, _) in source.char_indices() {
            let covered = !page.areas(&(at..at + 1)).is_empty();
            assert!(!(covered && seen[at]), "position {at} is on two pages");
            seen[at] |= covered;
        }
    }
    for block in blocks.iter().filter(|b| matches!(b.kind, BlockKind::Paragraph(_))) {
        for (at, c) in source[block.source.clone()].char_indices() {
            let at = block.source.start + at;
            assert!(seen[at] || c == '*' || c.is_whitespace(), "missing {c:?} at {at}");
        }
    }
}

#[test]
fn pages_of_any_shape_keep_their_text_in_the_middle() {
    let mut typesetter = Typesetter::new();
    let source = prose();
    for (width, height) in [(613.0, 690.0), (824.0, 690.0), (480.0, 1700.0)] {
        for font_size in [10.0, 17.0, 38.0] {
            let style =
                PageStyle { format: Format::Sheet { width, height }, font_size, ..french() };
            let (_, pages) = typesetter.chapter(&style, &opening(), &source, &NoImages);
            let area = style.text_area(Side::Left);
            assert!(area.y + area.height <= height - 60.0);
            for rect in pages.iter().flat_map(|page| page.areas(&(0..source.len()))) {
                assert!(rect.x + rect.width <= area.width + 1.0, "{rect:?}");
                assert!(rect.y + rect.height <= area.height + 0.5, "{rect:?}");
            }
            let place = at(3, Some("3"));
            let image = typesetter.render(Some(&pages[0]), &style, LOOK, place, 1.5, &NoImages);
            let size = ((width * 1.5).round() as u32, (height * 1.5).round() as u32);
            assert_eq!(image.dimensions(), size);
            write(&format!("sheet-{width}-{font_size}"), &image);
        }
    }
}

#[test]
fn points_and_positions_correspond() {
    let mut typesetter = Typesetter::new();
    let source = prose();
    let (blocks, pages) = typesetter.chapter(&french(), &opening(), &source, &NoImages);
    let at = source.find("haubans").unwrap();
    let area = pages.iter().find_map(|page| Some((page, *page.areas(&(at..at + 7)).first()?)));
    let (page, rect) = area.unwrap();
    let middle = rect.y + rect.height / 2.0;
    assert_eq!(page.position_at(rect.x + 0.5, middle), Some(at));
    let block = page.block_at(middle).unwrap();
    assert!(source[blocks[block].source.clone()].contains("haubans"));
    let whole = page.block_area(block).unwrap();
    assert!(whole.y <= rect.y && whole.y + whole.height >= rect.y + rect.height);
}

#[test]
fn layout_does_not_depend_on_the_cache() {
    let source = prose();
    let mut warm = Typesetter::new();
    warm.chapter(&french(), &opening(), FRENCH, &NoImages);
    let count = |pages: &[Page]| {
        pages.iter().map(|p| p.areas(&(0..source.len())).len()).collect::<Vec<_>>()
    };
    let (_, with_cache) = warm.chapter(&french(), &opening(), &source, &NoImages);
    let (_, without) = Typesetter::new().chapter(&french(), &opening(), &source, &NoImages);
    assert_eq!(count(&with_cache), count(&without));
}

#[test]
fn writing_at_the_end_leaves_earlier_pages_untouched() {
    let mut typesetter = Typesetter::new();
    let source = prose();
    let (_, before) = typesetter.chapter(&french(), &opening(), &source, &NoImages);
    let longer = format!("{source} Et la mer revint.");
    let (_, after) = typesetter.chapter(&french(), &opening(), &longer, &NoImages);
    let last = before.len() - 1;
    assert!(before[..last].iter().zip(&after).all(|(a, b)| a.is_same(b)));
    assert!(!before[last].is_same(&after[last]));
}

#[test]
fn the_closing_page_offers_its_choices_one_below_the_other() {
    let mut typesetter = Typesetter::new();
    let closing = Closing {
        heading: "Et maintenant ?",
        note: "L’histoire s’arrête ici pour l’instant.",
        choices: &[
            ("Continuer l’histoire", "L’IA écrit la suite"),
            ("La terminer ici", "L’IA écrit la fin"),
        ],
        asides: &["C’était déjà la fin"],
    };
    let long = "Ada compose le numéro écrit au dos de la photographie, une nuit de tempête, et \
                quelqu’un décroche avant même la première sonnerie, puis attend sans dire un mot.";
    let title = "Le frère que personne n’attendait revient par le dernier bac";
    let directions = Closing {
        heading: "Et maintenant ?",
        note: "Choisissez une direction, ou écrivez la vôtre ci-dessous.",
        choices: &[(title, long), ("Le gant sur la chaise", long), (title, long)],
        asides: &[
            "Laisser l’IA décider",
            "D’autres directions",
            "La terminer ici",
            "C’est déjà la fin",
        ],
    };
    for style in [
        french(),
        PageStyle { margins: Margins::Wide, font_size: 22.0, line_height: 1.9, ..french() },
    ] {
        let area = style.text_area(Side::Left);
        for (name, closing) in [("closing", &closing), ("directions", &directions)] {
            let page = typesetter.closing_page(&style, closing);
            let image = typesetter.render(Some(&page), &style, LOOK, at(9, None), 2.0, &NoImages);
            write(&format!("{name}-{}", style.font_size), &image);
            let count = closing.choices.len() + closing.asides.len();
            let areas: Vec<_> = (0..count).map(|entry| page.entry_area(entry).unwrap()).collect();
            assert!(page.entry_area(count).is_none());
            for rect in &areas {
                assert!(rect.x >= 0.0 && rect.x + rect.width <= area.width, "{rect:?}");
                assert!(rect.y + rect.height <= area.height, "{rect:?} is below the page");
            }
            for (index, a) in areas.iter().enumerate() {
                for b in &areas[index + 1..] {
                    let below = a.y + a.height <= b.y;
                    let beside = a.x + a.width <= b.x;
                    assert!(below || beside, "{a:?} and {b:?} overlap");
                }
            }
        }
    }
}

#[test]
fn long_words_and_other_scripts_do_not_overflow() {
    let mut typesetter = Typesetter::new();
    let source = format!(
        "{}\n\n{}\n\nEnd 🕯️.",
        "a".repeat(400),
        "灯台の守り人は静かに階段を上った。".repeat(12)
    );
    let style = PageStyle::default();
    let (_, pages) = typesetter.chapter(&style, &opening(), &source, &NoImages);
    let width = style.text_area(Side::Left).width;
    for rect in pages.iter().flat_map(|page| page.areas(&(0..source.len()))) {
        assert!(rect.width <= width + 1.0, "{rect:?}");
    }
}

#[test]
fn printed_pages_keep_every_word() {
    // Neither spaces nor hyphens: both depend on where lines end.
    let bare = |text: &str| -> String {
        text.chars().filter(|c| !c.is_whitespace() && *c != '-').collect()
    };
    let mut typesetter = Typesetter::new();
    let source = format!("{}\n\n![La lampe](image:x)\n\nFin.", prose());
    let style = french();
    let (blocks, pages) = typesetter.chapter(&style, &opening(), &source, &Picture);
    assert_eq!(blocks, parse(&source));
    let mut words = Words::default();
    for (index, page) in pages.iter().enumerate() {
        typesetter.print(page, &style, at(index, None), &mut words);
    }
    let mut expected = String::from("CHAPITRE 1 La lampe");
    for block in &blocks {
        match &block.kind {
            BlockKind::Paragraph(text) | BlockKind::Heading(text) | BlockKind::Quote(text) => {
                expected.push_str(&text.plain);
            }
            BlockKind::Break => expected.push_str("***"),
            BlockKind::Image { caption, .. } => expected.push_str(caption),
        }
    }
    assert_eq!(bare(&words.text), bare(&expected));
    assert_eq!(words.pictures, 1);

    let entries = [Entry { title: "La lampe".into(), page: "12".into() }];
    let contents = typesetter.contents(&style, "Table", &entries);
    let mut words = Words::default();
    typesetter.print(&contents[0], &style, at(3, Some("7")), &mut words);
    assert_eq!(bare(&words.text), "TableLalampe127");
}

#[test]
fn an_empty_chapter_still_has_its_opening() {
    let (blocks, pages) =
        Typesetter::new().chapter(&PageStyle::default(), &opening(), "", &NoImages);
    assert!(blocks.is_empty());
    assert_eq!(pages.len(), 1);
}

#[test]
fn draws_pages() {
    let mut typesetter = Typesetter::new();
    let source = format!(
        "{FRENCH}\n\n![La lampe, avant la nuit](image:x)\n\n## Plus tard\n\n> Une lettre, sans date.\n\n{}",
        prose()
    );
    let style = french();
    let (_, pages) = typesetter.chapter(&style, &opening(), &source, &Picture);
    for (index, page) in pages.iter().take(4).enumerate() {
        let folio = (index + 1).to_string();
        let image =
            typesetter.render(Some(page), &style, LOOK, at(index + 1, Some(&folio)), 1.5, &Picture);
        assert_eq!(image.width(), (PAGE_WIDTH * 1.5) as u32);
        assert!(!is_blank(&image));
        write(&format!("page-{index}"), &image);
    }
    let title = typesetter.title_page(&style, "La gardienne du phare", "Ada Morel", "Roman");
    write("title", &typesetter.render(Some(&title), &style, LOOK, at(1, None), 1.5, &NoImages));
    let entries: Vec<_> = (1..12)
        .map(|n| Entry {
            title: format!("{n}. Un chapitre au titre assez long pour devoir se poursuivre"),
            page: (n * 9).to_string(),
        })
        .collect();
    let contents = typesetter.contents(&style, "Table des matières", &entries);
    let area = contents[0].entry_at(200.0);
    assert!(area.is_some());
    write(
        "contents",
        &typesetter.render(Some(&contents[0]), &style, LOOK, at(2, None), 1.5, &NoImages),
    );
}

#[test]
fn draws_covers() {
    let mut typesetter = Typesetter::new();
    let picture = Picture.get("").unwrap();
    for (name, title, palette, picture) in [
        ("cover-cloth", "La gardienne du phare", 0, None),
        ("cover-short", "Dune", 1, None),
        ("cover-light", "Une très longue histoire de marins et de tempêtes oubliées", 7, None),
        ("cover-picture", "La lampe", 0, Some(&*picture)),
    ] {
        let cover = Cover { title, author: "Ada Morel", palette, picture, bound: true };
        let image = typesetter.cover(&cover, 1.0);
        assert!(!is_blank(&image));
        write(name, &image);
    }
}

#[test]
fn a_scrolling_text_keeps_its_lines_and_proportions_at_any_size() {
    let mut typesetter = Typesetter::new();
    let source = format!("{}\n\n> {FRENCH}\n\n## Plus tard\n\n{FRENCH}", prose());
    let mut at = |size: f32, columns: f32| {
        let format = Format::Scroll { width: size * columns };
        let style = PageStyle { font_size: size, format, ..french() };
        typesetter.chapter(&style, &opening(), &source, &NoImages).1
    };
    let small = at(16.0, 40.0);
    for size in [18.0, 24.0, 26.0, 40.0] {
        let large = at(size, 40.0);
        assert_eq!(small.len(), large.len());
        assert!(small.iter().zip(&large).all(|(small, large)| large.is_set_like(small)), "{size}");
    }
    let narrow = at(16.0, 30.0);
    assert!(!small.iter().zip(&narrow).all(|(small, narrow)| narrow.is_set_like(small)));
}

#[test]
fn strips_have_no_paper_of_their_own() {
    let mut typesetter = Typesetter::new();
    let style = PageStyle { format: Format::Scroll { width: 600.0 }, ..french() };
    let (_, strips) = typesetter.chapter(&style, &opening(), FRENCH, &NoImages);
    let image = typesetter.render_strip(&strips[0], &style, LOOK, 1.5, &NoImages);
    let Color(r, g, b) = LOOK.ink;
    // Laid over any paper, only the ink shows.
    assert!(image.pixels().all(|dot| dot.0[..3] == [r, g, b]));
    assert_eq!(image.get_pixel(0, 0).0[3], 0);
    assert!(image.pixels().any(|dot| dot.0[3] == 255));
}
