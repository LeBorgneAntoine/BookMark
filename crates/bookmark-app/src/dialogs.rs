//! Forms in dialogs, and messages.

use bookmark_core::Error;
use gpui::{App, Entity, ParentElement as _, Render, SharedString, Styled as _, Window, px};
use gpui_component::{
    WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    h_flex,
    notification::Notification,
};

use crate::{i18n::describe, tr};

/// A form that can be shown in a dialog.
pub trait Form: Render {
    /// Saves what was entered. Returns whether the dialog can close.
    fn submit(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) -> bool
    where
        Self: Sized;
}

pub fn open_form<F: Form>(
    form: Entity<F>,
    title: SharedString,
    confirm: SharedString,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_dialog(cx, move |dialog, _, _| {
        let submit = {
            let form = form.clone();
            move |window: &mut Window, cx: &mut App| {
                form.update(cx, |form, cx| form.submit(window, cx))
            }
        };
        let on_enter = submit.clone();
        dialog
            .title(title.clone())
            .w(px(width))
            .overlay_closable(false)
            .on_ok(move |_, window, cx| on_enter(window, cx))
            .child(form.clone())
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel")
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("confirm").primary().label(confirm.clone()).on_click(
                        move |_, window, cx| {
                            if submit(window, cx) {
                                window.close_dialog(cx);
                            }
                        },
                    )),
            )
    });
}

/// Asks before something that removes work.
pub fn confirm_removal(
    title: SharedString,
    description: SharedString,
    confirm: SharedString,
    window: &mut Window,
    cx: &mut App,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let on_confirm = std::rc::Rc::new(on_confirm);
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let on_confirm = on_confirm.clone();
        dialog
            .confirm()
            .title(title.clone())
            .description(description.clone())
            .ok_text(confirm.clone())
            .ok_variant(ButtonVariant::Danger)
            .cancel_text(tr!("common.cancel"))
            .on_ok(move |_, window, cx| {
                on_confirm(window, cx);
                true
            })
    });
}

pub fn report(error: &Error, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(describe(error)), cx);
}

pub fn inform(message: SharedString, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::success(message), cx);
}
