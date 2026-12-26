//! Preferences. Each page is a function of its own file; this one holds what they share.

mod about;
mod ai;
mod appearance;
mod general;
mod prices;
mod reading;
mod skills;
mod spending;

use std::sync::Arc;

use bookmark_core::{
    Error,
    ai::{ApiKeyInfo, Credits, ModelInfo},
    settings::Settings,
};
use bookmark_ui::{ActiveTokens as _, ChoiceEvent, ChoiceState, IconName};
use gpui::{
    AnyElement, AppContext as _, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, RenderImage, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Icon, Sizable as _, h_flex,
    input::{InputEvent, InputState, TextareaState},
    slider::{SliderEvent, SliderState},
    v_flex,
};

use crate::{
    preferences::{Preferences, change, settings},
    tr,
    updates::updates,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    General,
    Appearance,
    Reading,
    Ai,
    Spending,
    Skills,
    About,
}

impl Page {
    const ALL: [Self; 7] = [
        Self::General,
        Self::Appearance,
        Self::Reading,
        Self::Ai,
        Self::Spending,
        Self::Skills,
        Self::About,
    ];

    fn title(self) -> SharedString {
        match self {
            Self::General => tr!("settings.general"),
            Self::Appearance => tr!("settings.appearance"),
            Self::Reading => tr!("settings.reading"),
            Self::Ai => tr!("settings.ai"),
            Self::Spending => tr!("settings.spending"),
            Self::Skills => tr!("settings.skills"),
            Self::About => tr!("settings.about"),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::General => IconName::Settings,
            Self::Appearance => IconName::Palette,
            Self::Reading => IconName::BookOpenText,
            Self::Ai => IconName::Sparkles,
            Self::Spending => IconName::Coins,
            Self::Skills => IconName::WandSparkles,
            Self::About => IconName::Download,
        }
    }
}

/// What is known of the OpenRouter key. The key itself is never kept here.
enum KeyState {
    Unknown,
    Missing,
    Checking,
    Valid(ApiKeyInfo),
    /// Saved, but OpenRouter did not accept it or did not answer.
    Problem(Error),
}

enum Models {
    Loading,
    Ready(Arc<Vec<ModelInfo>>),
    Failed,
}

impl From<bookmark_core::Result<Vec<ModelInfo>>> for Models {
    fn from(answer: bookmark_core::Result<Vec<ModelInfo>>) -> Self {
        match answer {
            Ok(models) => Self::Ready(Arc::new(models)),
            Err(error) => {
                tracing::warn!(%error, "models could not be listed");
                Self::Failed
            }
        }
    }
}

pub struct SettingsView {
    focus: FocusHandle,
    page: Page,

    author: Entity<InputState>,
    font: Entity<ChoiceState>,
    preview: Option<Arc<RenderImage>>,
    previewing: bool,
    preview_again: bool,

    key: Entity<InputState>,
    key_state: KeyState,
    /// What is left on the account, when OpenRouter says.
    credits: Option<Credits>,
    spent: Option<spending::Spent>,
    text_models: Models,
    image_models: Models,
    text_model: Entity<ChoiceState>,
    reader_model: Entity<ChoiceState>,
    image_model: Entity<ChoiceState>,
    temperature: Entity<SliderState>,
    instructions: Entity<TextareaState>,
    image_style: Entity<TextareaState>,

