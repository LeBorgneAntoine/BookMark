//! Edits on Markdown text.

pub use bookmark_core::passage::append_block;
use bookmark_core::{Error, Result, id::ImageId, passage::occurrences};

/// Replaces the only occurrence of `old`.
pub fn replace_once(content: &str, old: &str, new: &str) -> Result<String> {
    let range = find_once(content, old.trim())?;
    Ok(format!("{}{}{}", &content[..range.start], new.trim(), &content[range.end..]))
}

/// Inserts an image after the paragraph containing `anchor`, or at the end.
pub fn insert_image(content: &str, image: &ImageId, caption: &str, anchor: Option<&str>) -> String {
    let caption: String = caption
        .chars()
        .map(|c| if matches!(c, '[' | ']' | '\n' | '\r') { ' ' } else { c })
        .collect();
    let markup = format!("![{}](image:{image})", caption.trim());
    let position = anchor
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .and_then(|a| occurrences(content, a).into_iter().next())
        .and_then(|range| content[range.end..].find("\n\n").map(|end| range.end + end));
    match position {
        Some(at) => format!("{}\n\n{markup}{}", &content[..at], &content[at..]),
        None => append_block(content, &markup),
    }
}

/// An interrupted text, up to its last whole sentence.
pub fn whole_sentences(text: &str) -> &str {
    let mut end = 0;
    let mut closed = false;
    for (at, c) in text.char_indices() {
        if closed && c.is_whitespace() {
            end = at;
        }
        closed = matches!(c, '.' | '!' | '?' | '…')
            || (closed && matches!(c, '"' | '”' | '’' | '»' | '*' | ')' | '\u{202f}' | '\u{a0}'));
    }
    if closed { text } else { text[..end].trim_end() }
}

fn find_once(content: &str, needle: &str) -> Result<std::ops::Range<usize>> {
    if needle.is_empty() {
        return Err(Error::Invalid("old_text is empty".into()));
    }
    let mut matches = occurrences(content, needle);
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => Err(Error::Invalid(
            "old_text was not found in the chapter. Read the chapter again and copy it exactly."
                .into(),
        )),
        n => Err(Error::Invalid(format!(
            "old_text appears {n} times. Include more of the surrounding text."
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_with_one_blank_line() {
        assert_eq!(append_block("", " a "), "a");
        assert_eq!(append_block("a\n\n\n", "\nb"), "a\n\nb");
        assert_eq!(append_block("a", "  "), "a");
    }

    #[test]
    fn replaces_despite_straightened_typography() {
        let text = "«\u{202F}Non\u{202F}», dit-elle. L\u{2019}hiver venait.";
        assert_eq!(
            replace_once(text, "L'hiver venait.", "L\u{2019}été venait.").unwrap(),
            "«\u{202F}Non\u{202F}», dit-elle. L\u{2019}été venait."
        );
    }

    #[test]
    fn refuses_missing_or_ambiguous_text() {
        assert!(replace_once("a b a", "a", "c").unwrap_err().to_string().contains("2 times"));
        assert!(replace_once("a b a", "z", "c").is_err());
        assert!(replace_once("a b a", " ", "c").is_err());
    }

    #[test]
    fn images_follow_their_paragraph() {
        let id = ImageId::new();
        let text = "One lamp.\n\nTwo lamps.";
        assert_eq!(
            insert_image(text, &id, "A [lamp]", Some("One")),
            format!("One lamp.\n\n![A  lamp](image:{id})\n\nTwo lamps.")
        );
        for anchor in [Some("Two"), Some("absent"), None] {
            assert_eq!(insert_image(text, &id, "", anchor), format!("{text}\n\n![](image:{id})"));
        }
    }
}
