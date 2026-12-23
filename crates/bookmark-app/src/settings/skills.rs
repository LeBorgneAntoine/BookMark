use bookmark_ui::{ActiveTokens as _, IconName, Row, Section};
use gpui::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div};
use gpui_component::{Icon, button::Button, h_flex, switch::Switch, v_flex};

use super::SettingsView;
use crate::{
    book::prompt::skill_name,
    preferences::{change, settings},
    services::services,
    tr,
};

impl SettingsView {
    pub(super) fn skills(&self, cx: &mut Context<Self>) -> AnyElement {
        let soft = cx.tokens().soft;
        let disabled = settings(cx).ai.disabled_skills.clone();
        let infos = self.skills.infos();
        let group = |title, built_in: bool| {
            let rows: Vec<_> = infos
                .iter()
                .enumerate()
                .filter(|(_, skill)| skill.built_in == built_in)
                .map(|(index, skill)| {
                    let name = skill.name.clone();
                    // Skills are written in English for the models, and shown in the
                    // author's language when they come with the application.
                    let key = format!("skills.about.{name}");
                    let text = rust_i18n::t!(&key);
                    let about = if text.ends_with(&key) {
                        skill.description.clone()
                    } else {
                        text.into_owned()
                    };
                    Row::new(skill_name(&name)).hint(about).child(
                        Switch::new(("skill", index))
                            .checked(!disabled.contains(&name))
                            .accessibility_label(skill_name(&name))
                            .on_change(move |enabled, _, cx| {
                                let (name, enabled) = (name.clone(), *enabled);
                                change(cx, |settings| {
                                    settings.ai.disabled_skills.retain(|other| *other != name);
                                    if !enabled {
                                        settings.ai.disabled_skills.push(name);
                                    }
                                });
                            }),
                    )
                })
                .collect();
            (!rows.is_empty()).then(|| Section::new(title).children(rows))
        };
        v_flex()
            .gap_6()
            .child(div().text_color(soft).child(tr!("skill_page.about")))
            .children(group(tr!("skill_page.built_in"), true))
            .children(group(tr!("skill_page.yours"), false))
            .children((!self.skills.unreadable().is_empty()).then(|| {
                Section::new(tr!("skill_page.unreadable")).children(
                    self.skills.unreadable().iter().map(|folder| {
                        Row::new(folder.clone()).hint(tr!("skill_page.unreadable_hint"))
                    }),
                )
            }))
            .child(
                Section::new(tr!("skill_page.add")).child(
                    Row::new(tr!("skill_page.folder")).hint(tr!("skill_page.folder_hint")).child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("reload-skills")
                                    .icon(Icon::new(IconName::RefreshCw))
                                    .label(tr!("skill_page.reload"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.skills = services(cx).skills();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("open-skills")
                                    .icon(Icon::new(IconName::FolderOpen))
                                    .label(tr!("skill_page.open"))
                                    .on_click(|_, _, cx| {
                                        cx.open_with_system(&services(cx).paths.skills);
                                    }),
                            ),
                    ),
                ),
            )
            .into_any_element()
    }
}
