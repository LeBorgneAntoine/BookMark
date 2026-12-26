//! The conversation with the agents, above the prompt.

use bookmark_core::{
    ai::Source,
    conversation::{ActionRecord, ConversationEntry, Role},
    id::CheckpointId,
};
use bookmark_ui::{
    ActiveTokens as _, IconName, icon_button,
    motion::{FADE, ease_out},
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    text::TextView,
    v_flex,
};

use super::{
    BookView,
    remarks::count_label,
    writer::{Outcome, Progress},
};
use crate::{
    dialogs::{confirm_removal, report},
    i18n::{describe_code, dollars, number},
    services::services,
    settings::Page,
    shell::{Destination, navigate},
    tr,
};

/// Older messages stay in the book's folder but are not shown.
const SHOWN: usize = 40;

fn tool_name(tool: &str) -> SharedString {
    let key = format!("tools.{tool}");
    let text = rust_i18n::t!(&key);
    if text.ends_with(&key) { tool.to_owned().into() } else { text.into_owned().into() }
}

impl BookView {
    pub(super) fn render_talk(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = cx.tokens();
        if !self.talk_open {
            let above =
                h_flex().absolute().bottom_full().left_0().right_0().mb_2().justify_center();
            let line = match self.run.as_ref().filter(|run| !run.ahead) {
                Some(run) => Some(status(&run.progress, cx).px_4()),
                None => self
                    .stalled_line(cx)
                    .or_else(|| self.reply_line(cx))
                    .or_else(|| self.invitation(cx))
                    .or_else(|| self.editing_line(cx)),
            };
            return above
                .children(line.map(|line| {
                    line.py(px(6.0))
                        .rounded_full()
                        .bg(t.raised)
                        .border_1()
                        .border_color(t.line_strong)
                        .shadow_lg()
                        .occlude()
                }))
                .into_any_element();
        }
        let height = (window.viewport_size().height * 0.42).min(px(420.0));
        let from = self.conversation.len().saturating_sub(SHOWN);
        let last = self.conversation.len().wrapping_sub(1);
        let running = self.is_answering();
        let mut messages: Vec<AnyElement> = Vec::new();
        for (index, entry) in self.conversation.iter().enumerate().skip(from) {
            messages.push(self.message(index, entry, index == last && !running, cx));
        }
        if let Some(run) = self.run.as_ref().filter(|run| !run.ahead) {
            let progress = &run.progress;
            messages.push(bubble(progress.prompt.clone(), cx));
            messages.push(
                v_flex()
                    .gap_2()
                    .when(!progress.text.trim().is_empty(), |this| {
                        this.child(TextView::markdown("live-text", progress.text.trim().to_owned()))
                    })
                    .children(actions(&progress.actions, cx))
                    .child(status(progress, cx))
                    .into_any_element(),
            );
        }
        if let Some(failure) = &self.failure {
            messages.push(self.failure(failure, cx));
        }
        let empty = messages.is_empty();
        v_flex()
            .absolute()
            .bottom_full()
            .left_0()
            .right_0()
            .mb_2()
            .max_h(height)
            .rounded(px(18.0))
            .bg(t.raised)
            .border_1()
            .border_color(t.line_strong)
            .shadow_xl()
            .occlude()
            .child(
                h_flex()
                    .flex_none()
                    .justify_between()
                    .pl_4()
                    .pr_2()
                    .pt_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(tr!("talk.title")))
                    .child(
                        h_flex()
                            .gap_1()
                            .when(!empty && !running, |this| {
                                this.child(
                                    icon_button("clear-talk", IconName::Trash, tr!("talk.clear"))
                                        .small()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.clear_talk(window, cx);
                                        })),
                                )
                            })
                            .child(
                                icon_button(
                                    "close-talk",
                                    IconName::ChevronDown,
                                    tr!("common.close"),
                                )
                                .small()
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.talk_open = false;
                                        cx.notify();
                                    },
                                )),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("messages")
                    .track_scroll(&self.talk_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .pb_4()
                    .pt_2()
                    .gap_4()
                    .when(empty, |this| {
                        this.child(div().text_color(t.soft).child(tr!("talk.empty")))
                    })
                    .children(messages),
            )
            .with_animation("talk", Animation::new(FADE).with_easing(ease_out), |this, t| {
                this.opacity(t).mb(px(8.0 - 10.0 * (1.0 - t)))
            })
            .into_any_element()
    }

    /// The last answer in one line, once the agent has written in the book.
    fn reply_line(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let entry =
            self.conversation.last().filter(|entry| self.reply && entry.role != Role::User)?;
        let text = entry.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let remarks = self.book.open_remarks().count();
        Some(
            h_flex()
                .max_w_full()
                .gap_2()
                .pl_4()
                .pr_2()
                .child(
                    div()
                        .id("reply")
                        .role(gpui::Role::Button)
                        .aria_label(tr!("talk.title"))
                        .min_w_0()
                        .truncate()
                        .cursor_pointer()
                        .text_size(rems(0.9))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.talk_open = true;
                            this.talk_scroll.scroll_to_bottom();
                            cx.notify();
                        }))
                        .child(text),
                )
                .children(
                    entry
                        .checkpoint
                        .clone()
                        .filter(|_| changed(&entry.actions))
                        .map(|checkpoint| self.undo(checkpoint, cx)),
                )
                .when(remarks > 0 && !self.remarks_open, |this| {
                    this.child(
                        Button::new("see-remarks")
                            .xsmall()
                            .icon(Icon::new(IconName::Glasses))
                            .label(count_label(remarks))
                            .on_click(cx.listener(|this, _, _, cx| this.show_remarks(true, cx))),
                    )
                })
                .child(
                    icon_button("close-reply", IconName::X, tr!("common.close")).xsmall().on_click(
                        cx.listener(|this, _, _, cx| {
                            this.reply = false;
                            cx.notify();
                        }),
                    ),
                ),
        )
    }

    /// While the book is empty, offers to have it begun.
    fn invitation(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.book.chapters.is_empty().then(|| {
            h_flex().px_2().child(
                Button::new("begin")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::WandSparkles))
                    .label(tr!("book.begin"))
                    .on_click(cx.listener(|this, _, window, cx| this.begin("", window, cx))),
            )
        })
    }

    /// Says what clicks do in edit mode, and how to leave it.
    fn editing_line(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        self.is_editing(cx).then(|| {
            h_flex()
                .max_w_full()
                .gap_2()
                .pl_4()
                .pr_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(0.9))
                        .text_color(cx.tokens().soft)
                        .child(tr!("book.edit_hint")),
                )
                .child(
                    Button::new("stop-editing")
                        .xsmall()
                        .icon(Icon::new(IconName::Check))
                        .label(tr!("book.edit_done"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_editing(window, cx)),
                        ),
                )
        })
    }

    fn undo(&self, checkpoint: CheckpointId, cx: &mut Context<Self>) -> Button {
        Button::new("undo")
            .xsmall()
            .icon(Icon::new(IconName::Undo2))
            .label(tr!("talk.undo"))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.reply = false;
                this.restore(&checkpoint, window, cx);
            }))
    }

    fn message(
        &self,
        index: usize,
        entry: &ConversationEntry,
        latest: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if entry.role == Role::User {
            return bubble(entry.text.clone(), cx);
        }
        let t = cx.tokens();
        let checkpoint = entry.checkpoint.clone().filter(|_| latest && changed(&entry.actions));
        v_flex()
            .gap_2()
            .when(!entry.text.trim().is_empty(), |this| {
                this.child(TextView::markdown(("message", index), entry.text.clone()))
            })
            .children(actions(&entry.actions, cx))
            .children(sources(index, &entry.sources, cx))
            .child(
                h_flex()
                    .gap_2()
                    .text_size(rems(0.8))
                    .text_color(t.faint)
                    .when(entry.cost > 0.0, |this| {
                        this.child(tr!("talk.cost", amount = dollars(entry.cost)))
                    })
                    .children(checkpoint.map(|checkpoint| self.undo(checkpoint, cx))),
            )
            .into_any_element()
    }

    fn failure(&self, failure: &Outcome, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.tokens();
        let (text, needs_settings) = match failure {
            Outcome::Failed(code) => {
                (describe_code(code), matches!(code.as_str(), "missing_api_key" | "unauthorized"))
            }
            _ => (tr!("talk.step_limit"), false),
        };
        h_flex()
            .gap_3()
            .p_3()
            .rounded(px(10.0))
            .bg(t.danger.opacity(0.12))
            .child(div().flex_1().min_w_0().child(text))
            .when(!needs_settings && self.is_unwritten(), |this| {
                this.child(
                    Button::new("begin-again")
                        .small()
                        .label(tr!("common.retry"))
                        .on_click(cx.listener(|this, _, window, cx| this.begin("", window, cx))),
                )
            })
            .when(needs_settings, |this| {
                this.child(
                    Button::new("open-ai")
                        .small()
                        .primary()
                        .label(tr!("talk.open_settings"))
                        .on_click(|_, window, cx| {
                            navigate(Destination::Settings(Page::Ai), window, cx);
                        }),
                )
            })
            .into_any_element()
    }

    fn clear_talk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        confirm_removal(
            tr!("talk.clear_title"),
            tr!("talk.clear_text"),
            tr!("talk.clear"),
            window,
            cx,
            move |window, cx| {
                view.update(cx, |this, cx| {
                    match services(cx).library.clear_conversation(&this.book.id) {
                        Ok(()) => this.reload(cx),
                        Err(error) => report(&error, window, cx),
                    }
                });
            },
        );
    }
}

