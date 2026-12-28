//! The guided tour: a light goes from one button to the next, and a card says what each does.
//! It only shows. Nothing is pressed for the author, so it costs nothing and changes nothing.

use std::{cell::Cell, rc::Rc, time::Instant};

use bookmark_ui::{
    ActiveTokens as _, IconName, Spotlight, icon_button,
    motion::{Glide, Pace, ease_out},
    spotlight::{beside, find_landmark},
};
use gpui::{
    Bounds, Context, EventEmitter, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, Size, Styled as _, Window, actions, div, point,
    prelude::FluentBuilder as _, px, rems, size,
};
use gpui_component::{
    ElementExt as _, Icon, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use semver::Version;

use super::stops::{Stop, stops};
use crate::tr;

actions!(tour, [NextStop, PreviousStop, EndTour]);

pub const KEY_CONTEXT: &str = "Tour";

const WIDTH: Pixels = px(350.0);
/// Between the edge of a button and the light around it.
const AROUND: Pixels = px(4.0);
const HASTE: f32 = 13.0;
/// The light goes further than this alone, and its card waits for it there: on its way it would
/// hide the light.
const FAR: f32 = 260.0;
/// The card comes when the light is this close.
const CLOSE: f32 = 110.0;

pub enum TourEvent {
    Ended,
}

/// Left, top, width and height of the light, then left and top of the card.
type Places = [f32; 6];

pub struct Tour {
    stops: Vec<&'static Stop>,
    at: usize,
    focus: FocusHandle,
    places: Option<[Glide; 6]>,
    /// Whether the light travels without its card.
    alone: bool,
    seen: Glide,
    pace: Pace,
    /// Measured once drawn.
    card: Rc<Cell<Size<Pixels>>>,
    window: Size<Pixels>,
}

impl EventEmitter<TourEvent> for Tour {}

impl Tour {
    pub fn new(before: Option<&Version>, has_book: bool, cx: &mut Context<Self>) -> Self {
        Self {
            stops: stops(before, has_book),
            at: 0,
            focus: cx.focus_handle(),
            places: None,
            alone: false,
            seen: Glide::new(0.0, HASTE),
            pace: Pace::default(),
            card: Rc::default(),
            window: Size::default(),
        }
    }

    fn go(&mut self, forward: bool, cx: &mut Context<Self>) {
        if !forward {
            self.at = self.at.saturating_sub(1);
        } else if self.at + 1 < self.stops.len() {
            self.at += 1;
        } else {
            cx.emit(TourEvent::Ended);
        }
        cx.notify();
    }

    /// How far the light is from where it goes.
    fn distance(&self, to: &Places) -> f32 {
        self.places.map_or(0.0, |places| (places[0].at - to[0]).hypot(places[1].at - to[1]))
    }

    /// Moves the light and its card towards `to`. Returns whether they still move.
    fn advance(&mut self, to: Places, window: &Window, cx: &gpui::App) -> bool {
        let room = window.viewport_size();
        let measured = self.card.get().height > px(0.0);
        // A window that changes its size takes them along.
        if !measured || self.places.is_none() || self.window != room {
            self.places = Some(to.map(|to| Glide::new(to, HASTE)));
        }
        self.window = room;
        let distance = self.distance(&to);
        self.alone = distance > FAR || (self.alone && distance > 1.0);
        if let Some(places) = self.places.as_mut().filter(|_| self.alone) {
            places[4] = Glide::new(to[4], HASTE);
            places[5] = Glide::new(to[5], HASTE);
        }
        let seconds = if cx.reduce_motion() { 10.0 } else { self.pace.next(Instant::now()) };
        let mut moves = !measured;
        if measured {
            self.seen.advance(1.0, seconds);
            moves |= self.seen.at < 0.996;
        }
        for (place, to) in self.places.iter_mut().flatten().zip(to) {
            place.advance(to, seconds);
            if (place.at - to).abs() > 0.2 {
                moves = true;
            } else {
                *place = Glide::new(to, HASTE);
            }
        }
        if !moves {
            self.seen = Glide::new(1.0, HASTE);
            self.pace.rest();
        }
        moves
    }

    fn render_card(&self, stop: &Stop, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let (at, count) = (self.at, self.stops.len());
        let last = at + 1 == count;
        let card = self.card.clone();
        let next = if last { tr!("tour.done") } else { tr!("tour.next") };
        v_flex()
            .w(WIDTH)
            .p_4()
            .gap_3()
            .rounded(px(16.0))
            .bg(t.raised)
            .border_1()
            .border_color(t.line_strong)
            .shadow_lg()
            .on_prepaint(move |bounds, _, _| card.set(bounds.size))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .flex_none()
                            .size(px(32.0))
                            .rounded(px(9.0))
                            .bg(t.active)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(stop.icon).small()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child((stop.title)()),
                    )
                    .child(
                        icon_button("tour-end", IconName::X, tr!("tour.end"))
                            .xsmall()
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(TourEvent::Ended))),
                    ),
            )
            .child(
                div()
                    .text_size(rems(0.93))
                    .line_height(rems(1.45))
                    .text_color(t.soft)
                    .child((stop.text)()),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(h_flex().gap(px(5.0)).when(count > 1, |this| {
                        this.children((0..count).map(|index| {
                            let here = index == at;
                            div()
                                .h(px(6.0))
                                .w(px(if here { 16.0 } else { 6.0 }))
                                .rounded_full()
                                .bg(if here { t.accent } else { t.line_strong })
                        }))
                    }))
                    .child(
                        h_flex()
                            .gap_2()
                            .when(at > 0, |this| {
                                this.child(
                                    Button::new("tour-back")
                                        .small()
                                        .label(tr!("common.back"))
                                        .on_click(cx.listener(|this, _, _, cx| this.go(false, cx))),
                                )
                            })
                            .child(
                                Button::new("tour-next")
                                    .small()
                                    .primary()
                                    .label(next)
                                    .on_click(cx.listener(|this, _, _, cx| this.go(true, cx))),
                            ),
                    ),
            )
    }
}

