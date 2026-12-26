//! Finding and replacing a passage that somebody quoted.

use std::ops::Range;

/// Where a passage appears in a text.
///
/// Models often straighten quotes and spaces when they copy text, so those differences are
/// tolerated when nothing matches exactly.
pub fn occurrences(content: &str, passage: &str) -> Vec<Range<usize>> {
    if passage.is_empty() {
        return Vec::new();
    }
    let exact: Vec<_> = content.match_indices(passage).map(|(i, m)| i..i + m.len()).collect();
    if exact.is_empty() { alike(content, passage) } else { exact }
}

/// The only place where a passage appears.
pub fn only(content: &str, passage: &str) -> Option<Range<usize>> {
    match occurrences(content, passage).as_slice() {
        [range] => Some(range.clone()),
        _ => None,
    }
}

/// Puts `new` in place of a range. Nothing in its place leaves neither two spaces nor an
/// empty paragraph.
pub fn replace(content: &str, range: &Range<usize>, new: &str) -> String {
    let (before, after) = (&content[..range.start], &content[range.end..]);
    if !new.is_empty() {
        return format!("{before}{new}{after}");
    }
    let (start, end) = (before.trim_end(), after.trim_start());
    if start.is_empty() || end.is_empty() {
        return format!("{start}{end}");
    }
    let (left, right) = (&before[start.len()..], &after[..after.len() - end.len()]);
    let lines = |gap: &str| gap.matches('\n').count();
    let gap = if left.is_empty() || lines(right) > lines(left) { right } else { left };
    format!("{start}{gap}{end}")
}

/// Adds a block after existing text, separated by one blank line.
pub fn append_block(content: &str, addition: &str) -> String {
    let (content, addition) = (content.trim_end(), addition.trim());
    match (content.is_empty(), addition.is_empty()) {
        (true, _) => addition.to_owned(),
        (_, true) => content.to_owned(),
        _ => format!("{content}\n\n{addition}"),
    }
}

/// Occurrences that match once quotes, dashes and spaces are normalised.
fn alike(content: &str, passage: &str) -> Vec<Range<usize>> {
    let haystack: Vec<(usize, char)> =
        content.char_indices().map(|(i, c)| (i, normalize(c))).collect();
    let needle: Vec<char> = passage.chars().map(normalize).collect();
    if needle.len() > haystack.len() {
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
    fn passages_are_found_despite_straightened_typography() {
        let text = "«\u{202F}Non\u{202F}», dit-elle. L\u{2019}hiver venait.";
        let range = only(text, "L'hiver venait.").unwrap();
        assert_eq!(&text[range], "L\u{2019}hiver venait.");
        assert_eq!(occurrences("a b a", "a").len(), 2);
        assert_eq!(only("a b a", "a"), None);
        assert!(occurrences("a", "").is_empty() && occurrences("a", "abc").is_empty());
    }

    #[test]
    fn a_removed_passage_leaves_no_hole() {
        let without = |text: &str, passage: &str| replace(text, &only(text, passage).unwrap(), "");
        assert_eq!(without("One. Two. Three.", "Two."), "One. Three.");
        assert_eq!(without("One.\n\nTwo.\n\nThree.", "Two."), "One.\n\nThree.");
        assert_eq!(without("One. Two.\n\nThree.", "Two."), "One.\n\nThree.");
        assert_eq!(without("One.\n\nTwo. Three.", "Two."), "One.\n\nThree.");
        assert_eq!(without("One. Two.", "Two."), "One.");
        assert_eq!(without("One. Two.", "One."), "Two.");
        assert_eq!(without("One, very, two.", ", very"), "One, two.");
    }
}
