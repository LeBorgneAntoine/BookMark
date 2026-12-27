//! The scrolling reader: the whole book in one column, on paper as wide as the window.
//!
//! It is the same stage with other pages. The text is laid out in strips rather than in
//! pages, and only the way they are placed on the screen differs, so that selecting, editing
//! and choosing work in both.

use std::ops::Range;

use bookmark_typeset::PageLook;
use bookmark_ui::motion::Roll;
use gpui::{
    Bounds, ContentMask, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Pixels, Point, ScrollDelta, ScrollEvent, Styled as _, Window, div, point,
    px, size,
};

use super::{Gesture, Hit, Stage, StageEvent, View, change::Spot, color};
use crate::{
    book::layout::{Face, Kind},
    session::Place,
};

/// One notch of the wheel, in lines of text.
const NOTCH: f32 = 1.15;
/// Part of the window a press of a key goes over. What was at the bottom stays in sight.
const STRIDE: f32 = 0.86;
/// The author hears about a move this long.
const STEP: f32 = 40.0;
/// About as many letters as a page of a book has.
const LETTERS_PER_PAGE: usize = 1300;
const THUMB: f32 = 36.0;

/// Where the column is. Heights in it are in pixels of the interface, from its top.
#[derive(Debug, Clone)]
pub(super) struct Scroll {
    pub(super) view: Bounds<Pixels>,
    pub(super) factor: f32,
    /// Top of each face, then the end of the last one.
    pub(super) tops: Vec<f32>,
    pub(super) at: Roll,
    to: f32,
    told: f32,
    /// Until it is laid out again for another size, the text is drawn larger or smaller.
    /// What is at the height `pivot` of the window does not move.
    pub(super) zoom: f32,
    pub(super) pivot: f32,
}

impl Default for Scroll {
    fn default() -> Self {
        Self {
            view: Bounds::default(),
            factor: 1.0,
            tops: vec![0.0],
            at: Roll::new(0.0),
            to: 0.0,
            told: 0.0,
            zoom: 1.0,
            pivot: 0.0,
        }
    }
}

impl Scroll {
    pub(super) fn set_faces(&mut self, faces: &[Face]) {
        let mut top = 0.0;
        self.tops = vec![0.0];
        for face in faces {
            top += face.page.as_ref().map_or(0.0, |page| page.height());
            self.tops.push(top);
        }
    }

    pub(super) fn height(&self) -> f32 {
        f32::from(self.view.size.height)
    }

    /// The height in the column of what is at a height of the window.
    pub(super) fn column(&self, y: f32) -> f32 {
        self.at.at + self.pivot + (y - self.pivot) / self.zoom
    }

    /// The height in the window of what is at a height of the column.
    pub(super) fn screen(&self, y: f32) -> f32 {
        self.pivot + (y - self.at.at - self.pivot) * self.zoom
    }

    /// Chooses what does not move when the zoom changes. Nothing moves now.
    pub(super) fn pivot_on(&mut self, pivot: f32) {
        let by = (self.pivot - pivot) * (1.0 - 1.0 / self.zoom);
        self.at.at += by;
        self.to += by;
        self.pivot = pivot;
    }

    /// Puts what is at a height of the column at a height of the window. What was left to
    /// scroll still is.
    fn put(&mut self, column: f32, screen: f32) {
        let left = self.to - self.at.at;
        self.at.at = column - self.pivot - (screen - self.pivot) / self.zoom;
        self.seek(self.at.at + left);
    }

    fn length(&self) -> f32 {
        self.tops.last().copied().unwrap_or_default()
    }

    fn clamp(&self, to: f32) -> f32 {
        to.clamp(0.0, (self.length() - self.height()).max(0.0))
    }

    fn seek(&mut self, to: f32) {
        self.to = self.clamp(to);
    }

    fn jump(&mut self, to: f32) {
        self.seek(to);
        self.at = Roll::new(self.to);
    }

    /// Follows the text when what is above it gets longer or shorter.
    fn shift(&mut self, by: f32) {
        self.at.at = self.clamp(self.at.at + by);
        self.seek(self.to + by);
    }

    /// The face at a height of the column.
    pub(super) fn face_at(&self, y: f32) -> usize {
        let after = self.tops.partition_point(|top| *top <= y);
        after.clamp(1, (self.tops.len() - 1).max(1)) - 1
    }

