//! A light on one thing of the window, and a card beside it: what a guided tour is made of.

use std::collections::HashMap;

use gpui::{
    AnyElement, App, BorderStyle, Bounds, Div, Global, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Point, RenderOnce, Size, Styled as _, Window, black, canvas, div,
    fill, point, px, quad, size, transparent_black,
};
use gpui_component::ElementExt as _;

use crate::ActiveTokens as _;

/// How dark the rest of the window gets.
const DIM: f32 = 0.62;
/// From the lit thing to the card, and from the card to the edges of the window.
const GAP: Pixels = px(14.0);
const MARGIN: Pixels = px(12.0);

/// Where things were last drawn, by name.
#[derive(Default)]
struct Landmarks(HashMap<&'static str, Bounds<Pixels>>);

impl Global for Landmarks {}

/// Gives a name to something on screen, for a [`Spotlight`] to find it.
pub fn landmark(name: &'static str, element: impl IntoElement) -> Div {
    div().child(element).on_prepaint(move |bounds, _, cx| {
        cx.default_global::<Landmarks>().0.insert(name, bounds);
    })
}

pub fn find_landmark(name: &str, cx: &App) -> Option<Bounds<Pixels>> {
    cx.try_global::<Landmarks>()?.0.get(name).copied()
}

/// The place of a card: under what it is about if there is room, otherwise over it, and always
/// inside the window.
pub fn beside(lit: Bounds<Pixels>, card: Size<Pixels>, window: Size<Pixels>) -> Point<Pixels> {
    let under = lit.bottom() + GAP;
    let over = lit.top() - GAP - card.height;
    let lowest = (window.height - card.height - MARGIN).max(MARGIN);
    let y = if under <= lowest {
        under
    } else if over >= MARGIN {
        over
    } else {
        lowest
    };
    let furthest = (window.width - card.width - MARGIN).max(MARGIN);
    point((lit.center().x - card.width / 2.0).clamp(MARGIN, furthest), y)
}

/// Covers the window except `lit`, and keeps the mouse from what is under.
#[derive(IntoElement)]
pub struct Spotlight {
    lit: Bounds<Pixels>,
    seen: f32,
    card: AnyElement,
    at: Point<Pixels>,
}

impl Spotlight {
    /// `at` is the place of the card, `seen` how much of all this is there.
    pub fn new(lit: Bounds<Pixels>, seen: f32, at: Point<Pixels>, card: impl IntoElement) -> Self {
        Self { lit, seen, card: card.into_any_element(), at }
    }
}

impl RenderOnce for Spotlight {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let accent = cx.tokens().accent;
        let lit = self.lit;
        let radius = px(12.0).min(lit.size.height / 2.0);
        let shade = canvas(
            |_, _, _| {},
            move |all, (), window, _| {
                let dim = black().opacity(DIM);
                if lit.size.width <= px(0.0) {
                    window.paint_quad(fill(all, dim));
                    return;
                }
                // The shade is the border of the hole: one shape, with a smooth round edge.
                let reach = all.size.width + all.size.height;
                let grown = |by: Pixels| {
                    let corner = lit.origin - point(by, by);
                    Bounds::new(corner, lit.size + size(by * 2.0, by * 2.0))
                };
                let ring = |by: Pixels, width: Pixels, color| {
                    quad(
                        grown(by),
                        radius + by,
                        transparent_black(),
                        width,
                        color,
                        BorderStyle::Solid,
                    )
                };
                window.paint_quad(ring(reach, reach, dim));
                window.paint_quad(ring(px(6.0), px(4.0), accent.opacity(0.22)));
                window.paint_quad(ring(px(2.0), px(2.0), accent));
            },
        );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .opacity(self.seen)
            .child(shade.absolute().top_0().left_0().size_full())
            .child(div().absolute().left(self.at.x).top(self.at.y).child(self.card))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    #[test]
    fn a_card_stays_in_the_window_and_off_what_it_is_about() {
        let (card, window) = (size(px(340.0), px(180.0)), size(px(920.0), px(620.0)));
        let everywhere = [
            lit(8.0, 8.0, 30.0, 30.0),
            lit(700.0, 8.0, 30.0, 30.0),
            lit(80.0, 500.0, 760.0, 110.0),
            lit(860.0, 580.0, 30.0, 30.0),
        ];
        for lit in everywhere {
            let place = Bounds::new(beside(lit, card, window), card);
            assert!(!place.intersects(&lit), "{lit:?}");
            assert!(place.left() >= MARGIN && place.right() <= window.width - MARGIN);
            assert!(place.top() >= MARGIN && place.bottom() <= window.height - MARGIN);
        }
        // Nowhere to go: it covers what it is about rather than leave the window.
        let place = beside(lit(0.0, 0.0, 920.0, 620.0), card, window);
        assert!(place.y + card.height <= window.height);
    }
}
