//! The text of an XML document. Titles keep their level, as in Markdown; the rest of the
//! layout is left behind.

use quick_xml::{
    Reader,
    escape::resolve_html5_entity,
    events::{BytesStart, Event},
};

use crate::Unreadable;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Word,
    Writer,
    /// The XHTML of e-books.
    Web,
}

/// What an element means for the text.
enum Role {
    Paragraph,
    Title(usize),
    /// Text that is not part of the document, such as comments and what was deleted.
    Aside,
    Tab,
    Line,
    Other,
}

impl Dialect {
    fn role(self, name: &[u8]) -> Role {
        match (self, name) {
            (Self::Word, b"p") => Role::Paragraph,
            // The same drawing again, for older versions.
            (Self::Word, b"Fallback") => Role::Aside,
            (Self::Word, b"tab") => Role::Tab,
            (Self::Word, b"br") => Role::Line,
            (Self::Writer, b"p") => Role::Paragraph,
            // Its level is one of its attributes.
            (Self::Writer, b"h") => Role::Title(1),
            (Self::Writer, b"annotation" | b"tracked-changes") => Role::Aside,
            (Self::Writer, b"tab") => Role::Tab,
            (Self::Writer, b"line-break") => Role::Line,
            (Self::Web, [b'h', level @ b'1'..=b'6']) => Role::Title(usize::from(level - b'0')),
            (Self::Web, b"p" | b"div" | b"li" | b"blockquote" | b"tr" | b"pre") => Role::Paragraph,
            (Self::Web, b"head" | b"script" | b"style") => Role::Aside,
            (Self::Web, b"br") => Role::Line,
            _ => Role::Other,
        }
    }

    /// The level of a title, when it is told by an attribute. In Word it is the style of the
    /// paragraph: `Heading1`, `Titre1`, `berschrift1`…
    fn level(self, element: &BytesStart<'_>) -> Option<usize> {
        let level = match (self, element.local_name().as_ref()) {
            (Self::Writer, b"h") => attribute(element, b"outline-level")?,
            (Self::Word, b"pStyle") => {
                let style = attribute(element, b"val")?;
                let names = ["Heading", "Titre", "berschrift"];
                names.iter().find_map(|name| style.strip_prefix(name))?.to_owned()
            }
            _ => return None,
        };
        level.parse().ok().filter(|level| (1..=9).contains(level))
    }
}

fn attribute(element: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    let mut all = element.attributes().flatten();
    let found = all.find(|attribute| attribute.key.local_name().as_ref() == name)?;
    let value = str::from_utf8(&found.value).ok()?;
    Some(quick_xml::escape::unescape(value).ok()?.into_owned())
}

pub fn text(xml: &str, dialect: Dialect) -> Result<String, Unreadable> {
    let mut reader = Reader::from_str(xml);
    // Pages of e-books are not always well made.
    reader.config_mut().check_end_names = false;
    let mut out = String::new();
    let mut paragraph = String::new();
    let mut title = 0;
    // How deep the reader is in something to leave out.
    let mut aside = 0_usize;
    // Word also writes numbers between its marks, such as the place of a drawing.
    let mut printed = dialect != Dialect::Word;
    loop {
        match reader.read_event().map_err(|_| Unreadable::Damaged)? {
            Event::Start(element) => {
                if aside > 0 {
                    aside += 1;
                    continue;
                }
                let name = element.local_name();
                printed |= name.as_ref() == b"t";
                match dialect.role(name.as_ref()) {
                    Role::Aside => aside = 1,
                    Role::Paragraph => close(&mut out, &mut paragraph, &mut title),
                    Role::Title(level) => {
                        close(&mut out, &mut paragraph, &mut title);
                        title = dialect.level(&element).unwrap_or(level);
                    }
                    Role::Tab => paragraph.push('\t'),
                    Role::Line => paragraph.push('\n'),
                    Role::Other => title = dialect.level(&element).unwrap_or(title),
                }
            }
            Event::Empty(element) if aside == 0 => {
                match dialect.role(element.local_name().as_ref()) {
                    Role::Tab => paragraph.push('\t'),
                    Role::Line => paragraph.push('\n'),
                    Role::Paragraph => close(&mut out, &mut paragraph, &mut title),
                    _ if dialect == Dialect::Writer && element.local_name().as_ref() == b"s" => {
                        paragraph.push(' ');
                    }
                    _ => title = dialect.level(&element).unwrap_or(title),
                }
            }
            Event::End(element) => {
                if aside > 0 {
                    aside -= 1;
                    continue;
                }
                let name = element.local_name();
                printed &= dialect != Dialect::Word || name.as_ref() != b"t";
                if matches!(dialect.role(name.as_ref()), Role::Paragraph | Role::Title(_)) {
                    close(&mut out, &mut paragraph, &mut title);
                }
            }
            Event::Text(text) if aside == 0 && printed => {
                add(&mut paragraph, &text.decode().map_err(|_| Unreadable::Damaged)?);
            }
            Event::CData(text) if aside == 0 && printed => {
                add(&mut paragraph, &text.decode().map_err(|_| Unreadable::Damaged)?);
            }
            Event::GeneralRef(entity) if aside == 0 && printed => {
                if let Ok(Some(letter)) = entity.resolve_char_ref() {
                    paragraph.push(letter);
                } else {
                    let name = entity.decode().map_err(|_| Unreadable::Damaged)?;
                    paragraph.push_str(resolve_html5_entity(&name).unwrap_or(" "));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    close(&mut out, &mut paragraph, &mut title);
    Ok(out)
}

/// The line breaks of the file itself are only spaces.
fn add(paragraph: &mut String, text: &str) {
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            let end = paragraph.trim_end_matches(' ').len();
            paragraph.truncate(end);
            paragraph.push(' ');
        }
        paragraph.push_str(if index > 0 { line.trim_start() } else { line.trim_end_matches('\r') });
    }
}

fn close(out: &mut String, paragraph: &mut String, title: &mut usize) {
    let text = paragraph.trim();
    if !text.is_empty() {
        if *title > 0 {
            out.push_str(&"#".repeat(*title));
            out.push(' ');
        }
        out.push_str(text);
        out.push_str("\n\n");
    }
    paragraph.clear();
    *title = 0;
}

/// Two attributes of every element of a name. Those that are missing are empty.
pub fn attributes<const N: usize>(
    xml: &str,
    element: &str,
    names: [&str; N],
) -> Result<Vec<[String; N]>, Unreadable> {
    let mut reader = Reader::from_str(xml);
    let mut found = Vec::new();
    loop {
        match reader.read_event().map_err(|_| Unreadable::Damaged)? {
            Event::Start(start) | Event::Empty(start)
                if start.local_name().as_ref() == element.as_bytes() =>
            {
                let value = |name: &str| attribute(&start, name.as_bytes()).unwrap_or_default();
                found.push(names.map(value));
            }
            Event::Eof => return Ok(found),
            _ => {}
        }
    }
}
