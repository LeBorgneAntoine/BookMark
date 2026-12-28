//! Small things worth finding again next time: the window and the last page read.

use std::{collections::HashMap, path::PathBuf, time::Duration};

use bookmark_core::id::{BookId, ChapterId};
use gpui::{App, Bounds, Global, Pixels, Task, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

use crate::services::services;

/// Where a reader is in a book, whichever way it is shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// These words come first on screen.
    Text { chapter: ChapterId, at: usize },
    /// After the last chapter.
    End,
    /// A spread without a word of the story. All places were kept like this once.
    #[serde(untagged)]
    Page(i32),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Session {
    /// Left, top, width and height.
    window: Option<[f32; 4]>,
    maximized: bool,
    /// By book.
    places: HashMap<String, Place>,
    /// The version of the application that ran last, and the one used before it.
    version: Option<String>,
    before: Option<String>,
}

pub struct SessionStore {
    session: Session,
    /// Whether nothing was found from an earlier start.
    first: bool,
    path: PathBuf,
    saving: Option<Task<()>>,
    /// Where the window was asked to open.
    asked: [f32; 4],
    /// How far from it the window really opened. See [`settle_window`].
    drift: Option<[f32; 4]>,
}

impl Global for SessionStore {}

pub fn install(cx: &mut App) {
    let path = services(cx).paths.config.join("session.json");
    let kept = std::fs::read(&path).ok();
    let first = kept.is_none();
    let session = kept.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    cx.set_global(SessionStore {
        session,
        first,
        path,
        saving: None,
        asked: [0.0; 4],
        drift: None,
    });
}

fn change(cx: &mut App, edit: impl FnOnce(&mut Session)) {
    let store = cx.global::<SessionStore>();
    let mut session = store.session.clone();
    edit(&mut session);
    if session == store.session {
        return;
    }
    let path = store.path.clone();
    let bytes = serde_json::to_vec_pretty(&session).unwrap_or_default();
    let executor = cx.background_executor().clone();
    let saving = cx.background_executor().spawn(async move {
        executor.timer(Duration::from_millis(400)).await;
        if let Err(error) = std::fs::write(&path, bytes) {
            tracing::warn!(%error, "the session could not be saved");
        }
    });
    let store = cx.global_mut::<SessionStore>();
    store.session = session;
    store.saving = Some(saving);
}

/// Writes at once what is still waiting.
pub fn flush(cx: &mut App) {
    let store = cx.global_mut::<SessionStore>();
    if store.saving.take().is_some() {
        let bytes = serde_json::to_vec_pretty(&store.session).unwrap_or_default();
        let _ = std::fs::write(&store.path, bytes);
    }
}

pub fn window_bounds(cx: &mut App) -> WindowBounds {
    let session = cx.global::<SessionStore>().session.clone();
    let default = Bounds::centered(None, size(px(1320.0), px(860.0)), cx);
    let bounds = session
        .window
        .map(|[x, y, width, height]| Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height)),
        })
        // A screen may have been unplugged since.
        .filter(|bounds| {
            let center = bounds.center();
            cx.displays().iter().any(|display| display.bounds().contains(&center))
        })
        .unwrap_or(default);
    cx.global_mut::<SessionStore>().asked = values(bounds);
    if session.maximized { WindowBounds::Maximized(bounds) } else { WindowBounds::Windowed(bounds) }
}

fn values(bounds: Bounds<Pixels>) -> [f32; 4] {
    [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(f32::from)
}

/// Call once the window is on screen. GPUI places it as if Windows still drew the title bar,
/// so it opens a little higher and taller than asked, and would grow at every start if its
/// bounds were saved as they are.
pub fn settle_window(window: &Window, cx: &mut App) {
    let opened = values(window.window_bounds().get_bounds());
    let store = cx.global_mut::<SessionStore>();
    let drift: [f32; 4] = std::array::from_fn(|i| opened[i] - store.asked[i]);
    // Anything larger is another screen or another size, chosen on purpose.
    let expected = drift.iter().all(|value| value.abs() < 80.0);
    store.drift = Some(if expected { drift } else { [0.0; 4] });
}

pub fn remember_window(window: &Window, cx: &mut App) {
    let (bounds, maximized): (Bounds<Pixels>, bool) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) => (bounds, true),
        // Only for as long as a book fills the screen.
        WindowBounds::Fullscreen(_) => return,
    };
    let Some(drift) = cx.global::<SessionStore>().drift else { return };
    let bounds = values(bounds);
    change(cx, |session| {
        session.window = Some(std::array::from_fn(|i| bounds[i] - drift[i]));
        session.maximized = maximized;
    });
}

/// Whether the application starts for the first time.
pub fn is_first(cx: &App) -> bool {
    cx.global::<SessionStore>().first
}

/// The version that ran last, and the one used before it.
pub fn versions(cx: &App) -> (Option<String>, Option<String>) {
    let session = &cx.global::<SessionStore>().session;
    (session.version.clone(), session.before.clone())
}

pub fn remember_versions(version: String, before: Option<String>, cx: &mut App) {
    change(cx, |session| (session.version, session.before) = (Some(version), before));
}

pub fn place(book: &BookId, cx: &App) -> Option<Place> {
    cx.global::<SessionStore>().session.places.get(book.as_str()).cloned()
}

pub fn remember_place(book: &BookId, place: Place, cx: &mut App) {
    change(cx, |session| {
        session.places.insert(book.as_str().to_owned(), place);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_kept_by_earlier_versions_are_still_known() {
        let session: Session =
            serde_json::from_str(r#"{"maximized":true,"places":{"a":7,"b":-1}}"#).unwrap();
        assert_eq!(session.places["a"], Place::Page(7));
        let chapter = ChapterId::new();
        for place in [Place::Text { chapter, at: 40 }, Place::End, Place::Page(2)] {
            let places = HashMap::from([("a".to_owned(), place)]);
            let session = Session { places, ..Session::default() };
            let json = serde_json::to_string(&session).unwrap();
            assert_eq!(serde_json::from_str::<Session>(&json).unwrap(), session);
        }
    }
}