    skills: bookmark_agent::SkillRegistry,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    pub fn new(page: Page, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let current = settings(cx).clone();
        let author = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("form.author_hint"))
                .default_value(current.general.author_name.clone())
        });
        let key = cx.new(|cx| InputState::new(window, cx).placeholder("sk-or-…").masked(true));
        let temperature = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(2.0)
                .step(0.1)
                .default_value(current.ai.temperature.unwrap_or(1.0))
        });
        let area = |text: &str, hint: SharedString, window: &mut Window, cx: &mut Context<Self>| {
            let text = SharedString::from(text.to_owned());
            cx.new(|cx| {
                TextareaState::new(window, cx).auto_grow(3, 8).placeholder(hint).default_value(text)
            })
        };
        let instructions = area(&current.ai.instructions, tr!("ai.instructions_hint"), window, cx);
        let image_style = area(&current.ai.image_style, tr!("ai.image_style_hint"), window, cx);
        let font = reading::font_choices(&current.book.font, window, cx);
        let text_model = ai::model_choices(&[], &current.ai.text_model, window, cx);
        let reader_model = ai::reader_choices(&[], &current.ai.reader_model, window, cx);
        let image_model = ai::model_choices(&[], &current.ai.image_model, window, cx);

        let mut subscriptions = vec![
            cx.observe_global_in::<Preferences>(window, |this, window, cx| {
                let author = this.author.clone();
                author.update(cx, |author, cx| {
                    author.set_placeholder(tr!("form.author_hint"), window, cx);
                });
                this.draw_preview(cx);
                cx.notify();
            }),
            cx.observe(&updates(cx), |_, _, cx| cx.notify()),
            cx.subscribe(&author, |_, author, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let name = author.read(cx).value().to_string();
                    change(cx, |settings| settings.general.author_name = name);
                }
            }),
            cx.subscribe_in(&key, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.save_key(window, cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            }),
            cx.subscribe(&temperature, |_, _, event: &SliderEvent, cx| {
                if let SliderEvent::Change(value) = event {
                    let value = value.start();
                    change(cx, |settings| settings.ai.temperature = Some(value));
                }
            }),
            cx.subscribe(&font, |_, _, event: &ChoiceEvent, cx| {
                let ChoiceEvent::Confirm(Some(value)) = event else { return };
                let value = value.to_string();
                change(cx, |settings| settings.book.font = value);
            }),
        ];
        type Store = fn(&mut Settings, String);
        let texts: [(&Entity<TextareaState>, Store); 2] = [
            (&instructions, |settings, text| settings.ai.instructions = text),
            (&image_style, |settings, text| settings.ai.image_style = text),
        ];
        for (input, store) in texts {
            subscriptions.push(cx.subscribe(input, move |_, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = input.read(cx).value().to_string();
                    change(cx, |settings| store(settings, text));
                }
            }));
        }
        let mut view = Self {
            focus: cx.focus_handle(),
            page,
            author,
            font,
            preview: None,
            previewing: false,
            preview_again: false,
            key,
            key_state: KeyState::Unknown,
            credits: None,
            spent: None,
            text_models: Models::Loading,
            image_models: Models::Loading,
            text_model,
            reader_model,
            image_model,
            temperature,
            instructions,
            image_style,
            skills: crate::services::services(cx).skills(),
            _subscriptions: subscriptions,
        };
        view.load_models(window, cx);
        view.check_key(window, cx);
        view.load_spending(cx);
        view.draw_preview(cx);
        cx.on_release(|this, cx| {
            if let Some(image) = this.preview.take() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        view
    }

    pub fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        if page == Page::Spending {
            // A run may have gone on since.
            self.load_spending(cx);
        }
        cx.notify();
    }

    fn navigation(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let t = cx.tokens();
        v_flex().w(px(220.0)).flex_none().h_full().px_3().pt_4().gap(px(2.0)).children(
            Page::ALL.map(|page| {
                let active = page == self.page;
                h_flex()
                    .id(("page", page as usize))
                    .role(gpui::Role::Tab)
                    .aria_label(page.title())
                    .aria_selected(active)
                    .tab_index(0)
                    .gap_3()
                    .px_3()
                    .py(px(8.0))
                    .rounded(px(9.0))
                    .cursor_pointer()
                    .text_color(if active { t.text } else { t.soft })
                    .when(active, |this| this.bg(t.active))
                    .hover(|this| this.bg(t.hover).text_color(t.text))
                    .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
                    .child(Icon::new(page.icon()).small())
                    .child(page.title())
            }),
        )
    }
}

impl Focusable for SettingsView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content: AnyElement = match self.page {
            Page::General => self.general(cx),
            Page::Appearance => self.appearance(cx),
            Page::Reading => self.reading(window, cx),
            Page::Ai => self.ai(cx),
            Page::Spending => self.spending(window, cx),
            Page::Skills => self.skills(cx),
            Page::About => self.about(cx),
        };
        h_flex()
            .key_context("Settings")
            .track_focus(&self.focus)
            .size_full()
            .items_start()
            .child(self.navigation(cx))
            .child(
                div()
                    .id(("settings-page", self.page as usize))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .mx_auto()
                            .max_w(px(760.0))
                            .px_8()
                            .pt_4()
                            .pb(px(60.0))
                            .gap_6()
                            .child(
                                div()
                                    .text_size(rems(1.7))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.page.title()),
                            )
                            .child(content),
                    ),
            )
    }
}
