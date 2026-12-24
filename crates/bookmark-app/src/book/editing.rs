//! Where the author wants to write, from a click on a page.

use std::sync::Arc;

use gpui_component::input::Position;

/// A click on the text, until its paragraph can be edited. The pages may be laid out again
/// meanwhile, because leaving a paragraph for another saves the first one.
pub struct Wanted {
    pub chapter: usize,
    /// The chapter as it was when clicked.
    pub source: Arc<str>,
    pub page: usize,
    pub spot: Spot,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    /// In a block that starts at `block`, with the cursor at `cursor`.
    Block { block: usize, cursor: usize },
    /// Below the text, this far down the page: a new paragraph.
    End { y: f32 },
}

/// Where a position of `old` is in `new`, when one paragraph elsewhere changed between them.
pub fn follow(old: &str, new: &str, position: usize) -> Option<usize> {
    let (before, after) = old.split_at_checked(position)?;
    if new.ends_with(after) {
        Some(new.len() - after.len())
    } else {
        new.starts_with(before).then_some(position)
    }
}

/// The line and column of a position, as text fields count them.
pub fn cursor(text: &str, position: usize) -> Position {
    let before = text.get(..position).unwrap_or(text);
    let line = before.matches('\n').count();
    let column = before.rsplit('\n').next().unwrap_or_default().chars().count();
    Position::new(line as u32, column as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "One.\n\nTwo.\n\nThree.";

    #[test]
    fn a_paragraph_is_found_again_after_another_changed() {
        let two = OLD.find("Two").unwrap();
        let above = "One, longer.\n\nTwo.\n\nThree.";
        assert_eq!(follow(OLD, above, two), above.find("Two"));
        assert_eq!(follow(OLD, "One.\n\nTwo.\n\n3.", two), Some(two));
        assert_eq!(follow(OLD, OLD, two), Some(two));
    }

    #[test]
    fn a_paragraph_that_is_gone_is_not_replaced_by_another() {
        let two = OLD.find("Two").unwrap();
        assert_eq!(follow(OLD, "Something else.", two), None);
    }

    #[test]
    fn the_cursor_counts_characters_not_bytes() {
        assert_eq!(cursor("Été", 5), Position::new(0, 3));
        assert_eq!(cursor("Un\nété là", 3 + 5), Position::new(1, 3));
        assert_eq!(cursor("Un", 99), Position::new(0, 2));
    }
}
