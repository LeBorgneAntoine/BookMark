//! The author's files, as a model gets them.

use std::fmt::Write as _;

use bookmark_core::{Library, Result, ai::Picture, attachment::Attachment, id::BookId};

use crate::tools::READ_DOCUMENT;

/// Bytes of a document given at once.
const PART: usize = 30_000;
/// Bytes of documents that come with a request. The rest is one tool call away.
const AT_ONCE: usize = 60_000;

/// What comes with a request.
#[derive(Default)]
pub struct Shown {
    /// Follows the author's words.
    pub text: String,
    pub pictures: Vec<Picture>,
}

/// Cuts a text where a paragraph, or at least a word, ends.
pub fn parts(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = text;
    while rest.len() > PART {
        let limit = rest.floor_char_boundary(PART);
        let whole = &rest[..limit];
        let end = ["\n\n", "\n", " "]
            .iter()
            .filter_map(|mark| Some(whole.rfind(mark)? + mark.len()))
            .find(|end| *end > PART / 2)
            .unwrap_or(limit);
        parts.push(rest[..end].trim_end());
        rest = &rest[end..];
    }
    parts.push(rest);
    parts
}

/// One part of a document, counted from 1, with how to get the others.
pub fn part(name: &str, text: &str, number: usize) -> Option<String> {
    let parts = parts(text);
    let body = parts.get(number.checked_sub(1)?)?;
    let name = quoted(name);
    Some(if parts.len() == 1 {
        format!("<document name=\"{name}\">\n{body}\n</document>")
    } else {
        let mut out = format!(
            "<document name=\"{name}\" part=\"{number} of {}\">\n{body}\n</document>",
            parts.len()
        );
        if number < parts.len() {
            let _ = write!(out, "\n(It goes on: call `{READ_DOCUMENT}` for part {}.)", number + 1);
        }
        out
    })
}

fn quoted(name: &str) -> String {
    name.replace(['"', '<', '>', '\n'], "_")
}

/// Reads the files of a request. `sees` tells whether the model can look at pictures.
pub fn show(library: &Library, book: &BookId, files: &[Attachment], sees: bool) -> Result<Shown> {
    let mut shown = Shown::default();
    if files.is_empty() {
        return Ok(shown);
    }
    shown.text.push_str("I give you these files with my request.");
    let mut room = AT_ONCE;
    for file in files {
        shown.text.push_str("\n\n");
        let name = quoted(&file.name);
        if let Some(id) = file.picture() {
            if sees {
                let (meta, bytes) = library.image(book, id)?;
                let format = bookmark_core::image::ImageFormat::from_media_type(&meta.media_type)?;
                shown.pictures.push(Picture {
                    name: file.name.clone(),
                    media_type: format.media_type(),
                    bytes: bytes.into(),
                });
                let _ = write!(shown.text, "The picture “{name}”, which you see below.");
            } else {
                let _ = write!(
                    shown.text,
                    "The picture “{name}”. You cannot look at pictures: if it matters what is on \
                     it, tell me so instead of guessing."
                );
            }
        } else if let Some(id) = file.document() {
            let text = library.document(book, id)?;
            let first = part(&file.name, &text, 1).filter(|part| part.len() <= room);
            match first {
                Some(part) => {
                    room -= part.len();
                    shown.text.push_str(&part);
                }
                None => {
                    let _ = write!(
                        shown.text,
                        "The document “{name}”, in {} parts: read them with `{READ_DOCUMENT}`.",
                        parts(&text).len()
                    );
                }
            }
        }
    }
    Ok(shown)
}

/// What is left of the files of an earlier request.
pub fn recalled(files: &[Attachment]) -> Option<String> {
    let names: Vec<_> = files.iter().map(|file| quoted(&file.name)).collect();
    (!names.is_empty()).then(|| format!("(I gave you files with this: {}.)", names.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_between_paragraphs_and_loses_nothing() {
        let paragraph = "The sea was grey — and it stayed so. ".repeat(40);
        let text = vec![paragraph.trim(); 60].join("\n\n");
        let cut = parts(&text);
        assert!(cut.len() > 2 && cut.iter().all(|part| part.len() <= PART));
        assert_eq!(cut.join("\n\n"), text);
        assert_eq!(parts("Short."), ["Short."]);
        // Without a single space, and with letters of several bytes.
        let solid = "é".repeat(PART);
        assert_eq!(parts(&solid).concat(), solid);
    }

    #[test]
    fn a_part_says_whether_there_is_more() {
        let text = "One two three. ".repeat(PART / 8);
        let first = part("no\"tes", &text, 1).unwrap();
        assert!(first.starts_with("<document name=\"no_tes\" part=\"1 of 2\">"));
        assert!(first.ends_with("for part 2.)"));
        assert!(part("notes", &text, 2).unwrap().ends_with("</document>"));
        assert_eq!(part("notes", &text, 3), None);
        assert_eq!(part("notes", &text, 0), None);
    }
}
