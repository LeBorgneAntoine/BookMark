use std::sync::Arc;

use bookmark_core::{Error, ai::ModelInfo};
use bookmark_ui::{
    ActiveTokens as _, Choice, ChoiceEvent, ChoiceState, Dropdown, IconName, Row, Section,
    Segmented, choose,
};
use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, Textarea},
    slider::Slider,
    spinner::Spinner,
    v_flex,
};

use super::{KeyState, Models, SettingsView, appearance::pick};
use crate::{
    dialogs::{inform, report},
    i18n::{describe, dollars},
    preferences::{change, settings},
    services::services,
    tr,
};

/// Where OpenRouter lets people create a key.
const KEYS_PAGE: &str = "https://openrouter.ai/settings/keys";

pub(super) fn model_choices(
    models: &[ModelInfo],
    current: &str,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Entity<ChoiceState> {
    let choices = models
        .iter()
        .map(|model| Choice::new(model.id.clone(), format!("{} — {}", model.name, model.id)))
        .collect();
    choose(choices, current, true, window, cx)
}

/// What a model costs, as far as it is known.
fn price(models: &Models, id: &str) -> SharedString {
    match models {
        Models::Loading => tr!("ai.loading_models"),
        Models::Failed => tr!("ai.no_models"),
        Models::Ready(models) => {
            let Some(model) = models.iter().find(|model| model.id == id) else {
                return tr!("ai.unknown_model");
            };
            match (model.input_price, model.output_price) {
                (Some(input), Some(output)) => {
                    tr!("ai.price", input = dollars(input), output = dollars(output))
                }
                _ => tr!("ai.variable_price"),
            }
        }
    }
}

impl SettingsView {
    pub(super) fn watch_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.subscribe_in(&self.text_model, window, |_, _, event: &ChoiceEvent, _, cx| {
            if let ChoiceEvent::Confirm(Some(id)) = event {
                let id = id.to_string();
                change(cx, |settings| settings.ai.text_model = id);
            }
        });
        let image =
            cx.subscribe_in(&self.image_model, window, |_, _, event: &ChoiceEvent, _, cx| {
                if let ChoiceEvent::Confirm(Some(id)) = event {
                    let id = id.to_string();
                    change(cx, |settings| settings.ai.image_model = id);
                }
            });
        self._subscriptions.extend([text, image]);
    }

    /// Asks OpenRouter which models exist. No key is needed.
    pub(super) fn load_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text_models = Models::Loading;
        self.image_models = Models::Loading;
        let services = services(cx);
        let router = services.openrouter.clone();
        let models = services
            .spawn(async move { tokio::join!(router.text_models(), router.image_models()) });
        cx.spawn_in(window, async move |this, cx| {
            let Ok((text, image)) = models.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let current = settings(cx).ai.clone();
                match text {
                    Ok(models) => {
                        this.text_model = model_choices(&models, &current.text_model, window, cx);
                        this.text_models = Models::Ready(Arc::new(models));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "text models could not be listed");
                        this.text_models = Models::Failed;
                    }
                }
                match image {
                    Ok(models) => {
                        this.image_model = model_choices(&models, &current.image_model, window, cx);
                        this.image_models = Models::Ready(Arc::new(models));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "image models could not be listed");
                        this.image_models = Models::Failed;
                    }
                }
                this.watch_models(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Checks the saved key, if there is one.
    pub(super) fn check_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let services = services(cx);
        let worker = services.clone();
        self.key_state = KeyState::Checking;
        let check = services.spawn(async move {
            match worker.secrets.api_key()? {
                Some(key) => worker.openrouter.check_key(&key).await.map(Some),
                None => Ok(None),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = check.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.key_state = match result {
                    Ok(Some(info)) => KeyState::Valid(info),
                    Ok(None) => KeyState::Missing,
                    Err(error) => KeyState::Problem(error),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Keeps the key in the Windows credential manager, once OpenRouter accepted it.
    pub(super) fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key.read(cx).value().trim().to_owned();
        if key.is_empty() || matches!(self.key_state, KeyState::Checking) {
            return;
        }
        let services = services(cx);
        let worker = services.clone();
        self.key_state = KeyState::Checking;
        cx.notify();
        let saved = services.spawn(async move {
            let info = worker.openrouter.check_key(&key).await?;
            worker.secrets.set_api_key(&key)?;
            Ok::<_, Error>(info)
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = saved.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(info) => {
                        this.key_state = KeyState::Valid(info);
                        this.key.update(cx, |key, cx| key.set_value("", window, cx));
                        inform(tr!("ai.key_saved"), window, cx);
                    }
                    Err(error) => {
                        report(&error, window, cx);
                        // The key saved before, if any, is still there.
                        this.check_key(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn forget_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match services(cx).secrets.delete_api_key() {
            Ok(()) => self.key_state = KeyState::Missing,
            Err(error) => report(&error, window, cx),
        }
        cx.notify();
    }

    fn key_status(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.tokens();
        let text = |text: SharedString| div().text_size(rems(0.9)).text_color(t.soft).child(text);
        let forget = || {
            Button::new("forget-key")
                .small()
                .ghost()
                .label(tr!("ai.forget_key"))
                .on_click(cx.listener(|this, _, window, cx| this.forget_key(window, cx)))
        };
        let row = h_flex().gap_2().min_h(px(28.0));
        match &self.key_state {
            KeyState::Unknown | KeyState::Checking => {
                row.child(Spinner::new().small()).child(text(tr!("ai.checking")))
            }
            KeyState::Missing => row.child(text(tr!("ai.no_key"))),
            KeyState::Valid(info) => {
                let left = match info.limit_remaining {
                    Some(left) => {
                        tr!("ai.key_left", used = dollars(info.usage), left = dollars(left))
                    }
                    None => tr!("ai.key_used", used = dollars(info.usage)),
                };
                row.child(Icon::new(IconName::Check).small())
                    .child(text(left))
                    .child(div().flex_1())
                    .child(forget())
            }
            KeyState::Problem(error) => row
                .child(Icon::new(IconName::X).small().text_color(t.danger))
                .child(text(describe(error)))
                .child(div().flex_1())
                .child(
                    Button::new("check-key")
                        .small()
                        .ghost()
                        .label(tr!("common.retry"))
                        .on_click(cx.listener(|this, _, window, cx| this.check_key(window, cx))),
                )
                .child(forget()),
        }
        .into_any_element()
    }

    pub(super) fn ai(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = settings(cx).ai.clone();
        let typed = !self.key.read(cx).value().trim().is_empty();
        let checking = matches!(self.key_state, KeyState::Checking);
        let account = Section::new(tr!("ai.account")).child(
            Row::new(tr!("ai.key")).hint(tr!("ai.key_hint")).stacked().child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&self.key).mask_toggle()))
                            .child(
                                Button::new("save-key")
                                    .primary()
                                    .label(tr!("common.save"))
                                    .disabled(!typed || checking)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.save_key(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("get-key")
                                    .icon(Icon::new(IconName::ExternalLink))
                                    .label(tr!("ai.get_key"))
                                    .on_click(|_, _, cx| cx.open_url(KEYS_PAGE)),
                            ),
                    )
                    .child(self.key_status(cx)),
            ),
        );
        let failed = matches!(self.text_models, Models::Failed)
            || matches!(self.image_models, Models::Failed);
        let models = Section::new(tr!("ai.models"))
            .child(
                Row::new(tr!("ai.text_model"))
                    .hint(price(&self.text_models, &current.text_model))
                    .stacked()
                    .child(Dropdown::new(&self.text_model, tr!("ai.text_model"))),
            )
            .child(
                Row::new(tr!("ai.image_model"))
                    .hint(price(&self.image_models, &current.image_model))
                    .stacked()
                    .child(Dropdown::new(&self.image_model, tr!("ai.image_model"))),
            )
            .when(failed, |this| {
                this.child(
                    h_flex().justify_end().child(
                        Button::new("reload-models")
                            .small()
                            .icon(Icon::new(IconName::RefreshCw))
                            .label(tr!("common.retry"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.load_models(window, cx);
                                cx.notify();
                            })),
                    ),
                )
            });
        let automatic = current.temperature.is_none();
        let slider = self.temperature.clone();
        let lengths = [
            (8_000u32, tr!("ai.short")),
            (16_000, tr!("ai.medium")),
            (32_000, tr!("ai.long")),
            (64_000, tr!("ai.very_long")),
        ];
        let steps = [12u32, 24, 40, 60].map(|steps| (steps, steps.to_string().into()));
        let memory = [0u32, 6, 12, 24, 60].map(|count| (count, count.to_string().into()));
        let writing = Section::new(tr!("ai.writing"))
            .child(
                Row::new(tr!("ai.creativity"))
                    .hint(tr!("ai.creativity_hint"))
                    .when(!automatic, |this| {
                        this.child(div().w(px(130.0)).child(Slider::new(&self.temperature))).child(
                            div()
                                .w(px(26.0))
                                .child(format!("{:.1}", current.temperature.unwrap_or(1.0))),
                        )
                    })
                    .child(Segmented::new(
                        "creativity",
                        [tr!("ai.automatic"), tr!("ai.custom")],
                        usize::from(!automatic),
                        move |index, _, cx| {
                            let value = slider.read(cx).value().start();
                            change(cx, |settings| {
                                settings.ai.temperature = (index == 1).then_some(value);
                            });
                        },
                    )),
            )
            .child(Row::new(tr!("ai.length")).hint(tr!("ai.length_hint")).child(pick(
                "length",
                lengths,
                current.max_output_tokens,
                |value, cx| change(cx, |settings| settings.ai.max_output_tokens = value),
            )))
            .child(Row::new(tr!("ai.steps")).hint(tr!("ai.steps_hint")).child(pick(
                "steps",
                steps,
                current.max_steps,
                |value, cx| change(cx, |settings| settings.ai.max_steps = value),
            )))
            .child(Row::new(tr!("ai.memory")).hint(tr!("ai.memory_hint")).child(pick(
                "memory",
                memory,
                current.history_length,
                |value, cx| change(cx, |settings| settings.ai.history_length = value),
            )));
        let guidance = Section::new(tr!("ai.guidance"))
            .child(
                Row::new(tr!("ai.instructions")).stacked().child(Textarea::new(&self.instructions)),
            )
            .child(
                Row::new(tr!("ai.image_style")).stacked().child(Textarea::new(&self.image_style)),
            );
        v_flex()
            .gap_6()
            .child(account)
            .child(models)
            .child(writing)
            .child(guidance)
            .into_any_element()
    }
}
