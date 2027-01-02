//! What the guided tour shows, in order. A new feature that has a button gets a stop here,
//! with the version it came in, and its button a [`bookmark_ui::landmark`] of the same name.

use bookmark_ui::IconName;
use gpui::SharedString;
use semver::Version;

use crate::tr;

/// Where the window must be for something to be there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Room {
    /// The library, when it has no book to open.
    Library,
    Book,
    Anywhere,
}

pub struct Stop {
    pub landmark: &'static str,
    pub since: Version,
    pub room: Room,
    pub icon: IconName,
    pub title: fn() -> SharedString,
    pub text: fn() -> SharedString,
}

macro_rules! stop {
    ($landmark:literal, $since:expr, $room:ident, $icon:ident, $title:literal, $text:literal) => {
        Stop {
            landmark: $landmark,
            since: Version::new($since.0, $since.1, $since.2),
            room: Room::$room,
            icon: IconName::$icon,
            title: || tr!($title),
            text: || tr!($text),
        }
    };
}

static STOPS: [Stop; 14] = [
    stop!("new-book", (0, 4, 0), Library, Plus, "library.new_book", "tour.new_book"),
    stop!("back", (0, 1, 0), Book, Library, "shell.library", "tour.library"),
    stop!("contents", (0, 1, 0), Book, PanelLeft, "contents.title", "tour.contents"),
    stop!("scroll", (0, 3, 0), Book, GalleryVertical, "book.scroll", "tour.scroll"),
    stop!("full", (0, 3, 0), Book, Fullscreen, "book.full", "tour.full"),
    stop!("edit", (0, 2, 1), Book, SquarePen, "book.edit", "tour.edit"),
    stop!("remarks", (0, 2, 3), Book, Glasses, "remarks.title", "tour.remarks"),
    stop!("cast", (0, 5, 0), Book, Users, "cast.title", "tour.cast"),
    stop!("context", (0, 3, 0), Book, PanelRight, "context.title", "tour.memory"),
    stop!("prompt", (0, 1, 0), Book, Feather, "tour.prompt_title", "tour.prompt"),
    stop!("files", (0, 4, 0), Book, Paperclip, "files.title", "tour.files"),
    stop!("auto", (0, 2, 3), Book, Infinity, "auto.title", "tour.auto"),
    stop!("talk", (0, 3, 0), Book, MessagesSquare, "talk.title", "tour.talk"),
    stop!("settings", (0, 4, 0), Anywhere, Settings, "settings.title", "tour.settings"),
];

/// What came after `before` among what can be shown. Everything without it, or when nothing
/// did: a tour that was asked for always has something to show.
pub fn stops(before: Option<&Version>, has_book: bool) -> Vec<&'static Stop> {
    let here = |room| match room {
        Room::Library => !has_book,
        Room::Book => has_book,
        Room::Anywhere => true,
    };
    let shown: Vec<_> = STOPS.iter().filter(|stop| here(stop.room)).collect();
    let new: Vec<_> = shown
        .iter()
        .copied()
        .filter(|stop| before.is_some_and(|before| stop.since > *before))
        .collect();
    if new.is_empty() { shown } else { new }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stop_has_its_landmark_in_the_window() {
        let sources = [
            include_str!("../shell.rs"),
            include_str!("../library/mod.rs"),
            include_str!("../book/mod.rs"),
            include_str!("../book/prompt.rs"),
        ];
        // Whatever the line breaks.
        let sources: String = sources.concat().split_whitespace().collect();
        for stop in &STOPS {
            let name = format!("landmark(\"{}\"", stop.landmark);
            assert!(sources.contains(&name), "{name}");
        }
    }

    #[test]
    fn the_tour_shows_what_is_new_or_everything() {
        let names = |before: Option<Version>, book| -> Vec<_> {
            stops(before.as_ref(), book).iter().map(|stop| stop.landmark).collect()
        };
        assert_eq!(
            names(Some(Version::new(0, 2, 3)), true),
            ["scroll", "full", "cast", "context", "files", "talk", "settings"]
        );
        assert_eq!(names(None, true).len(), STOPS.len() - 1);
        assert_eq!(names(None, false), ["new-book", "settings"]);
        assert_eq!(names(Some(Version::new(0, 4, 0)), true), ["cast"]);
        // Nothing new to show here, so everything.
        assert_eq!(names(Some(Version::new(0, 4, 0)), false), names(None, false));
        assert_eq!(names(Some(Version::new(99, 0, 0)), true), names(None, true));
    }
}
