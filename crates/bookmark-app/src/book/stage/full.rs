//! The book on the whole screen: two pages that touch every edge, and nothing else.
//!
//! They are cut to the shape of the screen and turn like those of the book. Its cover stays
//! closed under them, for the way from and to the shelf.

use bookmark_typeset::PageLook;
use bookmark_ui::book::{Place as Site, Print, paint_page};
use gpui::{Bounds, ContentMask, Context, Pixels, Window, fill, point, px, size};

use super::{Geometry, Stage, StageEvent, View, color, sides};
use crate::session::Place;

impl Stage {
    /// Whether the pages were laid out for the window as it is.
    fn fits(&self) -> bool {
        let Some(geometry) = self.pages() else { return false };
        let (width, height) = self.layout.style.page_size();
        let area = geometry.area.size;
        (geometry.unit * width * 2.0 - area.width).abs() < px(1.0)
            && (geometry.unit * height - area.height).abs() < px(1.0)
    }

    /// Whether what the reader will see is ready.
    pub(super) fn has_full_pages(&self, window: &Window) -> bool {
        // The room of an earlier window is remembered until the next one is measured.
        let height = window.viewport_size().height;
        let fits = |geometry: &Geometry| {
            self.whole && (geometry.area.size.height - height).abs() < px(1.0) && self.fits()
        };
        let Some(geometry) = self.pages().filter(fits) else { return false };
        let drawn =
            |page| self.textures.get(&page).is_some_and(|texture| texture.width == geometry.width);
        self.open_pages().into_iter().all(drawn)
    }

    /// Whether drawing pages would be of no use: they are about to get another size.
    pub(super) fn awaits_size(&self) -> bool {
        self.view() == View::Full && !self.change.ready && !self.fits()
    }

    /// Pages that fill a window. Until they are laid out for its new size, they are only
    /// made larger or smaller.
    pub(super) fn full_geometry(&self, geometry: Geometry) -> Geometry {
        let (width, height) = self.layout.style.page_size();
        let area = geometry.area;
        let factor = self.factor;
        let snap = |value: Pixels| px((f32::from(value) * factor).round() / factor);
        let unit = (f32::from(area.size.width) / 2.0 / width)
            .min(f32::from(area.size.height) / height)
            .max(0.05);
        // Whole device pixels, or letters would be blurred.
        let columns = (width * unit * factor).round().max(1.0);
        let rows = (height * unit * factor).round().max(1.0);
        let page = size(px(columns / factor), px(rows / factor));
        Geometry {
            area,
            page,
            top: snap(area.center().y - page.height / 2.0),
            center: snap(area.center().x),
            unit: px(unit),
            width: columns as u32,
        }
    }

    /// Opens the pages at a place, without turning any.
    pub(super) fn open_full(&mut self, place: &Place, cx: &mut Context<Self>) {
        let spread = self.spread_at(place);
        self.lay_full(spread, cx);
    }

    pub(super) fn lay_full(&mut self, spread: i32, cx: &mut Context<Self>) {
        self.land_all(cx);
        self.spread = self.layout.clamp(spread).max(0);
        if !self.veil.open {
            self.cover_book(true, cx.reduce_motion());
        }
        self.draw_pages(cx);
        cx.emit(StageEvent::Moved);
        cx.notify();
    }

    pub(super) fn paint_full(&mut self, look: PageLook, window: &mut Window) {
        let Some(geometry) = self.pages() else { return };
        let paper = color(look.paper);
        let spine = point(geometry.center, geometry.top);
        let (low, high) = match (self.turns.first(), self.turns.last()) {
            (Some(first), Some(last)) => (first.low, last.high),
            _ => (self.spread, self.spread),
        };
        window.with_content_mask(Some(ContentMask { bounds: geometry.area }), |window| {
            window.paint_quad(fill(geometry.area, paper));
            for (spread, right) in [(low, 0), (high, 1)] {
                // Nothing is open while the book comes from the shelf.
                let Some(page) = usize::try_from(spread).ok().map(|spread| spread * 2 + right)
                else {
                    continue;
                };
                let x = if right == 1 { spine.x } else { spine.x - geometry.page.width };
                let bounds = Bounds { origin: point(x, spine.y), size: geometry.page };
                paint_page(window, bounds, self.image(page), paper);
            }
            if self.turns.is_empty() {
                self.paint_passages(look, window);
            }
            let pixel = geometry.pixel();
            let site = Site {
                spine,
                pixel,
                page: (geometry.page.width / pixel, geometry.page.height / pixel),
                cloth: None,
                raised: 0.0,
                zoom: 1.0,
            };
            for at in self.painting_order() {
                let [front, back] = sides(self.turns[at].low, self.turns[at].high)
                    .map(|page| page.map_or(Print::Blank(paper), |page| self.print(page, paper)));
                self.turns[at].sheet.paint(window, &site, &front, &back);
            }
        });
    }
}
