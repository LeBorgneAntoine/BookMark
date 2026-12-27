//! From one text to another: a larger one, a narrower one, or another way of reading.
//!
//! Laying a book out and drawing it takes a moment. What was on screen stays there
//! meanwhile, and follows what the author does: it grows with the size of the text and
//! scrolls with the wheel. The new text fades in over it once every part of it that will be
//! seen is drawn, with the line being read at the same height.

use std::{collections::HashMap, sync::Arc};

use bookmark_core::{id::ChapterId, settings::Reader};
use bookmark_typeset::PageLook;
use bookmark_ui::motion::{Glide, ease_in_out};
use gpui::{
    AnyElement, Context, IntoElement as _, ParentElement as _, RenderImage, Styled as _, Window,
    canvas, div, fill, prelude::FluentBuilder as _,
};

use super::{Stage, Texture, View, color, scroll::Scroll, view_of};
use crate::{
    book::layout::{BookLayout, Kind},
    preferences::settings,
    session::Place as Reached,
};

/// How fast a new text fades in, and how fast the old one takes its size.
const FADE: f32 = 24.0;
const GROWTH: f32 = 22.0;
/// Longest wait for pages that are being drawn, in seconds.
const PATIENCE: f32 = 1.5;
/// Where the reader's eyes are, as part of the height of the window.
const EYES: f32 = 0.4;
/// The pointer still shows the same line when it moved by less.
const NEAR: f32 = 24.0;

/// Something of the text that is found again in another layout.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Spot {
    Line {
        chapter: ChapterId,
        at: usize,
    },
    /// Part of the height of a page without a text of the author, counted from the start or
    /// from the end of the book.
    Page {
        index: usize,
        from_end: bool,
        part: f32,
    },
}

/// The line that does not move while the text changes its size.
struct Anchor {
    spot: Spot,
    asked: f32,
}

/// A text that is being replaced.
struct Past {
    layout: Arc<BookLayout>,
    textures: HashMap<usize, Texture>,
    spread: i32,
    scroll: Scroll,
    /// Where the new column was when this one was last moved along with it.
    beside: f32,
}

pub(super) struct Change {
    past: Option<Past>,
    anchor: Option<Anchor>,
    /// Where the reader was before the last change. A spread shows many lines: this one is
    /// found again when the text comes back to what it was.
    pub kept: Option<Reached>,
    /// Size of the text on screen in one column. It goes to the one that was asked for.
    size: Option<Glide>,
    asked: f32,
    /// Whether the text may show, and how much it does.
    pub ready: bool,
    seen: Glide,
    waited: f32,
}

impl Default for Change {
    fn default() -> Self {
        Self {
            past: None,
            anchor: None,
            kept: None,
            size: None,
            asked: 0.0,
            ready: true,
            seen: Glide::new(1.0, FADE),
            waited: 0.0,
        }
    }
}

impl Change {
    /// Forgets the old text. Its images still have to be given back.
    pub(super) fn take_images(&mut self) -> Vec<Arc<RenderImage>> {
        let textures = self.past.take().into_iter().flat_map(|past| past.textures);
        textures.map(|(_, texture)| texture.image).collect()
    }
}

/// What a layer of paper shows.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Layer {
    Paper,
    Past,
    Text,
}

impl Stage {
    /// Shows only what was there until the new text is ready.
    pub(super) fn wait_for_text(&mut self) {
        let change = &mut self.change;
        (change.ready, change.waited) = (false, 0.0);
        change.seen = Glide::new(0.0, FADE);
    }

    /// Whether another text is still on screen.
    pub(super) fn is_changing(&self) -> bool {
        self.change.past.is_some()
    }

    /// Whether the book itself is what is being replaced.
    pub(super) fn leaves_book(&self) -> bool {
        self.change.past.as_ref().is_some_and(|past| view_of(&past.layout.style) == View::Book)
    }

    /// Keeps what is on screen. Called just before another layout takes its place.
    pub(super) fn keep_past(&mut self, cx: &mut Context<Self>) {
        self.land_all(cx);
        self.move_past();
        if self.change.past.is_some() && self.change.seen.at < 0.5 {
            // The text that was coming has hardly been seen. It is forgotten instead.
            self.forget_images(cx);
        } else {
            self.forget_past(cx);
            self.change.past = Some(Past {
                layout: self.layout.clone(),
                textures: std::mem::take(&mut self.textures),
                spread: self.spread,
                scroll: self.scroll.clone(),
                beside: self.scroll.at.at,
            });
        }
        self.wait_for_text();
    }

    pub(super) fn forget_past(&mut self, cx: &mut Context<Self>) {
        for image in self.change.take_images() {
            cx.drop_image(image, None);
        }
    }

