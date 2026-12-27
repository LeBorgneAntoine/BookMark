//! The panel of what agents remember about the story.

use bookmark_core::{
    context::{ContextEntry, ContextKind},
    id::ContextId,
};
use bookmark_ui::{ActiveTokens as _, IconName, caption, empty_state, icon_button};
use gpui::{
    AppContext as _, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
    rems,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _,
    button::Button,
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use super::{
    BookView,
    forms::{ContextForm, Saved, kind_icon, kind_name},
    portraits::face,
};
use crate::{
    dialogs::{confirm_removal, open_form, report},
    services::services,
    tr,
};

impl BookView {
    pub(super) fn render_context(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let running = self.is_running();
        let view = cx.entity();
        let add = icon_button("add-context", IconName::Plus, tr!("context.add"))
            .small()
            .disabled(running)
            .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |menu, _, _| {
                ContextKind::ALL.into_iter().fold(menu, |menu, kind| {
                    let view = view.clone();
                    menu.item(
                        PopupMenuItem::new(kind_name(kind, false))
                            .icon(Icon::new(kind_icon(kind)))
                            .on_click(move |_, window, cx| {
                                view.update(cx, |view, cx| {
                                    view.edit_context(kind, None, window, cx)
                                });
                            }),
                    )
                })
            });
        let hidden = !self.context_revealed && !self.context.is_empty();
        let mut groups = Vec::new();
        for kind in ContextKind::ALL {
            let mut entries: Vec<_> =
                self.context.iter().filter(|entry| entry.data.kind == kind).collect();
            if entries.is_empty() {
                continue;
            }
            entries.sort_by_key(|entry| (!entry.data.pinned, entry.data.name.to_lowercase()));
            let rows: Vec<_> = entries
                .into_iter()
                .map(|entry| self.context_row(entry, running, window, cx))
                .collect();
            groups.push(
                v_flex()
                    .gap(px(2.0))
                    .child(caption(kind_name(kind, true), cx).px_2().pt_3().pb_1())
                    .children(rows),
            );
        }
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .h(px(44.0))
                    .px_3()
                    .flex_none()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(tr!("context.title")))
                    .when(!hidden, |this| this.child(add)),
            )
            .map(|this| {
                if hidden {
                    this.child(self.spoiler_warning(cx))
                } else if groups.is_empty() {
                    this.child(div().pt(px(70.0)).child(empty_state(
                        IconName::Brain,
                        tr!("context.empty"),
                        tr!("context.empty_hint"),
                        cx,
                    )))
                } else {
                    this.child(
                        v_flex()
                            .id("context-entries")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px_2()
                            .pb_4()
                            .children(groups),
                    )
                }
            })
            .text_color(t.text)
    }

    /// Stands in for the entries until the author asks for them.
    fn spoiler_warning(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        v_flex()
            .pt(px(70.0))
            .items_center()
            .gap_4()
            .child(empty_state(
                IconName::EyeOff,
                tr!("context.spoilers"),
                tr!("context.spoilers_hint"),
                cx,
            ))
            .child(
                Button::new("reveal-context")
                    .small()
                    .icon(Icon::new(IconName::Eye))
                    .label(tr!("context.reveal"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.context_revealed = true;
                        cx.notify();
                    })),
            )
    }

    fn context_row(
        &self,
        entry: &ContextEntry,
        running: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let key = entry.id.to_string();
        let id = entry.id.clone();
        let removed = entry.id.clone();
        let kind = entry.data.kind;
        let group = format!("context-{key}");
        let picture = match kind {
            ContextKind::Character => {
                let name = &entry.data.name;
                face(&self.portraits, Some(&entry.id), name, px(38.0), window, cx)
            }
            _ => div().child(Icon::new(kind_icon(kind)).small().text_color(t.soft).mt(px(2.0))),
        };
        h_flex()
            .id(gpui::SharedString::from(format!("entry-{key}")))
            .role(gpui::Role::Button)
            .aria_label(entry.data.name.clone())
            .tab_index(0)
            .group(group.clone())
            .w_full()
            .items_start()
            .gap_2()
            .p_2()
            .rounded(px(8.0))
            .cursor_pointer()
            .hover(|this| this.bg(t.hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.edit_context(kind, Some(&id), window, cx);
            }))
            .child(picture)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(div().truncate().child(entry.data.name.clone()))
                            .when(entry.data.pinned, |this| {
                                this.child(Icon::new(IconName::Pin).xsmall().text_color(t.accent))
                            }),
                    )
                    .when(!entry.data.summary.is_empty(), |this| {
                        this.child(
                            div()
                                .text_size(rems(0.86))
                                .text_color(t.soft)
                                .line_clamp(2)
                                .child(entry.data.summary.clone()),
                        )
                    }),
            )
            .child(
                div().invisible().group_hover(group, |this| this.visible()).child(
                    icon_button(
                        gpui::SharedString::from(format!("remove-{key}")),
                        IconName::Trash,
                        tr!("common.delete"),
                    )
                    .xsmall()
                    .disabled(running)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.delete_context(removed.clone(), window, cx);
                    })),
                ),
            )
    }

    fn edit_context(
        &mut self,
        kind: ContextKind,
        id: Option<&ContextId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry = id.and_then(|id| self.context.iter().find(|entry| entry.id == *id)).cloned();
        let all = self.context.clone();
        let book = self.book.id.clone();
        let portraits = self.portraits.clone();
        let form =
            cx.new(|cx| ContextForm::new(book, kind, entry.as_ref(), &all, portraits, window, cx));
        self.form = vec![cx.subscribe(&form, |this, form, saved: &Saved<ContextId>, cx| {
            if let Some(wanted) = form.read(cx).wants_portrait() {
                this.portraits
                    .update(cx, |portraits, cx| portraits.introduce(&saved.0, wanted, cx));
            }
            this.reload(cx);
        })];
        let (title, confirm) = match entry {
            Some(entry) => (entry.data.name.into(), tr!("common.save")),
            None => (tr!("context.add"), tr!("common.add")),
        };
        open_form(form, title, confirm, 600.0, window, cx);
    }

    fn delete_context(&mut self, id: ContextId, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .context
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.data.name.clone())
            .unwrap_or_default();
        let view = cx.entity();
        confirm_removal(
            tr!("context.delete_title", name = name),
            tr!("context.delete_text"),
            tr!("common.delete"),
            window,
            cx,
            move |window, cx| {
                view.update(cx, |this, cx| {
                    match services(cx).library.delete_context(&this.book.id, &id) {
                        Ok(()) => this.reload(cx),
                        Err(error) => report(&error, window, cx),
                    }
                });
            },
        );
    }
}
