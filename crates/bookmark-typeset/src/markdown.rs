//! The part of Markdown that prose needs.
//!
//! Every piece keeps its position in the source, so a selection or an edit made on
//! the page can be traced back to the manuscript.

use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    /// Where the block is in the source, markup included.
    pub source: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph(Text),
    Heading(Text),
    Quote(Text),
    /// A scene break.
    Break,
    Image {
        id: String,
        caption: String,
    },
}

/// Text without its markup.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Text {
    pub plain: String,
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Run {
    /// Range in [`Text::plain`].
    pub range: Range<usize>,
    /// Position of the start of the run, from the start of the block.
    pub source: usize,
    pub bold: bool,
    pub italic: bool,
}

impl Text {
    /// Position in the block's source of a position in the plain text.
    pub fn to_source(&self, position: usize) -> usize {
        self.runs
            .iter()
            .rev()
            .find(|run| run.range.start <= position)
            .map_or(position, |run| run.source + (position - run.range.start))
    }

    fn push(&mut self, c: char, source: usize, bold: bool, italic: bool) {
        let start = self.plain.len();
        self.plain.push(c);
        let end = self.plain.len();
        match self.runs.last_mut() {
            Some(run)
                if run.bold == bold
                    && run.italic == italic
                    && run.source + run.range.len() == source =>
            {
                run.range.end = end;
            }
            _ => self.runs.push(Run { range: start..end, source, bold, italic }),
        }
    }
}

pub fn parse(source: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut open: Option<(Range<usize>, bool)> = None;
    let mut start = 0;
    for line in source.split_inclusive('\n') {
        let range = start..start + line.trim_end().len();
        start += line.len();
        let text = line.trim();
        let quote = text.starts_with('>');
        let standalone = if text.is_empty() { None } else { standalone(text, line, &range) };

        if text.is_empty() || standalone.is_some() {
            close(&mut blocks, source, &mut open);
            blocks.extend(standalone);
            continue;
        }
        match &mut open {
            Some((current, current_quote)) if *current_quote == quote => current.end = range.end,
            _ => {
                close(&mut blocks, source, &mut open);
                let indent = line.len() - line.trim_start().len();
                open = Some((range.start + indent..range.end, quote));
            }
        }
    }
    close(&mut blocks, source, &mut open);
    blocks
}

fn close(blocks: &mut Vec<Block>, source: &str, open: &mut Option<(Range<usize>, bool)>) {
    if let Some((range, quote)) = open.take() {
        let text = inline(&source[range.clone()], 0, quote);
        let kind = if quote { BlockKind::Quote(text) } else { BlockKind::Paragraph(text) };
        blocks.push(Block { kind, source: range });
    }
}

/// Blocks that take exactly one line.
fn standalone(text: &str, line: &str, range: &Range<usize>) -> Option<Block> {
    let indent = line.len() - line.trim_start().len();
    let source = range.start + indent..range.end;
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let is_break = compact.len() >= 3
        && ["*", "-", "_"].iter().any(|mark| compact.chars().all(|c| mark.contains(c)));
    if is_break || text == "⁂" {
        return Some(Block { kind: BlockKind::Break, source });
    }
    let level = text.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&level) && text[level..].starts_with(' ') {
        let skip = text.len() - text[level..].trim_start().len();
        return Some(Block { kind: BlockKind::Heading(inline(text, skip, false)), source });
    }
    let (caption, rest) = text.strip_prefix("![")?.split_once("](image:")?;
    let id = rest.strip_suffix(')')?;
    let kind = BlockKind::Image { id: id.to_owned(), caption: caption.to_owned() };
    Some(Block { kind, source })
}

/// Reads emphasis. A marker without a partner is ordinary text.
fn inline(source: &str, skip: usize, quote: bool) -> Text {
    let mut text = Text::default();
    let (mut bold, mut italic) = (false, false);
    let mut at = skip;
    let mut line_start = true;
    while let Some(c) = source[at..].chars().next() {
        if quote && line_start && matches!(c, '>' | ' ') {
            at += 1;
            continue;
        }
        line_start = c == '\n';
        let rest = &source[at..];
        if c == '\\' && rest[1..].starts_with(|n: char| n.is_ascii_punctuation()) {
            text.push(rest.as_bytes()[1] as char, at + 1, bold, italic);
            at += 2;
        } else if rest.starts_with("**") {
            if marker(source, at, "**", bold) {
                bold = !bold;
            } else {
                text.push('*', at, bold, italic);
                text.push('*', at + 1, bold, italic);
            }
            at += 2;
        } else if matches!(c, '*' | '_') && marker(source, at, &rest[..1], italic) {
            italic = !italic;
            at += 1;
        } else {
            text.push(c, at, bold, italic);
            at += c.len_utf8();
        }
    }
    text
}

/// Whether the marker at `at` closes an open emphasis, or opens one that is closed later.
fn marker(source: &str, at: usize, mark: &str, open: bool) -> bool {
    let before = source[..at].chars().next_back();
    let after = source[at + mark.len()..].chars().next();
    let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let is_space = |c: Option<char>| c.is_none_or(char::is_whitespace);
    // Underscores inside a word belong to the word.
    if mark == "_" && is_word(before) && is_word(after) {
        return false;
    }
    if open {
        !is_space(before)
    } else {
        !is_space(after) && source[at + mark.len()..].contains(mark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(kind: &BlockKind) -> &str {
        match kind {
            BlockKind::Paragraph(t) | BlockKind::Heading(t) | BlockKind::Quote(t) => &t.plain,
            BlockKind::Break => "***",
            BlockKind::Image { id, .. } => id,
        }
    }

    #[test]
    fn splits_blocks_and_keeps_their_position() {
        let source = "# One\nFirst line\nsecond line\n\n  Next.\n***\n> Said\n> she\n![A lamp](image:ab)\nEnd";
        let blocks = parse(source);
        let texts: Vec<_> = blocks.iter().map(|b| plain(&b.kind)).collect();
        assert_eq!(
            texts,
            ["One", "First line\nsecond line", "Next.", "***", "Said\nshe", "ab", "End"]
        );
        assert_eq!(&source[blocks[2].source.clone()], "Next.");
        assert_eq!(&source[blocks[4].source.clone()], "> Said\n> she");
        assert!(matches!(&blocks[5].kind, BlockKind::Image { caption, .. } if caption == "A lamp"));
    }

    #[test]
    fn reads_emphasis_and_maps_it_back() {
        let source = "A *very **dark*** night, 2 * 3 * 4, snake_case_name \\*so\\*";
        let BlockKind::Paragraph(text) = &parse(source)[0].kind else { panic!() };
        assert_eq!(text.plain, "A very dark night, 2 * 3 * 4, snake_case_name *so*");
        let run = |word: &str| {
            let at = text.plain.find(word).unwrap();
            text.runs.iter().find(|r| r.range.contains(&at)).unwrap()
        };
        assert!(run("very").italic && !run("very").bold);
        assert!(run("dark").italic && run("dark").bold);
        assert!(!run("night").italic && !run("night").bold);
        for word in ["very", "dark", "night", "snake", "so"] {
            let at = text.to_source(text.plain.find(word).unwrap());
            assert!(source[at..].starts_with(word), "{word}");
        }
    }

    #[test]
    fn unfinished_markup_is_ordinary_text() {
        for source in ["*open", "a ** b", "![x](image:", "#hashtag"] {
            assert_eq!(plain(&parse(source)[0].kind), source);
        }
        assert!(parse(" \n\n ").is_empty());
    }
}
