//! A whole chapter as plain text, for long edits.

use std::{sync::Arc, time::Duration};

use bookmark_core::{book::count_words, id::ChapterId};
use bookmark_typeset::BookFont;
use bookmark_ui::ActiveTokens as _;
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Task, Window, div, px, rems,
};
use gpui_component::{
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    v_flex,
};

use crate::{fonts::family, i18n::number, preferences::settings, tr};

/// Text is saved this long after the last key.
const REST: Duration = Duration::from_millis(900);

/// Emitted when the text has to be saved.
pub struct Written {
    pub chapter: ChapterId,
    pub content: String,
}

pub struct ManuscriptEditor {
    chapter: ChapterId,
    title: SharedString,
    saved: Arc<str>,
    input: Entity<TextareaState>,
    waiting: Option<Task<()>>,
    _events: Subscription,
}

impl EventEmitter<Written> for ManuscriptEditor {}

impl ManuscriptEditor {
    pub fn new(
        chapter: ChapterId,
        title: String,
        content: Arc<str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = SharedString::from(content.to_string());
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(tr!("book.write_here")).default_value(text)
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let events = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.waiting = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(REST).await;
                    let _ = this.update_in(cx, |this, window, cx| this.save(window, cx));
                }));
                cx.notify();
            }
        });
        Self { chapter, title: title.into(), saved: content, input, waiting: None, _events: events }
    }

    /// Saves now, if there is anything to save.
    pub fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.waiting = None;
        let content = self.input.read(cx).value().to_string();
        if *content != *self.saved {
            self.saved = content.as_str().into();
            cx.emit(Written { chapter: self.chapter.clone(), content });
        }
    }
}

impl Render for ManuscriptEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let book = &settings(cx).book;
        let size = px(book.font_size as f32 + 1.0);
        let words = count_words(&self.input.read(cx).value());
        v_flex().size_full().items_center().px_6().pt_4().child(
            v_flex()
                .size_full()
                .max_w(px(760.0))
                .gap_3()
                .child(
                    h_flex()
                        .justify_between()
                        .items_baseline()
                        .child(
                            div()
                                .text_size(rems(1.4))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(rems(0.86))
                                .text_color(t.faint)
                                .child(tr!("contents.words", count = number(words))),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .font_family(family(BookFont::from_key(&book.font), cx))
                        .text_size(size)
                        .line_height(size * 1.7)
                        .child(
                            Textarea::new(&self.input)
                                .appearance(false)
                                .bordered(false)
                                .h(gpui::relative(1.0))
                                .aria_label(tr!("book.manuscript"))
                                .line_height(size * 1.7)
                                .text_size(size),
                        ),
                ),
        )
    }
}
