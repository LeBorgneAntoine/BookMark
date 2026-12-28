//! The popup that tells what is new.

use std::rc::Rc;

use bookmark_ui::{ActiveTokens as _, IconName, caption};
use gpui::{
    App, FontWeight, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Icon, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};

use super::{
    notes::{Notes, split},
    start_tour,
};
use crate::tr;

const WIDTH: f32 = 580.0;
const TALLEST: f32 = 460.0;

pub fn show(notes: Vec<Notes>, window: &mut Window, cx: &mut App) {
    let notes = Rc::new(notes);
    window.open_dialog(cx, move |dialog, window, cx| {
        let t = cx.tokens();
        let several = notes.len() > 1;
        let height = (window.viewport_size().height * 0.55).min(px(TALLEST));
        let sections = notes.iter().map(|notes| {
            let version = match &notes.version {
                Some(version) => tr!("about.version", version = version),
                None => tr!("news.soon"),
            };
            v_flex().gap_4().when(several, |this| this.child(caption(version, cx))).children(
                notes.entries.iter().map(|entry| {
                    let (title, text) = split(entry);
                    v_flex()
                        .gap_1()
                        .children(title.map(|title| {
                            div().font_weight(FontWeight::SEMIBOLD).text_color(t.text).child(title)
                        }))
                        .child(
                            div()
                                .text_size(rems(0.93))
                                .line_height(rems(1.45))
                                .text_color(t.soft)
                                .child(text),
                        )
                }),
            )
        });
        dialog
            .title(tr!("news.title"))
            .w(px(WIDTH))
            .child(
                v_flex()
                    .id("news")
                    .max_h(height)
                    .overflow_y_scroll()
                    .pr_3()
                    .pb_2()
                    .gap_6()
                    .children(sections),
            )
            .footer(
                h_flex()
                    .w_full()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(rems(0.86))
                            .text_color(t.soft)
                            .child(tr!("news.ask")),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("news-later")
                                    .label(tr!("news.later"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("news-tour")
                                    .primary()
                                    .icon(Icon::new(IconName::Sparkles))
                                    .label(tr!("news.tour"))
                                    .on_click(|_, window, cx| {
                                        window.close_dialog(cx);
                                        start_tour(false, window, cx);
                                    }),
                            ),
                    ),
            )
    });
}
