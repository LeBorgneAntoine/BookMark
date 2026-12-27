//! Who is on the pages being read, and why.
//!
//! Names are found in the text itself, at no cost and at once. What an AI noted about the
//! scenes of a chapter adds those who are there without being named, and says why everybody is.

use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::{
    Error, Result,
    context::{ContextEntry, ContextKind, find_by_name},
    id::ContextId,
    passage::occurrences,
};

/// Scenes kept for one chapter.
const MOST_SCENES: usize = 60;
/// Longer than this, a reason is not read at a glance.
const LONGEST_REASON: usize = 240;
/// Text written after the notes that they may still speak for.
const TOLERANCE: usize = 300;
const LONGEST_EXCERPT: usize = 150;

/// What is known about the scenes of a chapter.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cast {
    /// Length of the text the notes were made from.
    pub read: usize,
    pub scenes: Vec<Scene>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    /// The words it begins with, to find it again after the text has changed.
    pub start: String,
    pub present: Vec<Presence>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Presence {
    pub name: String,
    pub why: String,
}

impl Cast {
    /// Checks notes against the chapter they are about.
    pub fn new(content: &str, scenes: Vec<Scene>) -> Result<Self> {
        let clean = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut kept = Vec::new();
        let mut from = 0;
        for (index, mut scene) in scenes.into_iter().take(MOST_SCENES).enumerate() {
            scene.start = scene.start.trim().to_owned();
            // The first one begins with the chapter, however it was quoted.
            if index > 0 {
                let Some(at) = found_after(content, &scene.start, from) else { continue };
                from = at;
            }
            for one in &mut scene.present {
                one.name = clean(&one.name);
                one.why = shortened(&clean(&one.why), LONGEST_REASON);
            }
            scene.present.retain(|one| !one.name.is_empty());
            kept.push(scene);
        }
        if kept.iter().all(|scene| scene.present.is_empty()) {
            return Err(Error::Invalid("nobody is in these scenes".into()));
        }
        Ok(Self { read: content.len(), scenes: kept })
    }

    /// Scenes with the part of the chapter they take, as far as they can still be found.
    fn placed(&self, content: &str) -> Vec<(Range<usize>, &Scene)> {
        let mut placed: Vec<(Range<usize>, &Scene)> = Vec::new();
        let mut from = 0;
        for (index, scene) in self.scenes.iter().enumerate() {
            let at = if index == 0 { Some(0) } else { found_after(content, &scene.start, from) };
            let Some(at) = at else { continue };
            from = at;
            if let Some((last, _)) = placed.last_mut() {
                last.end = at;
            }
            placed.push((at..content.len(), scene));
        }
        if let Some((last, _)) = placed.last_mut() {
            last.end = content.len().min(self.read + TOLERANCE).max(last.start);
        }
        placed
    }

    /// Whether the notes still say who is in this part of the chapter.
    pub fn explains(&self, content: &str, seen: &Range<usize>) -> bool {
        let much_shorter = content.len() * 10 < self.read * 8;
        let found = self.placed(content).len();
        !much_shorter && seen.end <= self.read + TOLERANCE && found * 2 >= self.scenes.len()
    }
}

/// Somebody on the pages being read.
#[derive(Debug, Clone, PartialEq)]
pub struct Present {
    pub name: String,
    /// What is remembered about them, if anything is.
    pub entry: Option<ContextId>,
    /// Why they are here, or nothing when no notes tell it.
    pub why: Option<String>,
    /// The sentence that names them.
    pub excerpt: Option<String>,
    /// Named by the text while the notes do not count them among those who are there.
    pub only_named: bool,
}

