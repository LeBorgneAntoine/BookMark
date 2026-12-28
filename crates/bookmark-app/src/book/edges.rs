//! The book on the whole screen, and what the author still needs there: the buttons of the
//! window at the top, the prompt at the bottom. Both stay out of sight until the pointer
//! goes to their edge.

use std::time::{Duration, Instant};

use bookmark_core::settings::Reader;
use bookmark_ui::motion::{Glide, ease_in_out};
use gpui::{Context, Focusable as _, MouseMoveEvent, Window};

use super::BookView;
use crate::preferences::{change, settings};

const HASTE: f32 = 20.0;
/// The pointer calls something this close to an edge, in pixels.
const CALLS: f32 = 6.0;
/// It keeps it this far from the top and from the bottom.
const KEEPS: (f32, f32) = (64.0, 150.0);
/// How long both are shown, so that the author knows where they are.
const GLIMPSE: Duration = Duration::from_millis(2600);

/// Something hidden behind an edge of the window.
#[derive(Debug)]
struct Edge {
    called: bool,
    until: Option<Instant>,
    seen: Glide,
}

impl Edge {
    fn new() -> Self {
        Self { called: false, until: None, seen: Glide::new(0.0, HASTE) }
    }

    /// `distance` is that of the pointer to the edge.
    fn point(&mut self, distance: f32, keeps: f32) {
        self.called = distance <= if self.called { keeps } else { CALLS };
    }

    /// Returns whether it still moves.
    fn advance(&mut self, held: bool, seconds: f32) -> bool {
        let shown = self.until.is_some_and(|until| Instant::now() < until);
        let to = if held || shown || self.called { 1.0 } else { 0.0 };
        self.seen.advance(to, seconds);
        let moves = (self.seen.at - to).abs() > 0.004;
        if !moves {
            self.seen = Glide::new(to, HASTE);
        }
        moves
    }
}

#[derive(Debug)]
pub(super) struct Edges {
    /// Whether the pages have the window for themselves.
    pub whole: bool,
    /// Whether what is behind both edges is being shown to the author, by the tour.
    pub guided: bool,
    top: Edge,
    bottom: Edge,
    ticked: Option<Instant>,
    /// The reader to go back to.
    before: Reader,
}

impl Edges {
    pub fn new() -> Self {
        Self {
            whole: false,
            guided: false,
            top: Edge::new(),
            bottom: Edge::new(),
            ticked: None,
            before: Reader::Book,
        }
    }
}

impl BookView {
    /// Gives the whole window to the pages, or takes it back.
    pub fn set_whole(&mut self, whole: bool, cx: &mut Context<Self>) {
        if self.edges.whole == whole {
            return;
        }
        self.edges.whole = whole;
        self.stage.update(cx, |stage, cx| stage.set_whole(whole, cx));
        if whole {
            let until = Instant::now() + GLIMPSE;
            for edge in [&mut self.edges.top, &mut self.edges.bottom] {
                // They were there a moment ago.
                *edge = Edge { called: false, until: Some(until), seen: Glide::new(1.0, HASTE) };
            }
            Self::look_again(cx);
        }
        cx.notify();
    }

    /// Whether the pages may have the window: the text of a chapter is edited with its
    /// buttons around it.
    pub fn can_be_whole(&self) -> bool {
        self.manuscript.is_none()
    }

