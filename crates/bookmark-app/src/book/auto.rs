//! The story that goes on by itself, a few pages ahead of its reader.

use bookmark_agent::{AUTO_SKILL, CONTINUE_STORY, RunRequest};
use bookmark_core::{
    auto::AutoStory,
    conversation::{ActionRecord, ConversationEntry},
};
use bookmark_ui::{ActiveTokens as _, IconName};
use gpui::{
    AnyElement, Context, IntoElement as _, ParentElement as _, Styled as _, Window, div, px, rems,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
};

use super::{BookView, writer::Outcome};
use crate::{
    dialogs::{inform, report},
    i18n::describe_code,
    preferences::settings,
    services::services,
    tr,
};

/// Pages kept written after those on screen. A part fills two or three.
const PAGES_AHEAD: usize = 5;

impl BookView {
    /// Whether the AI is busy with something the author asked for, rather than with the
    /// next pages.
    pub(super) fn is_answering(&self) -> bool {
        self.run.as_ref().is_some_and(|run| !run.ahead)
    }

    pub(super) fn is_writing_ahead(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.ahead)
    }

    /// Lets the story go on by itself, or go on again after a failure.
    pub(super) fn go_auto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stalled = None;
        if self.book.auto.on {
            self.compose(cx);
            return;
        }
        if self.is_editing(cx) {
            self.toggle_editing(window, cx);
        }
        let library = &services(cx).library;
        let started = library.start_auto(&self.book.id).and_then(|checkpoint| {
            if self.book.chapters.is_empty() {
                return Ok(());
            }
            // One line for all that will be written, with the way back.
            let mut reply = ConversationEntry::assistant(tr!("auto.started"));
            reply.checkpoint = Some(checkpoint);
            reply.actions =
                vec![ActionRecord { tool: CONTINUE_STORY.into(), target: String::new(), ok: true }];
            let turn = vec![ConversationEntry::user(tr!("prompt.auto")), reply];
            library.record_turn(&self.book.id, turn)
        });
        if let Err(error) = started {
            report(&error, window, cx);
            return;
        }
        self.book.auto = AutoStory { on: true, ..AutoStory::default() };
        self.book.finished = false;
        self.reply = false;
        // The author who asks for more sees it begin, even if they are still on the first page.
        self.eager = !self.book.chapters.is_empty();
        if self.book.chapters.is_empty() && self.run.is_none() {
            self.begin("", Vec::new(), window, cx);
        }
        self.reload(cx);
    }

    fn stop_auto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = services(cx).library.stop_auto(&self.book.id) {
            report(&error, window, cx);
            return;
        }
        self.book.auto = AutoStory::default();
        self.eager = false;
        self.stalled = None;
        if self.is_writing_ahead() {
            self.stop(cx);
        }
        self.reload(cx);
    }

    fn end_auto(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match services(cx).library.end_auto(&self.book.id) {
            Ok(()) => {
                inform(tr!("auto.ending"), window, cx);
                self.stalled = None;
                self.reload(cx);
            }
            Err(error) => report(&error, window, cx),
        }
    }

    /// Takes what the author typed for something they would like to happen.
    pub(super) fn wish(&mut self, wish: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Err(error) = services(cx).library.wish(&self.book.id, wish) {
            report(&error, window, cx);
            return false;
        }
        inform(tr!("auto.wished"), window, cx);
        self.stalled = None;
        self.eager = true;
        self.reload(cx);
        true
    }

    /// Pages written after those on screen.
    fn pages_ahead(&self, cx: &gpui::App) -> usize {
        let last = self.book.chapters.iter().rposition(|chapter| chapter.word_count > 0);
        last.map_or(0, |last| self.stage.read(cx).pages_after(last))
    }

    /// Has the next part written if the reader gets close to the last page.
    pub(super) fn keep_ahead(&mut self, cx: &mut Context<Self>) {
        let waits = self.run.is_some()
            || self.stalled.is_some()
            || self.sends
            || self.composing
            || self.reloading
            || self.away
            || self.edges.guided
            || self.travelling
            || !self.opened
            || self.manuscript.is_some()
            || self.is_editing(cx);
        if !self.book.auto.on
            || waits
            || self.book.chapters.is_empty()
            || (!self.eager && self.pages_ahead(cx) >= PAGES_AHEAD)
        {
            return;
        }
        // Somebody else is at work on the book: its end brings us back here.
        let Ok(guard) = services(cx).begin_run(&self.book.id) else { return };
        let request = RunRequest {
            book: self.book.id.clone(),
            prompt: String::new(),
            chapter: None,
            selection: None,
            surroundings: None,
            skill: Some(AUTO_SKILL.into()),
            files: Vec::new(),
        };
        let ai = settings(cx).ai.clone();
        self.launch(guard, request, ai, cx);
        self.eager = false;
        if let Some(run) = &mut self.run {
            run.ahead = true;
        }
        // The last answer has been read by now, and would stay over the pages.
        self.reply = false;
        cx.notify();
    }

    /// The next part is written, or could not be.
    pub(super) fn finish_ahead(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        self.stage.update(cx, |stage, cx| stage.set_locked(false, cx));
        // Trying again and again would cost the author money. When it is cancelled, somebody
        // wants to do something else, and will let it go on.
        if matches!(outcome, Outcome::Failed(_)) {
            self.stalled = Some(outcome);
            self.show_prompt(cx);
        }
        if let Some(checkpoint) = self.undoing.take()
            && let Err(error) = services(cx).library.restore(&self.book.id, &checkpoint)
        {
            self.stalled = Some(Outcome::Failed(error.code().into()));
            self.show_prompt(cx);
        }
        self.reload(cx);
    }

    /// A reader who has not reached the text yet is taken to its first page. After that they
    /// turn the pages themselves.
    pub(super) fn follow_beginning(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.run.as_ref().and_then(|run| run.progress.draft.as_ref()) else {
            return;
        };
        let stage = self.stage.read(cx);
        let layout = stage.layout();
        if let Some(first) = layout.first_page(0)
            && layout.index_of(&draft.chapter) == Some(0)
            && stage.is_before_text()
        {
            self.stage.update(cx, |stage, cx| stage.go_to_page(first, cx));
        }
    }

    pub(super) fn auto_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let button = Button::new("auto").ghost().small().icon(Icon::new(IconName::Infinity));
        if !self.book.auto.on {
            return button
                .label(tr!("auto.title"))
                .tooltip(tr!("auto.hint"))
                .disabled(self.is_answering())
                .on_click(cx.listener(|this, _, window, cx| this.go_auto(window, cx)))
                .into_any_element();
        }
        let label = match (&self.stalled, self.pages_ahead(cx)) {
            (Some(_), _) => tr!("auto.paused"),
            (None, 0) => tr!("auto.writing"),
            (None, 1) => tr!("auto.one_ahead"),
            (None, pages) => tr!("auto.ahead", count = pages),
        };
        let view = cx.entity();
        let ending = self.book.auto.ending.is_some();
        let menu = button.label(label).tooltip(tr!("auto.title")).dropdown_menu_with_anchor(
            gpui::Anchor::BottomLeft,
            move |menu, _, _| {
                let item = |label, action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                    let view = view.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        view.update(cx, |view, cx| action(view, window, cx));
                    })
                };
                menu.item(item(tr!("auto.end"), Self::end_auto).checked(ending).disabled(ending))
                    .item(item(tr!("auto.stop"), Self::stop_auto))
            },
        );
        // Lit, like the other buttons that are on.
        div().rounded(px(8.0)).bg(cx.tokens().active).child(menu).into_any_element()
    }

    /// Why the story does not go on, and how to let it.
    pub(super) fn stalled_line(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let stalled = self.stalled.as_ref().filter(|_| self.book.auto.on)?;
        let text = match stalled {
            Outcome::Failed(code) => describe_code(code),
            _ => tr!("auto.interrupted"),
        };
        Some(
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
                        .child(text),
                )
                .child(
                    Button::new("resume")
                        .xsmall()
                        .icon(Icon::new(IconName::Infinity))
                        .label(tr!("auto.resume"))
                        .on_click(cx.listener(|this, _, window, cx| this.go_auto(window, cx))),
                ),
        )
    }
}
