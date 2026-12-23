//! The panel listing chapters.

use bookmark_core::id::ChapterId;
use bookmark_ui::{ActiveTokens as _, IconName, empty_state, icon_button};
use gpui::{
    Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
    rems,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _, h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use super::BookView;
use crate::{
    dialogs::{confirm_removal, inform, report},
    i18n::number,
    services::services,
    tr,
};

impl BookView {
    pub(super) fn render_contents(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let current = self.current_chapter(cx);
        let running = self.is_running();
        let count = self.book.chapters.len();
        let words: u32 = self.book.chapters.iter().map(|chapter| chapter.word_count).sum();
        let view = cx.entity();
        let rows = self.book.chapters.iter().enumerate().map(|(index, chapter)| {
            let active = current == Some(index);
            let group = format!("chapter-{index}");
            let id = chapter.id.clone();
            let title = chapter.title.clone();
            let view = view.clone();
            let menu = icon_button(("chapter-menu", index), IconName::Ellipsis, tr!("common.more"))
                .xsmall()
                .disabled(running)
                .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |menu, _, _| {
                    let item = |label,
                                icon: IconName,
                                action: fn(
                        &mut Self,
                        &ChapterId,
                        usize,
                        &mut Window,
                        &mut Context<Self>,
                    )| {
                        let (view, id) = (view.clone(), id.clone());
                        PopupMenuItem::new(label).icon(Icon::new(icon)).on_click(
                            move |_, window, cx| {
                                view.update(cx, |view, cx| action(view, &id, index, window, cx));
                            },
                        )
                    };
                    menu.item(item(
                        tr!("contents.edit"),
                        IconName::Pencil,
                        |this, id, _, window, cx| {
                            let chapter = this.book.chapter(id).cloned();
                            if let Ok(chapter) = chapter {
                                this.edit_chapter(Some(&chapter), window, cx);
                            }
                        },
                    ))
                    .item(
                        item(
                            tr!("contents.up"),
                            IconName::ArrowUp,
                            |this, id, index, window, cx| {
                                this.move_chapter(id, index.saturating_sub(1), window, cx);
                            },
                        )
                        .disabled(index == 0),
                    )
                    .item(
                        item(
                            tr!("contents.down"),
                            IconName::ArrowDown,
                            |this, id, index, window, cx| {
                                this.move_chapter(id, index + 1, window, cx);
                            },
                        )
                        .disabled(index + 1 == count),
                    )
                    .separator()
                    .item(item(
                        tr!("common.delete"),
                        IconName::Trash,
                        |this, id, _, window, cx| {
                            this.delete_chapter(id.clone(), window, cx);
                        },
                    ))
                });
            h_flex()
                .id(("chapter", index))
                .role(gpui::Role::Button)
                .aria_label(title.clone())
                .tab_index(0)
                .group(group.clone())
                .w_full()
                .gap_2()
                .px_2()
                .py(px(7.0))
                .rounded(px(8.0))
                .cursor_pointer()
                .when(active, |this| this.bg(t.active))
                .hover(|this| this.bg(t.hover))
                .on_click(cx.listener(move |this, _, _, cx| this.go_to_chapter(index, cx)))
                .child(
                    div()
                        .w(px(20.0))
                        .flex_none()
                        .text_right()
                        .text_size(rems(0.86))
                        .text_color(t.faint)
                        .child((index + 1).to_string()),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .when(active, |this| this.font_weight(FontWeight::MEDIUM))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(rems(0.8))
                                .text_color(t.faint)
                                .child(tr!("contents.words", count = number(chapter.word_count))),
                        ),
                )
                .child(div().invisible().group_hover(group, |this| this.visible()).child(menu))
        });
        let rows: Vec<_> = rows.collect();
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .h(px(44.0))
                    .px_3()
                    .flex_none()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(tr!("contents.title")))
                    .child(
                        icon_button("add-chapter", IconName::Plus, tr!("form.new_chapter"))
                            .small()
                            .disabled(running)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.edit_chapter(None, window, cx);
                            })),
                    ),
            )
            .map(|this| {
                if rows.is_empty() {
                    this.child(div().pt(px(70.0)).child(empty_state(
                        IconName::ListOrdered,
                        tr!("contents.empty"),
                        tr!("contents.empty_hint"),
                        cx,
                    )))
                } else {
                    this.child(
                        v_flex()
                            .id("chapters")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px_2()
                            .gap(px(2.0))
                            .children(rows),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px_4()
                            .py_3()
                            .text_size(rems(0.8))
                            .text_color(t.faint)
                            .child(tr!("contents.total", count = number(words))),
                    )
                }
            })
    }

    fn move_chapter(
        &mut self,
        id: &ChapterId,
        position: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match services(cx).library.move_chapter(&self.book.id, id, position) {
            Ok(()) => self.reload(cx),
            Err(error) => report(&error, window, cx),
        }
    }

    fn delete_chapter(&mut self, id: ChapterId, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.book.chapter(&id).map(|c| c.title.clone()).unwrap_or_default();
        let view = cx.entity();
        confirm_removal(
            tr!("contents.delete_title", title = title),
            tr!("contents.delete_text"),
            tr!("common.delete"),
            window,
            cx,
            move |window, cx| {
                view.update(cx, |this, cx| {
                    match services(cx).library.delete_chapter(&this.book.id, &id) {
                        Ok(_) => {
                            this.reload(cx);
                            inform(tr!("contents.deleted"), window, cx);
                        }
                        Err(error) => report(&error, window, cx),
                    }
                });
            },
        );
    }
}
