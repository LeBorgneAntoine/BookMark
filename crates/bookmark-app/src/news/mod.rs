//! What changed since the version the author used before: a popup after an update, then a
//! guided tour of what is new.

mod notes;
mod popup;
mod stops;
mod tour;

use std::time::Duration;

use gpui::{App, Global, Window};
use semver::Version;

pub use tour::{EndTour, KEY_CONTEXT, NextStop, PreviousStop, Tour, TourEvent};

use crate::{session, shell};

/// Versions up to 0.3.0 did not say which one they were. Whoever comes from one of them has
/// not been shown what 0.3.0 brought.
const UNTOLD: Version = Version::new(0, 2, 3);
/// The library is there before anything covers it.
const PAUSE: Duration = Duration::from_millis(900);

struct News {
    /// The version used before this one. None in a first installation.
    before: Option<Version>,
    /// Whether this version runs for the first time after another.
    fresh: bool,
}

impl Global for News {}

fn current() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo checks the version")
}

/// Compares the version that ran last with this one, which takes its place.
pub fn install(cx: &mut App) {
    let (last, before) = session::versions(cx);
    let parse = |version: Option<String>| version.and_then(|text| Version::parse(&text).ok());
    let now = current();
    let news = compare(session::is_first(cx), parse(last), parse(before), &now);
    let before = news.before.as_ref().map(ToString::to_string);
    session::remember_versions(now.to_string(), before, cx);
    cx.set_global(news);
}

fn compare(first: bool, last: Option<Version>, before: Option<Version>, now: &Version) -> News {
    match last {
        None if first => News { before: None, fresh: false },
        None => News { before: Some(UNTOLD), fresh: true },
        Some(last) if last < *now => News { before: Some(last), fresh: true },
        Some(_) => News { before, fresh: false },
    }
}

/// Tells what is new, once, when the application was updated.
pub fn greet(window: &mut Window, cx: &mut App) {
    if !std::mem::take(&mut cx.global_mut::<News>().fresh) {
        return;
    }
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = cx.update(open);
        })
        .detach();
}

/// Shows what is new, now.
pub fn open(window: &mut Window, cx: &mut App) {
    let before = cx.global::<News>().before.clone();
    let notes = notes::since(before.as_ref(), &rust_i18n::locale());
    if !notes.is_empty() {
        popup::show(notes, window, cx);
    }
}

/// Starts the tour of what is new, or of everything.
pub fn start_tour(everything: bool, window: &mut Window, cx: &mut App) {
    let before = cx.global::<News>().before.clone().filter(|_| !everything);
    shell::start_tour(before, window, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_are_told_once_after_an_update_and_never_to_a_newcomer() {
        let v = |text: &str| Version::parse(text).unwrap();
        let now = v("0.4.0");
        let told = |first, last: Option<&str>, before: Option<&str>| {
            let news = compare(first, last.map(v), before.map(v), &now);
            (news.before.map(|v| v.to_string()), news.fresh)
        };
        assert_eq!(told(true, None, None), (None, false));
        assert_eq!(told(false, None, None), (Some("0.2.3".into()), true));
        assert_eq!(told(false, Some("0.3.0"), None), (Some("0.3.0".into()), true));
        // Later they can still be read again.
        assert_eq!(told(false, Some("0.4.0"), Some("0.3.0")), (Some("0.3.0".into()), false));
        assert_eq!(told(false, Some("0.5.0"), None), (None, false), "back to an older version");
    }
}