/// Who is in a part of a chapter: those of the scenes first, in their order, then those who
/// are only named.
pub fn present(
    entries: &[ContextEntry],
    cast: Option<&Cast>,
    content: &str,
    seen: &Range<usize>,
) -> Vec<Present> {
    let Some(text) = content.get(seen.clone()) else { return Vec::new() };
    let characters: Vec<_> =
        entries.iter().filter(|entry| entry.data.kind == ContextKind::Character).collect();
    let names: Vec<_> = characters.iter().map(|entry| entry.data.name.as_str()).collect();
    let mut named = mentions(text, &names);
    let mut found: Vec<(Present, usize)> = Vec::new();
    let explained = cast.filter(|cast| cast.explains(content, seen));
    for (range, scene) in explained.map(|cast| cast.placed(content)).unwrap_or_default() {
        // A few words of a scene at the edge of the screen are not worth its whole cast.
        let shared = range.end.min(seen.end).saturating_sub(range.start.max(seen.start));
        if shared == 0 || (shared < 80 && shared * 3 < seen.len()) {
            continue;
        }
        for one in &scene.present {
            let known = characters
                .iter()
                .position(|entry| find_by_name(std::slice::from_ref(entry), &one.name).is_some())
                .or_else(|| mentions(&one.name, &names).iter().position(Option::is_some));
            let name = known.map_or(one.name.as_str(), |index| names[index]);
            if found.iter().any(|(other, _)| other.name == name) {
                continue;
            }
            let at = known.and_then(|index| named[index].take());
            let someone = Present {
                name: name.to_owned(),
                entry: known.map(|index| characters[index].id.clone()),
                why: Some(one.why.clone()).filter(|why| !why.is_empty()),
                excerpt: at.map(|at| sentence(content, seen.start + at)),
                only_named: false,
            };
            let rank = found.len();
            found.push((someone, rank));
        }
    }
    let first = found.len();
    for (index, at) in named.into_iter().enumerate() {
        let Some(at) = at else { continue };
        if found.iter().any(|(other, _)| other.name == names[index]) {
            continue;
        }
        let someone = Present {
            name: names[index].to_owned(),
            entry: Some(characters[index].id.clone()),
            why: None,
            excerpt: Some(sentence(content, seen.start + at)),
            only_named: explained.is_some(),
        };
        found.push((someone, first + at));
    }
    found.sort_by_key(|(_, rank)| *rank);
    found.into_iter().map(|(someone, _)| someone).collect()
}

/// Words that go with a name without telling who it is.
const TITLES: [&str; 67] = [
    "the",
    "old",
    "young",
    "little",
    "big",
    "mr",
    "mrs",
    "ms",
    "miss",
    "dr",
    "doctor",
    "captain",
    "sergeant",
    "inspector",
    "detective",
    "professor",
    "father",
    "mother",
    "brother",
    "sister",
    "uncle",
    "aunt",
    "sir",
    "lady",
    "lord",
    "king",
    "queen",
    "prince",
    "princess",
    "saint",
    "and",
    "le",
    "la",
    "les",
    "un",
    "une",
    "du",
    "de",
    "des",
    "et",
    "mme",
    "mlle",
    "monsieur",
    "madame",
    "mademoiselle",
    "docteur",
    "capitaine",
    "inspecteur",
    "inspectrice",
    "commissaire",
    "professeur",
    "père",
    "mère",
    "frère",
    "sœur",
    "oncle",
    "tante",
    "roi",
    "reine",
    "vieux",
    "vieille",
    "jeune",
    "petit",
    "petite",
    "van",
    "von",
    "l",
];

/// The letter that stands for somebody without a portrait: an M for "Old Marec".
pub fn initial(name: &str) -> String {
    let words = words(name);
    let telling = words.iter().find(|(_, word)| !TITLES.contains(&word.to_lowercase().as_str()));
    let word = telling.or(words.first()).map_or("", |(_, word)| word);
    word.chars().take(1).flat_map(char::to_uppercase).collect()
}

