//! The prompt at the bottom of the book.

use bookmark_agent::AUTO_SKILL;
use bookmark_ui::{ActiveTokens as _, IconName, icon_button, landmark, toggle_button};
use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonRounded, ButtonVariants as _},
    h_flex,
    input::Textarea,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use super::BookView;
use crate::{
    files::invitation,
    preferences::settings,
    settings::Page,
    shell::{Destination, navigate},
    tr,
};

/// Room kept for the prompt when it has a single line.
const SPACE: f32 = 6.9;

/// Name of a skill as shown to the author. Skills they added keep their own.
pub fn skill_name(name: &str) -> SharedString {
    let key = format!("skills.{name}");
    let text = rust_i18n::t!(&key);
    if text.ends_with(&key) { name.to_owned().into() } else { text.into_owned().into() }
}

/// The part of a model's identifier worth showing.
pub fn model_name(id: &str) -> SharedString {
    id.rsplit('/').next().unwrap_or(id).to_owned().into()
}

impl BookView {
    pub(super) fn render_prompt(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let running = self.is_answering();
        let placeholder =
            if self.book.auto.on { tr!("auto.placeholder") } else { tr!("prompt.placeholder") };
        if self.placeholder != placeholder {
            self.placeholder = placeholder.clone();
            self.prompt.update(cx, |prompt, cx| prompt.set_placeholder(placeholder, window, cx));
        }
        let auto = self.auto_button(cx);
        let files = self.files.read(cx);
        let has_files = !files.is_empty();
        let ready = !files.is_reading()
            && !self.sends
            && (has_files || !self.prompt.read(cx).value().trim().is_empty());
        let focused = {
            use gpui::Focusable as _;
            self.prompt.focus_handle(cx).is_focused(window)
        };
        let selected = self.stage.read(cx).selected_text().map(|text| {
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            tr!("prompt.about", text = line)
        });
        let view = cx.entity();
        let disabled = settings(cx).ai.disabled_skills.clone();
        let skills: Vec<_> = self
            .skills
            .iter()
            .filter(|skill| skill.name != AUTO_SKILL && !disabled.contains(&skill.name))
            .map(|skill| skill.name.clone())
            .collect();
        let chosen = self.skill.clone();
        let skill_label = chosen.as_deref().map_or_else(|| tr!("prompt.automatic"), skill_name);
        let skill = Button::new("skill")
            .ghost()
            .small()
            .icon(Icon::new(IconName::WandSparkles))
            .label(skill_label)
            .tooltip(tr!("prompt.skill"))
            .disabled(running)
            .dropdown_menu_with_anchor(gpui::Anchor::BottomLeft, move |menu, _, _| {
                let item = |label: SharedString, value: Option<String>| {
                    let view = view.clone();
                    let checked = chosen == value;
                    PopupMenuItem::new(label).checked(checked).on_click(move |_, _, cx| {
                        view.update(cx, |view, cx| {
                            view.skill = value.clone();
                            cx.notify();
                        });
                    })
                };
                skills.iter().fold(
                    menu.item(item(tr!("prompt.automatic"), None)).separator(),
                    |menu, name| menu.item(item(skill_name(name), Some(name.clone()))),
                )
            });
        let attach = icon_button("attach", IconName::Paperclip, tr!("files.attach"))
            .small()
            .on_click(cx.listener(|this, _, _, cx| {
                this.files.update(cx, |files, cx| files.choose(cx));
            }));
        let pasted = self.files.clone();
        let model = Button::new("model")
            .ghost()
            .small()
            .label(model_name(&settings(cx).ai.text_model))
            .tooltip(tr!("prompt.model"))
            .on_click(|_, window, cx| navigate(Destination::Settings(Page::Ai), window, cx));
        let talk = toggle_button(
            icon_button("talk", IconName::MessagesSquare, tr!("talk.title")).small().on_click(
                cx.listener(|this, _, _, cx| {
                    this.talk_open = !this.talk_open;
                    this.talk_follows = true;
                    cx.notify();
                }),
            ),
            self.talk_open,
        );
        let action = if running {
            Button::new("stop")
                .small()
                .rounded(ButtonRounded::Size(px(99.0)))
                .icon(Icon::new(IconName::CircleStop))
                .label(tr!("prompt.stop"))
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
        } else {
            Button::new("send")
                .primary()
                .small()
                .rounded(ButtonRounded::Size(px(99.0)))
                .icon(Icon::new(IconName::ArrowUp))
                .tooltip(tr!("prompt.send"))
                .accessibility_label(tr!("prompt.send"))
                .disabled(!ready)
                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        };
        // The capsule grows over the book rather than pushing it, so pages keep their size.
        let floating =
            v_flex().absolute().bottom_0().left_0().right_0().items_center().px_4().pb_4();
        div().relative().flex_none().w_full().h(rems(SPACE)).child(
            floating.child(
                v_flex()
                    .relative()
                    .w_full()
                    .max_w(px(760.0))
                    .child(self.render_talk(window, cx))
                    .child(landmark(
                        "prompt",
                        v_flex()
                            .relative()
                            .w_full()
                            .rounded(px(18.0))
                            .bg(t.raised)
                            .border_1()
                            .border_color(if focused { t.faint } else { t.line_strong })
                            .shadow_lg()
                            // It may lie over the pages, which would turn under it.
                            .occlude()
                            .px_2()
                            .pt_2()
                            .pb(px(7.0))
                            .gap_1()
                            .when_some(selected, |this, text| {
                                this.child(
                                    h_flex()
                                        .mx_1()
                                        .gap_2()
                                        .pl_2()
                                        .pr_1()
                                        .rounded(px(8.0))
                                        .bg(t.hover)
                                        .text_size(rems(0.86))
                                        .text_color(t.soft)
                                        .child(div().flex_1().min_w_0().truncate().child(text))
                                        .child(
                                            icon_button(
                                                "clear-selection",
                                                IconName::X,
                                                tr!("prompt.clear_selection"),
                                            )
                                            .xsmall()
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.stage.update(cx, |stage, cx| {
                                                        stage.clear_selection(cx);
                                                    });
                                                }),
                                            ),
                                        ),
                                )
                            })
                            .child(self.files.clone())
                            .child(
                                div().id("prompt-text").w_full().child(
                                    Textarea::new(&self.prompt)
                                        .appearance(false)
                                        .bordered(false)
                                        .on_paste(move |clipboard, _, cx| {
                                            pasted.update(cx, |f, cx| f.paste(clipboard, cx))
                                        })
                                        .aria_label(tr!("prompt.label")),
                                ),
                            )
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .child(landmark("files", attach))
                                            .child(skill)
                                            .child(model)
                                            .child(landmark("auto", auto)),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(landmark("talk", talk))
                                            .child(action),
                                    ),
                            )
                            .children(invitation(&self.files, cx)),
                    )),
            ),
        )
    }
}