    /// Faces between two heights.
    fn faces(&self, top: f32, bottom: f32) -> Range<usize> {
        if self.tops.len() < 2 {
            return 0..0;
        }
        self.face_at(top)..self.face_at(bottom) + 1
    }

    pub(super) fn visible(&self) -> Range<usize> {
        self.faces(self.column(0.0), self.column(self.height()))
    }

    /// Length and place of the thumb of the scroll bar, if one is needed.
    fn thumb(&self) -> Option<(f32, f32)> {
        let (height, length) = (self.height(), self.length());
        if height <= 0.0 || length <= height + 1.0 {
            return None;
        }
        let size = (height * height / length).max(THUMB).min(height);
        Some((size, (height - size) * self.at.at / (length - height)))
    }

    fn snap(&self, value: Pixels) -> Pixels {
        if self.zoom != 1.0 {
            // It would tremble as it grows.
            return value;
        }
        px((f32::from(value) * self.factor).round() / self.factor)
    }
}

impl Stage {
    pub fn is_scrolling(&self) -> bool {
        self.view() == View::Scroll
    }

    pub(super) fn measure_scroll(&mut self, view: Bounds<Pixels>, factor: f32) {
        if self.scroll.view != view || self.scroll.factor != factor {
            (self.scroll.view, self.scroll.factor) = (view, factor);
            self.scroll.shift(0.0);
        }
    }

    // ---- Places ----------------------------------------------------------------------

    /// The first words on screen.
    fn first_words(&self) -> Option<(usize, usize)> {
        let (top, bottom) = (self.scroll.column(0.0), self.scroll.column(self.scroll.height()));
        self.scroll.visible().find_map(|index| {
            let face = &self.layout.faces[index];
            let Kind::Chapter(chapter) = face.kind else { return None };
            let above = self.scroll.tops[index];
            let text = face.page.as_ref()?.text_between(top - above, bottom - above)?;
            Some((chapter, text.start))
        })
    }

    pub(super) fn scrolled_place(&self) -> Place {
        if let Some((chapter, at)) = self.first_words() {
            let chapter = self.layout.chapters[chapter].id.clone();
            return Place::Text { chapter, at };
        }
        match self.layout.faces.get(self.scroll.visible().end.saturating_sub(1)) {
            Some(Face { kind: Kind::Closing, .. }) => Place::End,
            _ => Place::Page(0),
        }
    }

    /// The height at which the column shows a place at its top.
    fn height_of(&self, place: &Place) -> f32 {
        match place {
            Place::Page(_) => 0.0,
            Place::End => self.scroll.length(),
            Place::Text { chapter, at } => {
                let Some(index) = self.layout.index_of(chapter) else { return 0.0 };
                let Some(page) = self.layout.page_showing(index, *at) else { return 0.0 };
                let begins = self.layout.chapters[index].blocks.first();
                let top = self.scroll.tops[page];
                if begins.is_none_or(|block| *at <= block.source.start) {
                    return top;
                }
                let line = self.layout.faces[page].page.as_ref();
                let line = line.and_then(|page| page.height_of(*at)).unwrap_or_default();
                // Not so much room that the line above would be taken for the first one.
                top + line - self.layout.style.font_size * 0.4
            }
        }
    }

    /// New strips: a spot stays where it was in the window.
    pub(super) fn set_strips(&mut self, spot: Option<(Spot, f32)>) {
        self.scroll.set_faces(&self.layout.faces);
        let found = spot.and_then(|(spot, height)| Some((self.column_of(&spot)?, height)));
        match found {
            Some((column, height)) => self.scroll.put(column, height),
            None => self.scroll.shift(0.0),
        }
        self.settle_past();
    }

    /// Opens the column at a place, without a move.
    pub(super) fn open_scroll(&mut self, place: &Place, cx: &mut Context<Self>) {
        self.let_go();
        self.scroll.jump(self.height_of(place));
        self.settle_past();
        self.scroll.told = self.scroll.at.at;
        if !self.veil.open {
            self.cover_book(true, cx.reduce_motion());
        }
        self.draw_pages(cx);
        cx.emit(StageEvent::Moved);
        cx.notify();
    }