/// Where each of these names first appears in a text. People are often called by part of their
/// name, which counts as long as it is nobody else's.
fn mentions(text: &str, names: &[&str]) -> Vec<Option<usize>> {
    let words = words(text);
    let split: Vec<Vec<String>> = names
        .iter()
        .map(|name| self::words(name).into_iter().map(|(_, word)| word.to_owned()).collect())
        .collect();
    let telling = |word: &str| {
        word.chars().count() >= 2
            && word.chars().next().is_some_and(char::is_uppercase)
            && !TITLES.contains(&word.to_lowercase().as_str())
    };
    split
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let whole = whole(&words, name);
            let part = words.iter().find(|(_, word)| {
                telling(word)
                    && name.iter().any(|part| part == word)
                    && split.iter().enumerate().all(|(other, parts)| {
                        other == index || !parts.iter().any(|part| part == word)
                    })
            });
            [whole, part.map(|(at, _)| *at)].into_iter().flatten().min()
        })
        .collect()
}

/// Where a whole name appears. Without its article: "The Keeper" is also "the keeper".
fn whole(words: &[(usize, &str)], name: &[String]) -> Option<usize> {
    const ARTICLES: [&str; 5] = ["the", "le", "la", "les", "l"];
    let (name, common) = match name {
        [first, rest @ ..] if !rest.is_empty() && ARTICLES.contains(&&*first.to_lowercase()) => {
            (rest, true)
        }
        name => (name, name.len() > 1),
    };
    // A single common word, such as "Will", counts only with its capital.
    let same = |a: &str, b: &str| {
        if common || TITLES.contains(&b.to_lowercase().as_str()) {
            a.to_lowercase() == b.to_lowercase()
        } else {
            a == b
        }
    };
    if name.is_empty() {
        return None;
    }
    words
        .windows(name.len())
        .find(|words| words.iter().zip(name).all(|((_, a), b)| same(a, b)))
        .map(|words| words[0].0)
}

fn words(text: &str) -> Vec<(usize, &str)> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(at),
            (false, Some(from)) => {
                words.push((from, &text[from..at]));
                start = None;
            }
            _ => {}
        }
    }
    words
}

fn found_after(content: &str, quote: &str, from: usize) -> Option<usize> {
    let found = occurrences(content, quote).into_iter().map(|range| range.start);
    found.into_iter().find(|at| *at >= from)
}

/// The sentence around a position, without its Markdown.
fn sentence(content: &str, at: usize) -> String {
    let ends = |c: char| matches!(c, '.' | '!' | '?' | '…' | '\n');
    let before = content[..at]
        .rfind(ends)
        .map_or(0, |end| end + content[end..].chars().next().map_or(0, char::len_utf8));
    let after = content[at..].char_indices().find(|(_, c)| ends(*c));
    let after = after.map_or(content.len(), |(end, c)| at + end + c.len_utf8());
    let text: String = content[before..after].chars().filter(|c| !"*_#>".contains(*c)).collect();
    // What closed the sentence before does not belong to this one.
    let text = text.trim_start_matches(|c: char| c.is_whitespace() || "”»\")".contains(c));
    shortened(text.trim(), LONGEST_EXCERPT)
}

