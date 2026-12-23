use bookmark_ui::{Row, Section, Segmented};
use gpui::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div, px};
use gpui_component::{input::Input, v_flex};

use super::SettingsView;
use crate::{
    i18n::LANGUAGES,
    preferences::{change, settings},
    tr,
};

impl SettingsView {
    pub(super) fn general(&self, cx: &mut Context<Self>) -> AnyElement {
        let language = settings(cx).general.language.clone();
        let tags: Vec<&str> =
            std::iter::once("system").chain(LANGUAGES.iter().map(|(tag, _)| *tag)).collect();
        let names = std::iter::once(tr!("general.system"))
            .chain(LANGUAGES.iter().map(|(_, name)| (*name).into()));
        let selected = tags.iter().position(|tag| *tag == language).unwrap_or(0);
        v_flex()
            .gap_6()
            .child(Section::new(tr!("general.interface")).child(
                Row::new(tr!("general.language")).hint(tr!("general.language_hint")).child(
                    Segmented::new("language", names, selected, move |index, _, cx| {
                        let tag = tags[index].to_owned();
                        change(cx, |settings| settings.general.language = tag);
                    }),
                ),
            ))
            .child(
                Section::new(tr!("general.author")).child(
                    Row::new(tr!("general.author_name"))
                        .hint(tr!("general.author_name_hint"))
                        .child(div().w(px(240.0)).child(Input::new(&self.author))),
                ),
            )
            .into_any_element()
    }
}