    fn scroll_to(&mut self, to: f32, cx: &mut Context<Self>) {
        self.let_go();
        let far = (to - self.scroll.at.at).abs() > self.scroll.height() * 4.0;
        if cx.reduce_motion() || far {
            self.scroll.jump(to);
        } else {
            self.scroll.seek(to);
        }
        self.draw_pages(cx);
        cx.notify();
    }

    pub(super) fn scroll_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if let Some(top) = self.scroll.tops.get(page).copied() {
            self.scroll_to(top, cx);
        }
    }

    /// Shows part of a page, not quite at the top.
    pub(super) fn scroll_to_line(&mut self, page: usize, y: f32, cx: &mut Context<Self>) {
        if let Some(top) = self.scroll.tops.get(page) {
            self.scroll_to(top + y - self.scroll.height() * 0.3, cx);
        }
    }

    /// Keeps the end of a chapter in sight while it is written.
    pub(super) fn scroll_to_end(&mut self, chapter: usize, cx: &mut Context<Self>) {
        let Some(page) = self.layout.last_page(chapter) else { return };
        let written = self.layout.faces[page].page.as_ref().map_or(0.0, |page| page.bottom());
        let (end, height) = (self.scroll.tops[page] + written, self.scroll.height());
        let to = self.scroll.to;
        if !(to + height * 0.15..to + height * 0.88).contains(&end) {
            self.scroll_to(end - height * 0.7, cx);
        }
    }

    pub(super) fn stride(&mut self, forward: bool, cx: &mut Context<Self>) {
        let by = self.scroll.height() * if forward { STRIDE } else { -STRIDE };
        self.scroll_to(self.scroll.to + by, cx);
    }

    pub(super) fn scroll_lines(&mut self, lines: f32, cx: &mut Context<Self>) {
        let style = &self.layout.style;
        self.scroll_to(self.scroll.to + lines * style.font_size * style.line_height, cx);
    }

    pub(super) fn scroll_position(&self) -> i32 {
        self.scroll.to.round() as i32
    }

    /// The chapter in the middle of the screen.
    pub(super) fn scrolled_chapter(&self) -> Option<usize> {
        let faces = &self.layout.faces;
        let middle = self.scroll.face_at(self.scroll.at.at + self.scroll.height() * 0.4);
        match faces.get(middle)?.kind {
            Kind::Chapter(chapter) => Some(chapter),
            Kind::Closing => self.layout.chapters.len().checked_sub(1),
            _ => None,
        }
    }

    /// Whether the first chapter is still to come.
    pub(super) fn is_above_text(&self) -> bool {
        let start = self.layout.first_page(0).and_then(|page| self.scroll.tops.get(page));
        start.is_some_and(|start| self.scroll.to + self.scroll.height() * 0.5 < *start)
    }

    /// What is left to read before the end of a chapter, in pages of a book.
    pub(super) fn left_to_read(&self, last: usize) -> usize {
        let bottom = self.scroll.to + self.scroll.height();
        let seen = self.scroll.faces(0.0, bottom).rev().find_map(|index| {
            let face = &self.layout.faces[index];
            let Kind::Chapter(chapter) = face.kind else { return None };
            let text = face.page.as_ref()?.text_between(0.0, bottom - self.scroll.tops[index])?;
            Some((chapter, text.end))
        });
        let letters: usize = self.layout.chapters.iter().enumerate().take(last + 1).fold(
            0,
            |letters, (index, chapter)| {
                letters
                    + match seen {
                        Some((seen, _)) if index < seen => 0,
                        Some((seen, end)) if index == seen => chapter.source.len() - end,
                        _ => chapter.source.len(),
                    }
            },
        );
        letters / LETTERS_PER_PAGE
    }

    // ---- On screen -------------------------------------------------------------------

    /// Faces on screen, or that will be soon, most urgent first.
    pub(super) fn wanted_strips(&self) -> Vec<usize> {
        let (at, height) = (self.scroll.at.at, self.scroll.height());
        let visible = self.scroll.visible();
        // Further where it goes than where it comes from.
        let (above, below) = if self.scroll.at.speed < 0.0 { (2.0, 1.0) } else { (1.0, 2.0) };
        let near = self.scroll.faces(at - height * above, at + height * (1.0 + below));
        let coming = self.scroll.faces(self.scroll.to, self.scroll.to + height);
        let mut wanted: Vec<usize> = visible.collect();
        for index in coming.chain(near) {
            if !wanted.contains(&index) {
                wanted.push(index);
            }
        }
        wanted
    }

    pub(super) fn visible_strips(&self) -> Vec<usize> {
        self.scroll.visible().collect()
    }

    pub(super) fn strips_on_screen(&self) -> Vec<(usize, Range<usize>)> {
        let mut read: Vec<(usize, Range<usize>)> = Vec::new();
        for index in self.scroll.visible() {
            let face = &self.layout.faces[index];
            let (Kind::Chapter(chapter), Some(page)) = (face.kind, &face.page) else { continue };
            let above = self.scroll.tops[index];
            let (top, bottom) = (self.scroll.column(0.0), self.scroll.column(self.scroll.height()));
            let Some(text) = page.text_between(top - above, bottom - above) else { continue };
            match read.last_mut().filter(|(last, _)| *last == chapter) {
                Some((_, whole)) => whole.end = text.end,
                None => read.push((chapter, text)),
            }
        }
        read
    }

    /// Top left corner of a strip in the window.
    pub(super) fn strip_origin(&self, index: usize) -> Point<Pixels> {
        let scroll = &self.scroll;
        let width = self.layout.style.sheet_width() * scroll.zoom;
        let left = scroll.view.center().x - px(width / 2.0);
        let top = scroll.view.origin.y + px(scroll.screen(scroll.tops[index]));
        point(scroll.snap(left), scroll.snap(top))
    }

    pub(super) fn hit_strip(&self, position: Point<Pixels>) -> Option<Hit> {
        if !self.veil.open || !self.scroll.view.contains(&position) {
            return None;
        }
        let zoom = self.scroll.zoom;
        let y = self.scroll.column(f32::from(position.y - self.scroll.view.origin.y));
        if y >= self.scroll.length() {
            return None;
        }
        let page = self.scroll.face_at(y);
        let origin = self.strip_origin(page);
        let text = self.layout.style.text_area(bookmark_typeset::Side::Left);
        let x = f32::from(position.x - origin.x) / zoom - text.x;
        let inside = (-text.x..text.width + text.x).contains(&x);
        Some(Hit { page, x, y: f32::from(position.y - origin.y) / zoom, inside })
    }

    // ---- Moving ----------------------------------------------------------------------

    /// Moves the column. Returns whether it needs another frame.
    pub(super) fn tick_scroll(&mut self, seconds: f32, cx: &mut Context<Self>) -> bool {
        let scroll = &mut self.scroll;
        scroll.at.advance(scroll.to, seconds);
        let rests = scroll.at.at == scroll.to;
        let moved = (scroll.at.at - scroll.told).abs();
        if self.veil.open && (moved > STEP || (rests && moved > 0.0)) {
            scroll.told = scroll.at.at;
            cx.emit(StageEvent::Moved);
        }
        if !rests {
            self.draw_pages(cx);
        }
        !rests
    }

    pub(super) fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if !self.veil.open {
            return;
        }
        match event.delta {
            // A touchpad already moves smoothly.
            ScrollDelta::Pixels(delta) => {
                self.let_go();
                self.scroll.jump(self.scroll.to - f32::from(delta.y));
                self.draw_pages(cx);
                cx.notify();
            }
            ScrollDelta::Lines(delta) => self.scroll_lines(-delta.y * NOTCH, cx),
        }
    }

    pub(super) fn drag_thumb(&mut self, y: Pixels, held: f32, cx: &mut Context<Self>) {
        let Some((size, _)) = self.scroll.thumb() else { return };
        let (height, length) = (self.scroll.height(), self.scroll.length());
        let top = f32::from(y - self.scroll.view.origin.y) - held;
        self.let_go();
        self.scroll.jump(top / (height - size).max(1.0) * (length - height));
        self.draw_pages(cx);
        cx.notify();
    }

    // ---- Drawing ---------------------------------------------------------------------

    pub(super) fn paint_strips(&self, look: PageLook, window: &mut Window) {
        let view = self.scroll.view;
        let scale = self.scroll.zoom / self.scroll.factor;
        window.with_content_mask(Some(ContentMask { bounds: view }), |window| {
            window.paint_layer(|window| {
                for index in self.scroll.visible() {
                    let Some(image) = self.image(index) else { continue };
                    // The very pixels of the image, or its letters would be blurred.
                    // Only a text that changes its size is stretched.
                    let pixels = image.size(0);
                    let size =
                        size(px(pixels.width.0 as f32 * scale), px(pixels.height.0 as f32 * scale));
                    let bounds = Bounds { origin: self.strip_origin(index), size };
                    let _ = window.paint_image(
                        bounds,
                        bounds,
                        gpui::Corners::default(),
                        image.clone(),
                        0,
                        false,
                    );
                }
            });
            self.paint_passages(look, window);
        });
    }

    pub(super) fn scroll_bar(
        &self,
        look: PageLook,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let (size, top) = self.scroll.thumb().filter(|_| self.veil.open)?;
        let ink = color(look.ink);
        let held = matches!(self.gesture, Gesture::Thumb { .. });
        Some(
            div()
                .absolute()
                .top(px(top))
                .right_0()
                .w(px(14.0))
                .h(px(size))
                .group("thumb")
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                        let view = this.scroll.view.origin.y;
                        let top = this.scroll.thumb().map_or(0.0, |(_, top)| top);
                        let held = f32::from(event.position.y - view) - top;
                        this.gesture = Gesture::Thumb { held };
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(3.0))
                        .bottom(px(3.0))
                        .right(px(4.0))
                        .w(px(6.0))
                        .rounded_full()
                        .bg(ink.opacity(if held { 0.5 } else { 0.22 }))
                        .group_hover("thumb", |this| this.bg(ink.opacity(0.45))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scroll(tops: &[f32], height: f32) -> Scroll {
        let view = Bounds { origin: Point::default(), size: size(px(100.0), px(height)) };
        Scroll { tops: tops.to_vec(), view, ..Scroll::default() }
    }

    #[test]
    fn only_strips_on_screen_are_shown() {
        let mut scroll = scroll(&[0.0, 100.0, 250.0, 400.0], 120.0);
        assert_eq!(scroll.visible(), 0..2);
        scroll.jump(120.0);
        assert_eq!(scroll.visible(), 1..2);
        scroll.jump(9000.0);
        assert_eq!((scroll.at.at, scroll.visible()), (280.0, 2..3));
        assert_eq!(self::scroll(&[0.0], 120.0).visible(), 0..0, "nothing is laid out yet");
    }

    #[test]
    fn the_thumb_goes_from_one_end_to_the_other() {
        let mut scroll = scroll(&[0.0, 1000.0], 200.0);
        assert_eq!(scroll.thumb(), Some((40.0, 0.0)));
        scroll.jump(f32::MAX);
        assert_eq!(scroll.thumb(), Some((40.0, 160.0)));
        assert_eq!(self::scroll(&[0.0, 100.0], 200.0).thumb(), None, "all of it is on screen");
    }

    #[test]
    fn a_text_grows_around_the_line_being_read() {
        let mut scroll = scroll(&[0.0, 5000.0], 800.0);
        scroll.jump(1000.0);
        scroll.pivot_on(300.0);
        let read = scroll.column(300.0);
        scroll.zoom = 1.25;
        assert_eq!((scroll.column(300.0), scroll.screen(read)), (read, 300.0));
        assert_eq!(scroll.visible(), 0..1);
        // Another line is chosen while it grows: nothing on screen moves.
        let before = [scroll.column(0.0), scroll.column(500.0)];
        scroll.pivot_on(500.0);
        let after = [scroll.column(0.0), scroll.column(500.0)];
        assert!(before.iter().zip(after).all(|(before, after)| (before - after).abs() < 0.01));
        // Laid out again, the same line is lower in the column and at the same height.
        (scroll.tops, scroll.zoom) = (vec![0.0, 6250.0], 1.0);
        scroll.put(1875.0, 500.0);
        assert_eq!(scroll.screen(1875.0), 500.0);
    }

    #[test]
    fn a_text_that_gets_shorter_never_leaves_an_empty_screen() {
        let mut scroll = scroll(&[0.0, 1000.0], 200.0);
        scroll.jump(700.0);
        scroll.tops = vec![0.0, 300.0];
        scroll.shift(0.0);
        assert_eq!((scroll.at.at, scroll.to), (100.0, 100.0));
    }
}