    /// Does something with the old text in the place of the new one.
    pub(super) fn with_past(&mut self, act: impl FnOnce(&mut Self)) {
        let Some(mut past) = self.change.past.take() else { return };
        let turns = std::mem::take(&mut self.turns);
        let swap = |stage: &mut Self, past: &mut Past| {
            std::mem::swap(&mut stage.layout, &mut past.layout);
            std::mem::swap(&mut stage.textures, &mut past.textures);
            std::mem::swap(&mut stage.spread, &mut past.spread);
            std::mem::swap(&mut stage.scroll, &mut past.scroll);
        };
        swap(self, &mut past);
        act(self);
        swap(self, &mut past);
        self.turns = turns;
        self.change.past = Some(past);
    }

    /// Both columns scroll as one.
    fn move_past(&mut self) {
        let Some(past) = &mut self.change.past else { return };
        if view_of(&past.layout.style) == View::Scroll
            && view_of(&self.layout.style) == View::Scroll
        {
            let by = (self.scroll.at.at - past.beside) * self.scroll.zoom / past.scroll.zoom;
            past.scroll.at.at += by;
            // It is measured with the window, like the other.
            (past.scroll.view, past.scroll.factor) = (self.scroll.view, self.scroll.factor);
        }
        past.beside = self.scroll.at.at;
    }

    /// The new column was put somewhere else, in the same place for the reader.
    pub(super) fn settle_past(&mut self) {
        if let Some(past) = &mut self.change.past {
            past.beside = self.scroll.at.at;
        }
    }

    // ---- The line that does not move -------------------------------------------------

    /// The author moves in the text: another line is being read.
    pub(super) fn let_go(&mut self) {
        self.change.anchor = None;
    }

    /// Chooses the line that stays in place: the one at this height of the window, or the
    /// one in front of the reader.
    pub(super) fn hold_line(&mut self, y: Option<f32>) {
        let y = y.unwrap_or(self.scroll.height() * EYES);
        if self.change.anchor.as_ref().is_some_and(|held| (held.asked - y).abs() < NEAR) {
            return;
        }
        let Some((spot, height)) = self.spot_at(y) else { return };
        self.move_past();
        self.scroll.pivot_on(height);
        if let Some(past) = &mut self.change.past {
            past.scroll.pivot_on(height);
            past.beside = self.scroll.at.at;
        }
        self.change.anchor = Some(Anchor { spot, asked: y });
    }

    pub(super) fn held_spot(&mut self) -> Option<(Spot, f32)> {
        if self.change.anchor.is_none() {
            self.hold_line(None);
        }
        let spot = self.change.anchor.as_ref()?.spot.clone();
        Some((spot, self.scroll.pivot))
    }

    /// What is at a height of the window, and the height where it begins.
    pub(super) fn spot_at(&self, y: f32) -> Option<(Spot, f32)> {
        let (faces, scroll) = (&self.layout.faces, &self.scroll);
        let column = scroll.column(y);
        let index = scroll.face_at(column);
        let face = faces.get(index)?;
        let (page, top) = (face.page.as_ref()?, scroll.tops[index]);
        if let Kind::Chapter(chapter) = face.kind
            && let Some(text) = page.text_between(column - top, f32::MAX)
            && let Some(line) = page.height_of(text.start)
        {
            let chapter = self.layout.chapters[chapter].id.clone();
            return Some((Spot::Line { chapter, at: text.start }, scroll.screen(top + line)));
        }
        let from_end = self.layout.first_page(0).is_some_and(|first| index >= first);
        let part = (column - top) / page.height().max(1.0);
        let index = if from_end { faces.len() - index } else { index };
        Some((Spot::Page { index, from_end, part }, y))
    }

    /// Where a spot is in the column.
    pub(super) fn column_of(&self, spot: &Spot) -> Option<f32> {
        let (faces, tops) = (&self.layout.faces, &self.scroll.tops);
        match spot {
            Spot::Line { chapter, at } => {
                let page = self.layout.page_showing(self.layout.index_of(chapter)?, *at)?;
                Some(tops[page] + faces[page].page.as_ref()?.height_of(*at)?)
            }
            Spot::Page { index, from_end, part } => {
                let index = if *from_end { faces.len().checked_sub(*index)? } else { *index };
                Some(tops[index] + faces.get(index)?.page.as_ref()?.height() * part)
            }
        }
    }

    // ---- Moving ----------------------------------------------------------------------

    fn is_drawn(&self, page: usize) -> bool {
        self.textures.get(&page).is_some_and(|texture| {
            Some(texture.width) == self.image_width()
                && self.layout.faces.get(page).is_some_and(|face| texture.face.is_same(face))
        })
    }

    fn is_text_ready(&self, window: &Window) -> bool {
        match self.view() {
            View::Full => self.has_full_pages(window),
            _ => {
                let last = self.layout.faces.len();
                self.open_pages().into_iter().filter(|page| *page < last).all(|p| self.is_drawn(p))
            }
        }
    }

