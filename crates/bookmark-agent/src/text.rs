//! Edits on Markdown text.

use bookmark_core::{Error, Result, id::ImageId};

/// Adds a block after existing text, separated by one blank line.
pub fn append_block(content: &str, addition: &str) -> String {
    let (content, addition) = (content.trim_end(), addition.trim());
    match (content.is_empty(), addition.is_empty()) {
        (true, _) => addition.to_owned(),
        (_, true) => content.to_owned(),
        _ => format!("{content}\n\n{addition}"),
    }
}

/// Replaces the only occurrence of `old`.
///
/// Models often straighten quotes and spaces when they copy text, so those
/// differences are tolerated.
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
        .and_then(|a| find_all(content, a).into_iter().next())
        .and_then(|range| content[range.end..].find("\n\n").map(|end| range.end + end));
    match position {
        Some(at) => format!("{}\n\n{markup}{}", &content[..at], &content[at..]),
        None => append_block(content, &markup),
    }
}

fn find_once(content: &str, needle: &str) -> Result<std::ops::Range<usize>> {
    if needle.is_empty() {
        return Err(Error::Invalid("old_text is empty".into()));
    }
    let mut matches: Vec<_> = content.match_indices(needle).map(|(i, m)| i..i + m.len()).collect();
    if matches.is_empty() {
        matches = find_all(content, needle);
    }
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

/// Occurrences that match once quotes, dashes and spaces are normalised.
fn find_all(content: &str, needle: &str) -> Vec<std::ops::Range<usize>> {
    let haystack: Vec<(usize, char)> =
        content.char_indices().map(|(i, c)| (i, normalize(c))).collect();
    let needle: Vec<char> = needle.chars().map(normalize).collect();
    if needle.is_empty() || needle.len() > haystack.len() {
        return Vec::new();
    }
    (0..=haystack.len() - needle.len())
        .filter(|&i| haystack[i..i + needle.len()].iter().map(|(_, c)| c).eq(needle.iter()))
        .map(|i| {
            let end = haystack.get(i + needle.len()).map_or(content.len(), |(at, _)| *at);
            haystack[i].0..end
        })
        .collect()
}

fn normalize(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{02BC}' => '\'',
        '\u{201C}' | '\u{201D}' => '"',
        '\u{2013}' | '\u{2014}' => '-',
        '\u{00A0}' | '\u{202F}' | '\n' => ' ',
        c => c,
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