/// Whether an agent changed anything worth undoing.
fn changed(actions: &[ActionRecord]) -> bool {
    let reads = |tool: &str| {
        tool.starts_with("read_")
            || matches!(tool, "load_skill" | "search_web" | "offer_directions" | "report_remarks")
    };
    actions.iter().any(|action| action.ok && !reads(&action.tool))
}

/// What the agent is doing.
fn status(progress: &Progress, cx: &gpui::App) -> gpui::Div {
    let written = progress
        .draft
        .as_ref()
        .filter(|draft| !draft.saved)
        .map(|draft| bookmark_core::book::count_words(&draft.text));
    let text = match (&progress.activity, written) {
        (Some(tool), Some(words)) => {
            tr!("talk.writing", tool = tool_name(tool), count = number(words))
        }
        (Some(tool), None) => tool_name(tool),
        _ => tr!("talk.thinking"),
    };
    h_flex()
        .gap_2()
        .text_size(rems(0.9))
        .text_color(cx.tokens().soft)
        .child(Spinner::new().small())
        .child(text)
}

/// What the author said.
fn bubble(text: String, cx: &gpui::App) -> AnyElement {
    h_flex()
        .w_full()
        .justify_end()
        .child(
            div()
                .max_w(gpui::relative(0.82))
                .px_3()
                .py_2()
                .rounded(px(14.0))
                .bg(cx.tokens().active)
                .child(text),
        )
        .into_any_element()
}

