//! The panel of what a second reader said: accepted or refused one by one.

use bookmark_agent::REVIEW_SKILL;
use bookmark_core::{
    Error,
    id::RemarkId,
    review::{Remark, RemarkKind},
};
use bookmark_ui::{ActiveTokens as _, IconName, caption, empty_state, icon_button};
use gpui::{
    AnyElement, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    text::TextView,
    v_flex,
};

use super::BookView;
use crate::{dialogs::report, services::services, tr};

fn kind_name(kind: RemarkKind) -> SharedString {
    match kind {
        RemarkKind::Contradiction => tr!("remarks.contradiction"),
        RemarkKind::Repetition => tr!("remarks.repetition"),
        RemarkKind::Flat => tr!("remarks.flat"),
        RemarkKind::Unclear => tr!("remarks.unclear"),
    }
}

/// How many remarks are waiting, in words.
pub fn count_label(count: usize) -> SharedString {
    match count {
        1 => tr!("remarks.one"),
        count => tr!("remarks.many", count = count),
    }
}

impl BookView {
    pub(super) fn render_remarks(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let ready = !self.is_running() && self.chapter_to_reread(cx).is_some();
        let mut groups: Vec<AnyElement> = Vec::new();
        for chapter in &self.book.chapters {
            let remarks: Vec<_> =
                self.book.open_remarks().filter(|remark| remark.chapter == chapter.id).collect();
            if remarks.is_empty() {
                continue;
            }
            groups.push(caption(chapter.title.clone(), cx).px_1().pt_3().into_any_element());
            groups.extend(remarks.into_iter().map(|r| self.remark(r, cx).into_any_element()));
        }
        let empty = groups.is_empty();
        let reread = icon_button("reread", IconName::RefreshCw, tr!("remarks.reread"))
            .small()
            .disabled(!ready)
            .on_click(cx.listener(|this, _, window, cx| this.read_again(window, cx)));
        v_flex()
            .size_full()
            .text_color(t.text)
            .child(
                h_flex()
                    .h(px(44.0))
                    .px_3()
                    .flex_none()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(tr!("remarks.title")))
                    .when(!empty, |this| this.child(reread)),
            )
            .children(self.corrected(cx))
            .map(|this| {
                if empty {
                    return this.child(self.nothing_to_say(ready, cx));
                }
                this.child(
                    v_flex()
                        .id("remarks")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px_2()
                        .pb_4()
                        .gap_2()
                        .children(groups)
                        .child(
                            h_flex().justify_center().pt_2().child(
                                Button::new("refuse-all")
                                    .ghost()
                                    .small()
                                    .label(tr!("remarks.refuse_all"))
                                    .disabled(self.is_running())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.refuse(None, window, cx);
                                    })),
                            ),
                        ),
                )
            })
    }

    fn nothing_to_say(&self, ready: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.current_chapter(cx).and_then(|index| self.book.chapters.get(index));
        let read = current.is_some_and(|chapter| self.reread.as_ref() == Some(&chapter.id));
        let (title, hint) = if read {
            (tr!("remarks.fine"), tr!("remarks.fine_hint"))
        } else {
            (tr!("remarks.empty"), tr!("remarks.empty_hint"))
        };
        v_flex()
            .pt(px(70.0))
            .items_center()
            .gap_4()
            .child(empty_state(IconName::Glasses, title, hint, cx))
            .child(
                Button::new("reread-chapter")
                    .small()
                    .icon(Icon::new(IconName::Glasses))
                    .label(tr!("remarks.reread"))
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.read_again(window, cx))),
            )
    }

    /// The way back from the last remark that was accepted, until its chapter changes.
    fn corrected(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let correction = self.correction.as_ref()?;
        let current = self.chapters.get(&correction.remark.chapter)?;
        (**current == *correction.after).then(|| {
            h_flex()
                .flex_none()
                .mx_2()
                .pl_3()
                .pr_1()
                .py_1()
                .justify_between()
                .rounded(px(8.0))
                .bg(cx.tokens().hover)
                .child(div().text_size(rems(0.9)).child(tr!("remarks.accepted")))
                .child(
                    Button::new("take-back")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::Undo2))
                        .label(tr!("remarks.take_back"))
                        .disabled(self.is_running())
                        .on_click(cx.listener(|this, _, window, cx| this.take_back(window, cx))),
                )
        })
    }

    fn remark(&self, remark: &Remark, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let running = self.is_running();
        let key = |part: &str| SharedString::from(format!("{part}-{}", remark.id));
        let passage = |part: &str, text: &str, tint: Hsla| {
            div()
                .px_2()
                .py(px(6.0))
                .rounded(px(6.0))
                .bg(tint)
                .text_size(rems(0.9))
                .child(TextView::markdown(key(part), text.to_owned()))
        };
        let proposal = if remark.replacement.is_empty() {
            let text = div().text_size(rems(0.9)).text_color(t.soft).child(tr!("remarks.remove"));
            text.px_2().into_any_element()
        } else {
            passage("new", &remark.replacement, t.accent.opacity(0.16)).into_any_element()
        };
        let (shown, accepted, refused) = (remark.clone(), remark.id.clone(), remark.id.clone());
        v_flex()
            .id(key("remark"))
            .role(gpui::Role::Button)
            .aria_label(tr!("remarks.show"))
            .tab_index(0)
            .gap_2()
            .p_3()
            .rounded(px(10.0))
            .bg(t.raised)
            .border_1()
            .border_color(t.line)
            .cursor_pointer()
            .hover(|this| this.border_color(t.line_strong))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show_remark(&shown, window, cx);
            }))
            .child(caption(kind_name(remark.kind), cx).text_color(t.soft))
            .when(!remark.note.is_empty(), |this| this.child(remark.note.clone()))
            .child(passage("old", &remark.quote, t.danger.opacity(0.12)))
            .child(proposal)
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new(key("accept"))
                            .small()
                            .primary()
                            .label(tr!("remarks.accept"))
                            .disabled(running)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.accept(&accepted, window, cx);
                            })),
                    )
                    .child(
                        Button::new(key("refuse"))
                            .small()
                            .ghost()
                            .label(tr!("remarks.refuse"))
                            .disabled(running)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.refuse(Some(&refused), window, cx);
                            })),
                    ),
            )
    }

    pub(super) fn toggle_remarks(&mut self, cx: &mut Context<Self>) {
        self.show_remarks(!self.remarks_open, cx);
    }

    /// Both panels of the right side share its place.
    pub(super) fn show_remarks(&mut self, open: bool, cx: &mut Context<Self>) {
        self.remarks_open = open;
        self.context_open &= !open;
        if !open {
            (self.reread, self.correction) = (None, None);
            self.stage.update(cx, |stage, cx| stage.set_mark(None, cx));
        }
        cx.notify();
    }

    /// The chapter on screen, if it has a text.
    fn chapter_to_reread(&self, cx: &gpui::App) -> Option<usize> {
        let index = self.current_chapter(cx)?;
        (self.book.chapters.get(index)?.word_count > 0).then_some(index)
    }

    fn read_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_manuscript(window, cx);
        self.stage.update(cx, |stage, cx| {
            stage.clear_selection(cx);
            stage.set_mark(None, cx);
        });
        if self.start(tr!("prompt.reread").into(), Some(REVIEW_SKILL.into()), window, cx) {
            // Its remarks appear in the panel, not in the conversation.
            self.talk_open = false;
            (self.reread, self.correction) = (None, None);
        }
    }

    /// The manuscript holds a copy of the chapter, which would undo a correction.
    fn leave_manuscript(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage.update(cx, |stage, cx| stage.commit_edit(cx));
        if self.manuscript.is_some() {
            self.toggle_manuscript(window, cx);
        }
    }

    fn show_remark(&mut self, remark: &Remark, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_manuscript(window, cx);
        let mark = (remark.chapter.clone(), remark.quote.clone());
        self.stage.update(cx, |stage, cx| {
            stage.set_mark(Some(mark), cx);
            stage.go_to_mark(cx);
        });
    }

    fn accept(&mut self, id: &RemarkId, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_manuscript(window, cx);
        let services = services(cx);
        if services.is_busy(&self.book.id) {
            report(&Error::Busy, window, cx);
            return;
        }
        match services.library.accept_remark(&self.book.id, id) {
            Ok(correction) => {
                let chapter = correction.remark.chapter.clone();
                self.chapters.insert(chapter.clone(), correction.after.as_str().into());
                self.book.remarks.retain(|remark| &remark.id != id);
                let new = correction.remark.replacement.clone();
                let mark = (!new.is_empty()).then_some((chapter, new));
                self.stage.update(cx, |stage, cx| stage.set_mark(mark, cx));
                self.correction = Some(correction);
                self.compose(cx);
            }
            Err(error) => report(&error, window, cx),
        }
        self.reload(cx);
    }

    fn take_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_manuscript(window, cx);
        let services = services(cx);
        if services.is_busy(&self.book.id) {
            report(&Error::Busy, window, cx);
            return;
        }
        let Some(correction) = self.correction.take() else { return };
        match services.library.take_back(&self.book.id, &correction) {
            Ok(()) => {
                let remark = correction.remark;
                self.chapters.insert(remark.chapter.clone(), correction.before.into());
                let mark = Some((remark.chapter, remark.quote));
                self.stage.update(cx, |stage, cx| stage.set_mark(mark, cx));
                self.compose(cx);
            }
            Err(error) => report(&error, window, cx),
        }
        self.reload(cx);
    }

    /// `None` refuses every remark.
    fn refuse(&mut self, id: Option<&RemarkId>, window: &mut Window, cx: &mut Context<Self>) {
        let services = services(cx);
        let result = if services.is_busy(&self.book.id) {
            Err(Error::Busy)
        } else {
            services.library.refuse_remarks(&self.book.id, id)
        };
        match result {
            Ok(()) => {
                self.stage.update(cx, |stage, cx| stage.set_mark(None, cx));
                self.reload(cx);
            }
            Err(error) => report(&error, window, cx),
        }
    }
}