impl Render for Tour {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().absolute().top_0().left_0().size_full();
        let Some(stop) = self.stops.get(self.at).copied() else { return root };
        // What it is about may only come with the next frame.
        let Some(there) = find_landmark(stop.landmark, cx) else {
            window.request_animation_frame();
            return root;
        };
        if !self.focus.contains_focused(window, cx) {
            // A dialog that closes gives the keyboard back to what had it.
            let focus = self.focus.clone();
            window.on_next_frame(move |window, cx| {
                if !window.has_active_dialog(cx) {
                    focus.focus(window, cx);
                }
            });
        }
        let lit = Bounds::new(
            there.origin - point(AROUND, AROUND),
            there.size + size(AROUND * 2.0, AROUND * 2.0),
        );
        let at = beside(lit, self.card.get(), window.viewport_size());
        let to = [lit.left(), lit.top(), lit.size.width, lit.size.height, at.x, at.y];
        let to = to.map(f32::from);
        if self.advance(to, window, cx) {
            window.request_animation_frame();
        }
        let there_yet = 1.0 - (self.distance(&to) / CLOSE).min(1.0);
        let card_seen = if self.alone { ease_out(there_yet) } else { 1.0 };
        let [x, y, width, height, left, top] =
            self.places.map_or([px(0.0); 6], |places| places.map(|place| px(place.at)));
        let light = Bounds::new(point(x, y), size(width, height));
        let name = stop.landmark;
        let view = cx.entity();
        root.track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &NextStop, window, cx| {
                // Enter on another button of the card is for that button.
                if this.focus.is_focused(window) { this.go(true, cx) } else { cx.propagate() }
            }))
            .on_action(cx.listener(|this, _: &PreviousStop, _, cx| this.go(false, cx)))
            .on_action(cx.listener(|_, _: &EndTour, _, cx| cx.emit(TourEvent::Ended)))
            .on_prepaint(move |_, window, cx| {
                // Drawn after everything else, so this is where it is now.
                if find_landmark(name, cx) != Some(there) {
                    window.on_next_frame(move |_, cx| view.update(cx, |_, cx| cx.notify()));
                }
            })
            .child(Spotlight::new(
                light,
                ease_out(self.seen.at),
                point(left, top),
                div().opacity(card_seen).child(self.render_card(stop, cx)),
            ))
    }
}