fn shortened(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let start: String = text.chars().take(most).collect();
    let start = start.rsplit_once(' ').map_or(start.as_str(), |(start, _)| start);
    format!("{start}…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::ContextData;

    fn people(names: &[&str]) -> Vec<ContextEntry> {
        names
            .iter()
            .map(|name| ContextEntry {
                id: ContextId::new(),
                data: ContextData {
                    kind: ContextKind::Character,
                    name: (*name).into(),
                    summary: "A secret".into(),
                    details: String::new(),
                    pinned: false,
                    related: Vec::new(),
                    portrait: None,
                },
            })
            .collect()
    }

    fn scene(start: &str, present: &[(&str, &str)]) -> Scene {
        let present =
            present.iter().map(|(name, why)| Presence { name: (*name).into(), why: (*why).into() });
        Scene { start: start.into(), present: present.collect() }
    }

    fn names(present: &[Present]) -> Vec<&str> {
        present.iter().map(|one| one.name.as_str()).collect()
    }

    #[test]
    fn people_are_recognised_by_part_of_their_name() {
        let names = ["Ada Kerr", "Old Marec", "Tom Kerr", "The Keeper", "Will"];
        let found = |text: &str| {
            let found = mentions(text, &names);
            let found: Vec<_> = (0..names.len()).filter(|index| found[*index].is_some()).collect();
            found
        };
        assert_eq!(found("Marec looked at Ada."), [0, 1]);
        assert_eq!(found("The old man will adapt."), [] as [usize; 0]);
        assert_eq!(found("The Kerrs, a Kerr."), [] as [usize; 0], "which one?");
        assert_eq!(found("Ada Kerr saw the keeper, and Will."), [0, 3, 4]);
        assert_eq!(found("L’été, Adam et l’Ada."), [0]);
    }

    #[test]
    fn an_initial_is_the_one_of_the_name() {
        let names = ["Ada Lefèvre", "Old Marec", "élodie", "The Captain", "l’Ours", "?"];
        assert_eq!(names.map(initial), ["A", "M", "É", "T", "O", ""]);
    }

    #[test]
    fn those_on_the_page_come_in_the_order_of_the_text() {
        let entries = people(&["Ada Kerr", "Old Marec", "Tom"]);
        let text = "*Tom* had gone.\n\nThe boat left. “Turn back,” said Marec. Ada laughed! Night.";
        let here = present(&entries, None, text, &(15..text.len()));
        assert_eq!(names(&here), ["Old Marec", "Ada Kerr"]);
        assert_eq!(here[0].excerpt.as_deref(), Some("“Turn back,” said Marec."));
        assert_eq!(here[1].excerpt.as_deref(), Some("Ada laughed!"));
        assert!(here.iter().all(|one| one.why.is_none() && !one.only_named));
        assert_eq!(names(&present(&entries, None, text, &(0..15))), ["Tom"]);
        // Nothing of what is remembered about them is given away.
        assert!(!format!("{here:?}").contains("secret"));
    }

    #[test]
    fn notes_tell_who_is_there_and_why() {
        let entries = people(&["Ada Kerr", "Tom"]);
        let first = "I climbed the stairs, thinking of Tom. ".repeat(4);
        let second = "The door opened. She came in with the lamp. ".repeat(4);
        let text = format!("{first}\n\n{second}");
        let cast = Cast::new(
            &text,
            vec![
                scene("not the exact words", &[("The narrator", " Climbs\n to the lamp ")]),
                scene("The door opened.", &[("Ada", "Brings the lamp"), ("The narrator", "")]),
                scene("Never written.", &[("Tom", "Is a ghost")]),
            ],
        )
        .unwrap();
        assert_eq!(cast.scenes.len(), 2, "a scene nobody can find is left out");

        let here = present(&entries, Some(&cast), &text, &(0..first.len()));
        assert_eq!(names(&here), ["The narrator", "Tom"]);
        assert_eq!(here[0].why.as_deref(), Some("Climbs to the lamp"));
        assert!(here[0].entry.is_none() && here[1].only_named);

        let here = present(&entries, Some(&cast), &text, &(first.len() + 2..text.len()));
        assert_eq!(names(&here), ["Ada Kerr", "The narrator"]);
        assert_eq!(here[0].why.as_deref(), Some("Brings the lamp"));
        assert_eq!(here[0].entry.as_ref(), Some(&entries[0].id));
    }

    #[test]
    fn notes_do_not_speak_for_what_was_written_since() {
        let text = "Ada waits by the door. ".repeat(20);
        let cast = Cast::new(&text, vec![scene("Ada", &[("Ada", "Waits")])]).unwrap();
        let longer = format!("{text}\n\n{}", "Marec comes. ".repeat(60));
        assert!(cast.explains(&longer, &(0..200)));
        assert!(!cast.explains(&longer, &(400..longer.len())));
        assert!(!cast.explains("Another text.", &(0..10)));
        assert!(Cast::new(&text, vec![scene("Ada", &[])]).is_err());
    }
}
