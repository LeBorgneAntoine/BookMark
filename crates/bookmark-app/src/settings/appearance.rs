use bookmark_core::settings::{Accent, Theme};
use bookmark_ui::{ActiveTokens as _, Row, Section, Segmented, Swatch};
use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, px,
};
use gpui_component::{h_flex, switch::Switch, v_flex};

use super::SettingsView;
use crate::{
    preferences::{accent, change, settings},
    tr,
};

/// A choice between the values of an enumeration.
pub(super) fn pick<T: Copy + PartialEq + 'static>(
    id: &'static str,
    values: impl IntoIterator<Item = (T, SharedString)>,
    current: T,
    store: impl Fn(T, &mut App) + 'static,
) -> Segmented {
    let (values, names): (Vec<T>, Vec<SharedString>) = values.into_iter().unzip();
    let selected = values.iter().position(|value| *value == current).unwrap_or(0);
    Segmented::new(id, names, selected, move |index, _, cx| store(values[index], cx))
}

pub(super) fn toggle(
    id: &'static str,
    label: SharedString,
    checked: bool,
    store: impl Fn(bool, &mut App) + 'static,
) -> Switch {
    Switch::new(id)
        .checked(checked)
        .accessibility_label(label)
        .on_change(move |checked, _, cx| store(*checked, cx))
}

impl SettingsView {
    pub(super) fn appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = settings(cx).appearance.clone();
        let dark = cx.tokens().dark;
        let themes = [
            (Theme::Graphite, tr!("appearance.graphite")),
            (Theme::Midnight, tr!("appearance.midnight")),
            (Theme::Light, tr!("appearance.light")),
            (Theme::System, tr!("appearance.system")),
        ];
        let accents = [
            (Accent::Neutral, tr!("appearance.neutral")),
            (Accent::Blue, tr!("appearance.blue")),
            (Accent::Green, tr!("appearance.green")),
            (Accent::Amber, tr!("appearance.amber")),
            (Accent::Rose, tr!("appearance.rose")),
            (Accent::Violet, tr!("appearance.violet")),
        ];
        let swatches = accents.into_iter().enumerate().map(|(index, (value, name))| {
            Swatch::new(("accent", index), accent(value).color(dark), name, move |_, _, cx| {
                change(cx, |settings| settings.appearance.accent = value);
            })
            .selected(current.accent == value)
        });
        let scales = [90u32, 100, 110, 125].map(|scale| (scale, format!("{scale} %").into()));
        v_flex()
            .gap_6()
            .child(
                Section::new(tr!("appearance.colors"))
                    .child(Row::new(tr!("appearance.theme")).child(pick(
                        "theme",
                        themes,
                        current.theme,
                        |value, cx| change(cx, |settings| settings.appearance.theme = value),
                    )))
                    .child(
                        Row::new(tr!("appearance.accent"))
                            .child(h_flex().gap(px(2.0)).children(swatches)),
                    ),
            )
            .child(
                Section::new(tr!("appearance.comfort"))
                    .child(Row::new(tr!("appearance.scale")).child(pick(
                        "scale",
                        scales,
                        current.interface_scale,
                        |value, cx| {
                            change(cx, |settings| settings.appearance.interface_scale = value);
                        },
                    )))
                    .child(
                        Row::new(tr!("appearance.reduce_motion"))
                            .hint(tr!("appearance.reduce_motion_hint"))
                            .child(toggle(
                                "reduce-motion",
                                tr!("appearance.reduce_motion"),
                                current.reduce_motion,
                                |value, cx| {
                                    change(cx, |s| s.appearance.reduce_motion = value);
                                },
                            )),
                    ),
            )
            .into_any_element()
    }
}
