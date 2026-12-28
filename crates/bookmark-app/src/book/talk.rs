//! The conversation with the agents, above the prompt.

use bookmark_agent::{CONTINUE_STORY, OFFER_DIRECTIONS, REPORT_REMARKS, changes_book};
use bookmark_core::{
    ai::Source,
    attachment::Attachment,
    conversation::{ActionRecord, ConversationEntry, Interruption, Role},
    id::CheckpointId,
};
use bookmark_ui::{
    ActiveTokens as _, IconName, icon_button,
    motion::{FADE, ease_out},
};
use gpui::{
    Animation, AnimationExt as _, AnyElement, Context, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, ScrollEvent, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    clipboard::Clipboard,
    h_flex,
    label::Label,
    spinner::Spinner,
    text::TextView,
    v_flex,
};

use super::{BookView, Panel, remarks::count_label, writer::Progress};
use crate::{
    dialogs::{confirm_removal, report},
    files,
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
                Some(run) => Some(self.status(&run.progress, cx).pl_4().pr_2()),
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
        // Asked for on each frame rather than in advance: an order left waiting would undo what
        // the wheel does meanwhile.
        let below = self.talk_scroll.max_offset().y + self.talk_scroll.offset().y;
        self.talk_follows |= below < px(2.0);
        if self.talk_follows {
            self.talk_scroll.scroll_to_bottom();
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
            messages.push(bubble(
                "live-request",
                progress.prompt.clone(),
                &progress.files,
                None,
                cx,
            ));
            messages.push(
                v_flex()
                    .gap_2()
                    .when(!progress.text.trim().is_empty(), |this| {
                        this.child(TextView::markdown("live-text", progress.text.trim().to_owned()))
                    })
                    .children(actions(&progress.actions, cx))
                    .child(self.status(progress, cx))
                    .into_any_element(),
            );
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
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, window, _| {
                        if event.delta.pixel_delta(window.line_height()).y > px(0.0) {
                            this.talk_follows = false;
                        }
                    }))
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
                            this.talk_follows = true;
                            cx.notify();
                        }))
                        .child(text),
                )
                .children(self.undo(entry, cx))
                .when(remarks > 0 && self.panel != Some(Panel::Remarks), |this| {
                    this.child(
                        Button::new("see-remarks")
                            .xsmall()
                            .icon(Icon::new(IconName::Glasses))
                            .label(count_label(remarks))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_panel(Some(Panel::Remarks), cx)
                            })),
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
                    .on_click(
                        cx.listener(|this, _, window, cx| this.begin("", Vec::new(), window, cx)),
                    ),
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

    /// Takes back what a turn changed, or puts it back.
    fn undo(&self, entry: &ConversationEntry, cx: &mut Context<Self>) -> Option<Button> {
        let checkpoint = undoable(entry)?.clone();
        let (icon, label) = if entry.undone {
            (IconName::Redo2, tr!("talk.redo"))
        } else {
            (IconName::Undo2, tr!("talk.undo"))
        };
        let button = Button::new("undo").xsmall().icon(Icon::new(icon)).label(label);
        Some(button.on_click(cx.listener(move |this, _, window, cx| {
            this.reply = false;
            this.restore(&checkpoint, window, cx);
        })))
    }

    /// What the agent is doing, and how to stop it.
    fn status(&self, progress: &Progress, cx: &mut Context<Self>) -> gpui::Div {
        h_flex().gap_3().child(status(progress, cx)).child(
            Button::new("stop-run")
                .xsmall()
                .icon(Icon::new(IconName::CircleStop))
                .label(tr!("prompt.stop"))
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
        )
    }

    fn message(
        &self,
        index: usize,
        entry: &ConversationEntry,
        latest: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if entry.role == Role::User {
            let asked = entry.clone();
            let edit = icon_button(("edit-request", index), IconName::Pencil, tr!("talk.edit"))
                .xsmall()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.edit_request(&asked, window, cx);
                }));
            return bubble(("request", index), entry.text.clone(), entry.files(), Some(edit), cx);
        }
        let t = cx.tokens();
        let undo = latest.then(|| self.undo(entry, cx)).flatten();
        let again = (latest && last_turn(&self.conversation).is_some()).then(|| {
            Button::new("try-again")
                .xsmall()
                .icon(Icon::new(IconName::RefreshCw))
                .label(tr!("common.retry"))
                .tooltip(tr!("talk.again"))
                .on_click(cx.listener(|this, _, window, cx| this.try_again(window, cx)))
        });
        let outcome = match &entry.interruption {
            _ if entry.undone => Some(tr!("talk.taken_back")),
            Some(Interruption::Stopped) => Some(tr!("talk.stopped")),
            None if !has_result(&entry.actions) && entry.cost > 0.0 => Some(tr!("talk.unchanged")),
            _ => None,
        };
        let has_text = !entry.text.trim().is_empty();
        v_flex()
            .gap_2()
            .when(has_text, |this| {
                this.child(TextView::markdown(("message", index), entry.text.clone()))
            })
            .children(actions(&entry.actions, cx))
            .children(sources(index, &entry.sources, cx))
            .children(failure(entry.interruption.as_ref(), latest, cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .text_size(rems(0.8))
                    .text_color(t.faint)
                    .when(entry.cost > 0.0, |this| {
                        this.child(tr!("talk.cost", amount = dollars(entry.cost)))
                    })
                    .children(outcome)
                    .when(has_text, |this| {
                        this.child(copy(("copy-message", index), entry.text.clone()))
                    })
                    .children(undo)
                    .children(again),
            )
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

/// The last request and its answer, if it can be sent again.
pub(super) fn last_turn(
    conversation: &[ConversationEntry],
) -> Option<(&ConversationEntry, &ConversationEntry)> {
    let [.., asked, answer] = conversation else { return None };
    let goes_on_by_itself = answer.actions.iter().any(|action| action.tool == CONTINUE_STORY);
    (asked.role == Role::User && answer.role == Role::Assistant && !goes_on_by_itself)
        .then_some((asked, answer))
}

/// Where to go back to, if the turn changed anything worth undoing.
pub(super) fn undoable(entry: &ConversationEntry) -> Option<&CheckpointId> {
    let changed = entry.actions.iter().any(|action| action.ok && changes_book(&action.tool));
    // The beginning of a text may have been saved when the agent was interrupted.
    entry.checkpoint.as_ref().filter(|_| changed || entry.interruption.is_some())
}

/// Whether anything but words came out of a turn.
fn has_result(actions: &[ActionRecord]) -> bool {
    let results = [OFFER_DIRECTIONS, REPORT_REMARKS];
    actions.iter().any(|a| a.ok && (changes_book(&a.tool) || results.contains(&a.tool.as_str())))
}

/// Why an agent could not finish. How to mend it is only said under the latest answer.
fn failure(
    interruption: Option<&Interruption>,
    latest: bool,
    cx: &gpui::App,
) -> Option<AnyElement> {
    let (text, needs_settings) = match interruption? {
        Interruption::Failed(code) => {
            (describe_code(code), matches!(code.as_str(), "missing_api_key" | "unauthorized"))
        }
        Interruption::StepLimit => (tr!("talk.step_limit"), false),
        Interruption::Stopped => return None,
    };
    let line = h_flex()
        .gap_3()
        .p_3()
        .rounded(px(10.0))
        .bg(cx.tokens().danger.opacity(0.12))
        .child(div().flex_1().min_w_0().child(text))
        .when(needs_settings && latest, |this| {
            this.child(
                Button::new("open-ai").small().primary().label(tr!("talk.open_settings")).on_click(
                    |_, window, cx| navigate(Destination::Settings(Page::Ai), window, cx),
                ),
            )
        });
    Some(line.into_any_element())
}

fn copy(id: impl Into<gpui::ElementId>, text: String) -> Clipboard {
    Clipboard::new(id).value(text).tooltip(tr!("talk.copy"))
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

/// What the author said. Its buttons show under the mouse.
fn bubble(
    id: impl Into<gpui::ElementId>,
    text: String,
    files: &[Attachment],
    edit: Option<Button>,
    cx: &gpui::App,
) -> AnyElement {
    let id = id.into();
    let group = SharedString::from(id.to_string());
    let buttons = edit.map(|edit| {
        h_flex()
            .flex_none()
            .opacity(0.0)
            .group_hover(group.clone(), |this| this.opacity(1.0))
            .child(copy((id.clone(), "copy"), text.clone()))
            .child(edit)
    });
    h_flex()
        .group(group)
        .w_full()
        .justify_end()
        .gap_1()
        .children(buttons)
        .child(
            v_flex()
                .max_w(gpui::relative(0.82))
                .gap(px(6.0))
                .items_end()
                .px_3()
                .py_2()
                .rounded(px(14.0))
                .bg(cx.tokens().active)
                .child(Label::new(text).id((id, "text")).selectable(true).line_height(rems(1.45)))
                .children(files::names(files, cx)),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tool: &str, checkpoint: bool) -> ConversationEntry {
        let mut entry = ConversationEntry::assistant("Done.");
        entry.actions = vec![ActionRecord { tool: tool.into(), target: String::new(), ok: true }];
        entry.checkpoint = checkpoint.then(CheckpointId::new);
        entry
    }

    #[test]
    fn only_a_request_of_the_author_is_sent_again() {
        let asked = ConversationEntry::user("Write.");
        let turn = [asked.clone(), answer("write_chapter", true)];
        assert_eq!(last_turn(&turn), Some((&turn[0], &turn[1])));
        assert_eq!(last_turn(&[asked.clone(), answer(CONTINUE_STORY, true)]), None);
        assert_eq!(last_turn(&[asked]), None);
    }

    #[test]
    fn what_changed_the_book_can_be_undone_even_when_interrupted() {
        assert!(undoable(&answer("write_chapter", true)).is_some());
        assert!(undoable(&answer("read_chapter", true)).is_none());
        assert!(undoable(&answer("write_chapter", false)).is_none());
        let mut stopped = answer("load_skill", true);
        stopped.interruption = Some(Interruption::Stopped);
        assert!(undoable(&stopped).is_some());
        assert!(!has_result(&answer("load_skill", false).actions));
        assert!(has_result(&answer(OFFER_DIRECTIONS, false).actions));
    }
}
