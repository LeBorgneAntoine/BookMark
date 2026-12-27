//! Paper laid over the closed book, for the readers that are not the book itself: one long
//! column, or pages as large as the screen.

use bookmark_ui::motion::{Glide, ease_in_out};

use super::{Stage, View};

/// How fast the paper covers the closed book.
const HASTE: f32 = 14.0;

pub(super) struct Veil {
    /// Whether the paper covers the closed book, and how much of it is there.
    pub open: bool,
    pub seen: Glide,
    /// Whether the closed book shows under the paper while it comes.
    pub covers_book: bool,
}

impl Default for Veil {
    fn default() -> Self {
        Self { open: false, seen: Glide::new(0.0, HASTE), covers_book: true }
    }
}

impl Stage {
    /// Whether the text is on paper laid over the book, rather than in it.
    pub(super) fn is_veiled(&self) -> bool {
        self.view() != View::Book
    }

    /// How much of the closed book is not covered.
    pub fn uncovered(&self) -> f32 {
        if self.is_veiled() { 1.0 - ease_in_out(self.veil.seen.at) } else { 1.0 }
    }

    /// Whether anything of the book itself is on screen.
    pub(super) fn shows_book(&self) -> bool {
        !self.is_veiled() || (self.veil.covers_book && self.veil.seen.at < 1.0)
    }

    /// Lays the paper down, or takes it away.
    pub(super) fn cover_book(&mut self, open: bool, at_once: bool) {
        self.veil.open = open;
        self.veil.covers_book = true;
        if open && !self.is_changing() {
            self.wait_for_text();
        }
        if at_once {
            self.veil.seen = Glide::new(if open { 1.0 } else { 0.0 }, HASTE);
        }
    }

    /// Returns whether the paper needs another frame.
    pub(super) fn tick_veil(&mut self, seconds: f32) -> bool {
        let to = if self.veil.open { 1.0 } else { 0.0 };
        let seen = &mut self.veil.seen;
        seen.advance(to, seconds);
        let settled = (seen.at - to).abs() < 0.004;
        if settled {
            *seen = Glide::new(to, HASTE);
        }
        !settled
    }
}
