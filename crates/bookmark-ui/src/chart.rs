//! Figures and small charts.

use gpui::{
    App, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, relative, rems,
};
use gpui_component::{h_flex, tooltip::Tooltip, v_flex};

use crate::{ActiveTokens as _, caption};

/// A number that stands on its own, under what it is.
pub fn figure(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    cx: &App,
) -> gpui::Div {
    v_flex()
        .min_w(px(96.0))
        .gap(px(2.0))
        .child(caption(label, cx))
        .child(div().text_size(rems(1.3)).font_weight(FontWeight::SEMIBOLD).child(value.into()))
}

/// A thin bar filled up to `share`, from 0 to 1.
pub fn meter(share: f32, cx: &App) -> gpui::Div {
    let t = cx.tokens();
    div().w_full().h(px(4.0)).rounded_full().bg(t.hover).child(
        div()
            .h_full()
            .min_w(px(4.0))
            .w(relative(share.clamp(0.0, 1.0)))
            .rounded_full()
            .bg(t.accent),
    )
}

pub struct Bar {
    pub value: f64,
    /// Shown when the bar is pointed at.
    pub label: SharedString,
}

/// Amounts over time, one bar each.
#[derive(IntoElement)]
pub struct Bars {
    bars: Vec<Bar>,
    top: SharedString,
    from: SharedString,
    to: SharedString,
}

impl Bars {
    /// `top` is the text of the highest value; `from` and `to` name both ends of the axis.
    pub fn new(
        bars: Vec<Bar>,
        top: impl Into<SharedString>,
        from: impl Into<SharedString>,
        to: impl Into<SharedString>,
    ) -> Self {
        Self { bars, top: top.into(), from: from.into(), to: to.into() }
    }
}

impl RenderOnce for Bars {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.tokens();
        let highest = self.bars.iter().map(|bar| bar.value).fold(0.0, f64::max);
        let bars = self.bars.into_iter().enumerate().map(|(index, bar)| {
            let share = if highest > 0.0 { (bar.value / highest) as f32 } else { 0.0 };
            let label = bar.label.clone();
            // The whole column answers the mouse, however small its bar.
            v_flex()
                .id(("bar", index))
                .role(gpui::Role::Image)
                .aria_label(bar.label)
                .flex_1()
                .h_full()
                .justify_end()
                .px(px(1.0))
                .rounded_t(px(4.0))
                .hover(|this| this.bg(t.hover))
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .when(share > 0.0, |this| {
                    this.child(
                        div()
                            .w_full()
                            .h(relative(share))
                            .min_h(px(2.0))
                            .rounded_t(px(3.0))
                            .bg(t.accent),
                    )
                })
        });
        v_flex()
            .w_full()
            .gap_1()
            .child(caption(self.top, cx))
            .child(
                h_flex()
                    .w_full()
                    .h(px(96.0))
                    .items_end()
                    .border_t_1()
                    .border_b_1()
                    .border_color(t.line)
                    .children(bars),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(caption(self.from, cx))
                    .child(caption(self.to, cx)),
            )
    }
}