/// The pages an agent found on the web. They open in the browser.
fn sources(message: usize, sources: &[Source], cx: &gpui::App) -> Option<AnyElement> {
    let t = cx.tokens();
    if sources.is_empty() {
        return None;
    }
    let links = sources.iter().enumerate().map(|(index, source)| {
        let url = source.url.clone();
        // The site says more about trust than the title a page gives itself.
        let site = url.split('/').nth(2).unwrap_or_default().trim_start_matches("www.");
        let label = format!("{site} · {}", source.title);
        h_flex()
            .id(("source", message * 1000 + index))
            .role(gpui::Role::Link)
            .aria_label(label.clone())
            .gap_1()
            .px_2()
            .py(px(2.0))
            .rounded_full()
            .border_1()
            .border_color(t.line_strong)
            .cursor_pointer()
            .text_size(rems(0.8))
            .text_color(t.soft)
            .hover(|this| this.bg(t.hover).text_color(t.text))
            .on_click(move |_, _, cx| cx.open_url(&url))
            .child(Icon::new(IconName::ExternalLink).xsmall())
            .child(div().max_w(px(320.0)).truncate().child(label))
    });
    let title = div().text_size(rems(0.8)).text_color(t.faint).child(tr!("talk.sources"));
    Some(h_flex().flex_wrap().gap_1().child(title).children(links).into_any_element())
}

/// What an agent did, as a row of labels.
fn actions(records: &[ActionRecord], cx: &gpui::App) -> Option<AnyElement> {
    let t = cx.tokens();
    if records.is_empty() {
        return None;
    }
    let labels = records.iter().map(|record| {
        let name = tool_name(&record.tool);
        let label: SharedString = if record.target.is_empty() {
            name
        } else {
            format!("{name} · {}", record.target).into()
        };
        h_flex()
            .gap_1()
            .px_2()
            .py(px(2.0))
            .rounded_full()
            .bg(t.hover)
            .text_size(rems(0.8))
            .text_color(if record.ok { t.soft } else { t.danger })
            .child(Icon::new(if record.ok { IconName::Check } else { IconName::X }).xsmall())
            .child(div().max_w(px(320.0)).truncate().child(label))
    });
    Some(h_flex().flex_wrap().gap_1().children(labels).into_any_element())
}