    /// Whether the new text has the same lines as the old one, at the same places.
    fn is_past_alike(&self) -> bool {
        let Some(past) = &self.change.past else { return false };
        let page = |layout: &BookLayout, index: usize| {
            layout.faces.get(index).and_then(|face| face.page.clone())
        };
        self.is_scrolling()
            && view_of(&past.layout.style) == View::Scroll
            && self.scroll.visible().all(|index| {
                page(&self.layout, index)
                    .zip(page(&past.layout, index))
                    .is_some_and(|(new, old)| new.is_set_like(&old))
            })
    }

    /// Brings the text on screen to the size that was asked for.
    fn grow(&mut self, seconds: f32, cx: &mut Context<Self>) -> bool {
        let own = self.layout.style.font_size;
        let book = &settings(cx).book;
        let asked = if book.reader == Reader::Scroll { book.scroll_size as f32 } else { own };
        let mut size = self.change.size.unwrap_or(Glide::new(own, GROWTH));
        if self.change.asked != asked {
            self.change.asked = asked;
            if size.at != asked {
                self.hold_line(None);
            }
        }
        size.advance(asked, seconds);
        let rests = (size.at - asked).abs() < 0.01 || cx.reduce_motion();
        if rests {
            size = Glide::new(asked, GROWTH);
        }
        self.change.size = Some(size);
        self.scroll.zoom = size.at / own;
        if let Some(past) = &mut self.change.past
            && view_of(&past.layout.style) == View::Scroll
        {
            past.scroll.zoom = size.at / past.layout.style.font_size;
        }
        !rests
    }

    /// Returns whether the change needs another frame.
    pub(super) fn tick_change(
        &mut self,
        seconds: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let grows = if self.is_scrolling() {
            self.grow(seconds, cx)
        } else {
            self.change.size = None;
            false
        };
        self.move_past();
        if !self.change.ready {
            // The paper has to be there first.
            if self.is_veiled() && !self.veil.open {
                return grows;
            }
            self.change.waited += seconds;
            self.change.ready = self.is_text_ready(window) || self.change.waited > PATIENCE;
            if self.change.ready && self.is_past_alike() {
                // The very same lines, at the same places: it only gets sharper. Fading would
                // make them bold, with both on top of each other.
                self.change.seen = Glide::new(1.0, FADE);
            }
            return true;
        }
        let seen = &mut self.change.seen;
        if seen.at < 1.0 {
            seen.advance(1.0, seconds);
            if seen.at > 0.996 || cx.reduce_motion() {
                *seen = Glide::new(1.0, FADE);
            }
        }
        let fades = seen.at < 1.0;
        if !fades {
            self.forget_past(cx);
        }
        grows || fades
    }

    // ---- Drawing ---------------------------------------------------------------------

    fn paint_text(&mut self, look: PageLook, window: &mut Window) {
        match self.view() {
            View::Book => {}
            View::Scroll => {
                window.paint_quad(fill(self.scroll.view, color(look.paper)));
                self.paint_strips(look, window);
            }
            View::Full => self.paint_full(look, window),
        }
    }

    fn layer(
        &self,
        layer: Layer,
        opacity: f32,
        look: PageLook,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let painter = cx.entity();
        div()
            .absolute()
            .inset_0()
            .size_full()
            .when(opacity < 1.0, |this| this.opacity(opacity))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        painter.update(cx, |stage, _| match layer {
                            Layer::Paper => window.paint_quad(fill(bounds, color(look.paper))),
                            Layer::Past => {
                                stage.with_past(|stage| stage.paint_text(look, window));
                            }
                            Layer::Text => stage.paint_text(look, window),
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .into_any_element()
    }

    /// The text that is not in the book itself: on the paper that covers it, or leaving it.
    pub(super) fn text_layers(&self, look: PageLook, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ink = ease_in_out(self.change.seen.at);
        let (opacity, layers) = if self.is_veiled() {
            let below = match &self.change.past {
                None => Some(Layer::Paper),
                Some(_) if self.leaves_book() => None,
                Some(_) => Some(Layer::Past),
            };
            let below = below.map(|layer| (layer, 1.0));
            let text = Some((Layer::Text, ink)).filter(|(_, ink)| *ink > 0.0);
            (ease_in_out(self.veil.seen.at), below.into_iter().chain(text).collect::<Vec<_>>())
        } else if self.is_changing() {
            (1.0 - ink, vec![(Layer::Past, 1.0)])
        } else {
            return None;
        };
        if opacity <= 0.0 {
            return None;
        }
        let layers: Vec<_> = layers
            .into_iter()
            .map(|(layer, opacity)| self.layer(layer, opacity, look, cx))
            .collect();
        Some(
            div()
                .absolute()
                .inset_0()
                .size_full()
                .when(opacity < 1.0, |this| this.opacity(opacity))
                .children(layers)
                .children(self.is_scrolling().then(|| self.scroll_bar(look, cx)).flatten())
                .into_any_element(),
        )
    }
}
