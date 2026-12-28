//! The changelogs, read by the application.

use semver::Version;

const ENGLISH: &str = include_str!("../../../../CHANGELOG.md");
const FRENCH: &str = include_str!("../../../../CHANGELOG.fr.md");

/// What a version brought.
#[derive(Debug, Clone, PartialEq)]
pub struct Notes {
    /// None for what is not published yet.
    pub version: Option<Version>,
    pub entries: Vec<&'static str>,
}

fn parse(source: &'static str) -> Vec<Notes> {
    let mut all: Vec<Notes> = Vec::new();
    for line in source.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            let version = Version::parse(title.trim()).ok();
            all.push(Notes { version, entries: Vec::new() });
        } else if let (Some(entry), Some(notes)) = (line.strip_prefix("- "), all.last_mut()) {
            notes.entries.push(entry.trim());
        }
    }
    all
}

/// What came after `before`, the newest first, or only the newest. What has no translation is
/// in English.
pub fn since(before: Option<&Version>, language: &str) -> Vec<Notes> {
    let translated = if language == "fr" { parse(FRENCH) } else { Vec::new() };
    let mut all: Vec<_> = parse(ENGLISH)
        .into_iter()
        .filter(|notes| notes.version.is_some() || cfg!(debug_assertions))
        .filter(|notes| !notes.entries.is_empty())
        .collect();
    match before {
        Some(before) => {
            all.retain(|notes| notes.version.as_ref().is_none_or(|version| version > before));
        }
        None => all.truncate(1),
    }
    for notes in &mut all {
        if let Some(other) = translated.iter().find(|other| other.version == notes.version) {
            notes.entries.clone_from(&other.entries);
        }
    }
    all
}

/// Longest beginning that is shown as a title.
const TITLE: usize = 76;

/// An entry as its title, if it begins with one, and the rest.
pub fn split(entry: &str) -> (Option<String>, String) {
    let entry = entry.replace('`', "");
    let end = [": ", ". "].iter().filter_map(|mark| entry.find(mark)).min();
    match end {
        Some(end) if entry[..end].chars().count() <= TITLE => {
            let rest = entry[end + 1..].trim();
            let mut letters = rest.chars();
            let first = letters.next().into_iter().flat_map(char::to_uppercase);
            (Some(entry[..end].trim().to_owned()), first.chain(letters).collect())
        }
        _ => (None, entry),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_changelogs_tell_the_same_in_every_language() {
        let french = parse(FRENCH);
        let english = parse(ENGLISH);
        assert!(!french.is_empty());
        for (index, notes) in french.iter().enumerate() {
            let other = &english[index];
            assert_eq!(notes.version, other.version, "same versions, in the same order");
            assert_eq!(notes.entries.len(), other.entries.len(), "{:?}", notes.version);
        }
    }

    #[test]
    fn only_what_came_after_the_last_version_is_told() {
        let versions = |before: Option<&str>| -> Vec<_> {
            let before = before.map(|before| Version::parse(before).unwrap());
            since(before.as_ref(), "en").into_iter().filter_map(|notes| notes.version).collect()
        };
        let told = versions(Some("0.2.1"));
        assert!(told.contains(&Version::new(0, 3, 0)) && told.contains(&Version::new(0, 2, 2)));
        assert!(!told.contains(&Version::new(0, 2, 1)));
        assert!(told.is_sorted_by(|a, b| a > b));
        assert!(versions(Some("99.0.0")).is_empty());
        assert!(since(None, "fr").len() == 1);
    }

    #[test]
    fn an_entry_begins_with_its_title() {
        let (title, text) = split("Read by scrolling: one button does it. `F11` too");
        assert_eq!(title.as_deref(), Some("Read by scrolling"));
        assert_eq!(text, "One button does it. F11 too");
        assert_eq!(split("Lire en continu : un bouton").0.as_deref(), Some("Lire en continu"));
        assert_eq!(split("No title here"), (None, "No title here".into()));
        assert_eq!(split(&format!("{}: end", "long ".repeat(30))).0, None);
    }
}
