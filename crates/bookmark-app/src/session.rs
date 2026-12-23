//! Small things worth finding again next time: the window and the last page read.

use std::{collections::HashMap, path::PathBuf, time::Duration};

use bookmark_core::id::BookId;
use gpui::{App, Bounds, Global, Pixels, Task, Window, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

use crate::services::services;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Session {
    /// Left, top, width and height.
    window: Option<[f32; 4]>,
    maximized: bool,
    context_closed: bool,
    /// Last spread read, by book.
    places: HashMap<String, i32>,
}

pub struct SessionStore {
    session: Session,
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
    let session = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    cx.set_global(SessionStore { session, path, saving: None, asked: [0.0; 4], drift: None });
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
        WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
    };
    let Some(drift) = cx.global::<SessionStore>().drift else { return };
    let bounds = values(bounds);
    change(cx, |session| {
        session.window = Some(std::array::from_fn(|i| bounds[i] - drift[i]));
        session.maximized = maximized;
    });
}

pub fn place(book: &BookId, cx: &App) -> Option<i32> {
    cx.global::<SessionStore>().session.places.get(book.as_str()).copied()
}

pub fn remember_place(book: &BookId, spread: i32, cx: &mut App) {
    change(cx, |session| {
        session.places.insert(book.as_str().to_owned(), spread);
    });
}

pub fn context_open(cx: &App) -> bool {
    !cx.global::<SessionStore>().session.context_closed
}

pub fn remember_context(open: bool, cx: &mut App) {
    change(cx, |session| session.context_closed = !open);
}