    /// During the tour everything is in sight, and nothing is written at the author's expense.
    pub fn set_guided(&mut self, guided: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.edges.guided, guided) != guided {
            if !guided {
                self.keep_ahead(cx);
            }
            cx.notify();
        }
    }

    /// Shows the prompt for a moment, when it has something to say.
    pub(super) fn show_prompt(&mut self, cx: &mut Context<Self>) {
        if self.edges.whole {
            self.edges.bottom.until = Some(Instant::now() + GLIMPSE);
            Self::look_again(cx);
        }
    }

    fn look_again(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(GLIMPSE + Duration::from_millis(20)).await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    pub(super) fn point_at_edges(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A page is often pulled from its corner.
        if !self.edges.whole || event.pressed_button.is_some() {
            return;
        }
        let y = f32::from(event.position.y);
        let height = f32::from(window.viewport_size().height);
        let before = (self.edges.top.called, self.edges.bottom.called);
        self.edges.top.point(y, KEEPS.0);
        self.edges.bottom.point(height - 1.0 - y, KEEPS.1);
        if before != (self.edges.top.called, self.edges.bottom.called) {
            cx.notify();
        }
    }

    /// How much of the title bar is there.
    pub fn bar_seen(&self) -> f32 {
        if self.edges.whole { ease_in_out(self.edges.top.seen.at) } else { 1.0 }
    }

    pub(super) fn prompt_seen(&self) -> f32 {
        if self.edges.whole { ease_in_out(self.edges.bottom.seen.at) } else { 1.0 }
    }

    /// Called before anything is drawn.
    pub fn tick_edges(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.edges.whole {
            self.edges.ticked = None;
            return;
        }
        let now = Instant::now();
        let ticked = self.edges.ticked;
        let seconds = ticked.map_or(1.0 / 120.0, |ticked| (now - ticked).as_secs_f32()).min(0.05);
        let seconds = if cx.reduce_motion() { 10.0 } else { seconds };
        let gives = self.files.read(cx).is_dragged(cx) || !self.files.read(cx).is_empty();
        let writes = gives || self.talk_open || self.prompt.focus_handle(cx).is_focused(window);
        let guided = self.edges.guided;
        let top = self.edges.top.advance(guided, seconds);
        let bottom = self.edges.bottom.advance(writes || guided, seconds);
        let moves = top || bottom;
        self.edges.ticked = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }
    }

    // ---- Choosing how to read --------------------------------------------------------

    /// Goes to another way of reading, or back to the one before.
    pub(super) fn read_as(&mut self, reader: Reader, window: &mut Window, cx: &mut Context<Self>) {
        self.stage.update(cx, |stage, cx| {
            stage.commit_edit(cx);
            window.focus(stage.focus_handle(), cx);
        });
        let now = settings(cx).book.reader;
        let next = match reader {
            _ if now != reader => reader,
            Reader::Full => self.edges.before,
            _ => Reader::Book,
        };
        if next == Reader::Full {
            self.edges.before = now;
        }
        change(cx, |settings| settings.book.reader = next);
        cx.notify();
    }

    /// Escape: closes what is over the pages, then leaves the full screen.
    pub(super) fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.edges.whole {
            cx.propagate();
        } else if self.prompt.focus_handle(cx).is_focused(window) || self.talk_open {
            self.talk_open = false;
            self.stage.update(cx, |stage, cx| window.focus(stage.focus_handle(), cx));
        } else if self.panel.is_some() || self.contents_open {
            self.contents_open = false;
            self.show_panel(None, cx);
        } else {
            self.read_as(Reader::Full, window, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_is_called_from_close_by_and_kept_from_further() {
        let mut edge = Edge::new();
        edge.point(40.0, 64.0);
        assert!(!edge.called, "the pointer only goes over the page");
        edge.point(2.0, 64.0);
        edge.point(40.0, 64.0);
        assert!(edge.called);
        edge.point(65.0, 64.0);
        assert!(!edge.called);
    }

    #[test]
    fn what_an_edge_hides_comes_and_goes() {
        let mut edge = Edge::new();
        assert!(!edge.advance(false, 0.1) && edge.seen.at == 0.0);
        assert!(edge.advance(true, 0.05) && edge.seen.at > 0.0);
        assert!(!edge.advance(true, 5.0) && edge.seen.at == 1.0);
        assert!(!edge.advance(false, 5.0) && edge.seen.at == 0.0);
    }
}
