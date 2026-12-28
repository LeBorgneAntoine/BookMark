//! Every book of the author.

use std::{cell::Cell, collections::HashMap, rc::Rc};

use bookmark_core::{book::BookSummary, id::BookId};
use bookmark_ui::{
    ActiveTokens as _, IconName,
    book::{ShelfBook, ShelfPlace},
    empty_state, icon_button, landmark,
};
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use crate::{
    book::{
        Format,
        beginning::{Created, NewBookForm},
        forms::{BookForm, Saved},
    },
    covers::{Seen, cloth, covers},
    dialogs::{confirm_removal, inform, open_form, report},
    i18n::number,
    preferences::Preferences,
    services::services,
    shell::{Destination, navigate},
    tr,
};

const COVER: f32 = 168.0;
/// A search box is only useful past this many books.
const SEARCHABLE: usize = 6;

pub struct LibraryView {
    focus: FocusHandle,
    books: Vec<BookSummary>,
    loaded: bool,
    hovered: Option<BookId>,
    /// Where each book was last drawn.
    places: HashMap<BookId, Rc<Cell<Option<ShelfPlace>>>>,
    /// The book between the shelf and the reader: its place stays empty.
    away: Option<BookId>,
    scroll: ScrollHandle,
    search: Entity<InputState>,
    form: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl LibraryView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("library.search")));
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe(&covers(cx), |_, _, cx| cx.notify()),
            cx.observe_global_in::<Preferences>(window, |this, window, cx| {
                this.search.update(cx, |search, cx| {
                    search.set_placeholder(tr!("library.search"), window, cx);
                });
                cx.notify();
            }),
        ];
        let mut view = Self {
            focus: cx.focus_handle(),
            books: Vec::new(),
            loaded: false,
            hovered: None,
            places: HashMap::new(),
            away: None,
            scroll: ScrollHandle::new(),
            search,
            form: None,
            _subscriptions: subscriptions,
        };
        view.reload(cx);
        view
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let services = services(cx);
        let books = cx.background_spawn(async move { services.library.books() });
        cx.spawn(async move |this, cx| {
            let books = books.await;
            let _ = this.update(cx, |this, cx| {
                match books {
                    Ok(books) => this.books = books,
                    Err(error) => tracing::error!(%error, "the library could not be read"),
                }
                this.loaded = true;
                this.hovered = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// The book used last.
    pub fn latest(&self) -> Option<&BookId> {
        self.books.first().map(|book| &book.id)
    }

    pub fn summary(&self, id: &BookId) -> Option<&BookSummary> {
        self.books.iter().find(|book| book.id == *id)
    }

    /// Where a book stands, if it has been drawn since [`Self::forget_places`].
    pub fn place(&self, id: &BookId) -> Option<ShelfPlace> {
        self.places.get(id)?.get()
    }

    pub fn forget_places(&mut self) {
        self.places.clear();
    }

    pub fn set_away(&mut self, away: Option<BookId>, cx: &mut Context<Self>) {
        self.away = away;
        cx.notify();
    }

    fn new_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| NewBookForm::new(window, cx));
        self.form = Some(cx.subscribe_in(&form, window, |_, _, created: &Created, window, cx| {
            let book = created.book.clone();
            let to = match &created.idea {
                Some(idea) => {
                    let files = created.files.clone();
                    Destination::NewBook { book, idea: idea.clone(), files }
                }
                None => Destination::Book(book),
            };
            navigate(to, window, cx);
        }));
        open_form(form, tr!("library.new_book"), tr!("beginning.begin"), 640.0, window, cx);
    }

    fn edit_book(&mut self, id: &BookId, window: &mut Window, cx: &mut Context<Self>) {
        let book = match services(cx).library.book(id) {
            Ok(book) => book,
            Err(error) => {
                report(&error, window, cx);
                return;
            }
        };
        let form = cx.new(|cx| BookForm::new(&book, window, cx));
        self.form = Some(cx.subscribe(&form, |this, _, _: &Saved<BookId>, cx| this.reload(cx)));
        open_form(form, tr!("form.edit_book"), tr!("common.save"), 640.0, window, cx);
    }

    fn export(&mut self, id: &BookId, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(book) = self.books.iter().find(|book| &book.id == id) {
            crate::book::export(book, format, window, cx);
        }
    }

    fn delete_book(&mut self, id: BookId, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.books.iter().find(|book| book.id == id).map(|book| book.title.clone());
        let view = cx.entity();
        confirm_removal(
            tr!("library.delete_title", title = title.unwrap_or_default()),
            tr!("library.delete_text"),
            tr!("common.delete"),
            window,
            cx,
            move |window, cx| {
                let services = services(cx);
                let removed = if services.is_busy(&id) {
                    Err(bookmark_core::Error::Busy)
                } else {
                    services.library.trash_book(&id)
                };
                match removed {
                    Ok(()) => {
                        view.update(cx, |view, cx| view.reload(cx));
                        inform(tr!("library.deleted"), window, cx);
                    }
                    Err(error) => report(&error, window, cx),
                }
            },
        );
    }

    fn found(&self, cx: &gpui::App) -> Vec<BookSummary> {
        let words = self.search.read(cx).value().to_lowercase();
        self.books
            .iter()
            .filter(|book| {
                let text = format!("{} {} {}", book.title, book.author, book.genre).to_lowercase();
                words.split_whitespace().all(|word| text.contains(word))
            })
            .cloned()
            .collect()
    }

    fn book(
        &mut self,
        index: usize,
        book: &BookSummary,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = cx.tokens();
        let id = book.id.clone();
        let hovered = self.hovered.as_ref() == Some(&id);
        let pixels = (COVER * 1.1 * window.scale_factor()).ceil() as u32;
        let cover = covers(cx).update(cx, |covers, cx| {
            if hovered {
                covers.prepare(book, cx);
            }
            covers.get(book, Seen::OnShelf, pixels, cx)
        });
        let place = self.places.entry(id.clone()).or_default().clone();
        let away = self.away.as_ref() == Some(&id);
        let details = match book.chapter_count {
            0 => tr!("library.no_chapter"),
            1 => tr!("library.one_chapter", words = number(book.word_count)),
            count => {
                tr!("library.chapters", count = count, words = number(book.word_count))
            }
        };
        let view = cx.entity();
        let menu_id = id.clone();
        let unwritten = book.word_count == 0;
        let menu = icon_button(("book-menu", index), IconName::Ellipsis, tr!("common.more"))
            .small()
            .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |menu, _, _| {
                let item = |label, icon: IconName, action: fn(&mut Self, BookId, &mut Window, &mut Context<Self>)| {
                    let (view, id) = (view.clone(), menu_id.clone());
                    PopupMenuItem::new(label).icon(Icon::new(icon)).on_click(move |_, window, cx| {
                        view.update(cx, |view, cx| action(view, id.clone(), window, cx));
                    })
                };
                menu.item(item(tr!("form.edit_book"), IconName::Pencil, |view, id, window, cx| {
                    view.edit_book(&id, window, cx);
                }))
                .separator()
                .item(
                    item(tr!("export.epub"), IconName::BookDown, |view, id, window, cx| {
                        view.export(&id, Format::Epub, window, cx);
                    })
                    .disabled(unwritten),
                )
                .item(
                    item(tr!("export.pdf"), IconName::Printer, |view, id, window, cx| {
                        view.export(&id, Format::Pdf, window, cx);
                    })
                    .disabled(unwritten),
                )
                .separator()
                .item(item(tr!("common.delete"), IconName::Trash, Self::delete_book))
            });
        let open = id.clone();
        v_flex()
            .id(SharedString::from(format!("book-{id}")))
            .w(px(COVER + 24.0))
            .gap_3()
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hovered = Some(id.clone());
                } else if this.hovered.as_ref() == Some(&id) {
                    this.hovered = None;
                }
                cx.notify();
            }))
            .child(
                div()
                    .id("open")
                    .role(gpui::Role::Button)
                    .aria_label(book.title.clone())
                    .tab_index(0)
                    .cursor_pointer()
                    .rounded(px(8.0))
                    .focus_visible(|this| this.bg(t.hover))
                    .on_click(move |_, window, cx| {
                        navigate(Destination::Book(open.clone()), window, cx);
                    })
                    .child(
                        ShelfBook::new(
                            SharedString::from(format!("cover-{}", book.id)),
                            px(COVER),
                            cloth(book.cover.palette),
                        )
                        .cover(cover)
                        .lifted(hovered)
                        .track(place)
                        .away(away),
                    ),
            )
            .child(
                h_flex()
                    .w(px(COVER))
                    .items_start()
                    .gap_1()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(book.title.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(rems(0.86))
                                    .text_color(t.soft)
                                    .child(details),
                            ),
                    )
                    .child(div().when(!hovered, |this| this.opacity(0.0)).child(menu)),
            )
    }
}

impl Focusable for LibraryView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let found = self.found(cx);
        let books: Vec<_> = found
            .iter()
            .enumerate()
            .map(|(index, book)| self.book(index, book, window, cx).into_any_element())
            .collect();
        let new_book = |id: &'static str| {
            Button::new(id)
                .primary()
                .icon(Icon::new(IconName::Plus))
                .label(tr!("library.new_book"))
                .on_click(cx.listener(|this, _, window, cx| this.new_book(window, cx)))
        };
        let root = v_flex().size_full().track_focus(&self.focus);
        if !self.loaded {
            return root;
        }
        if self.books.is_empty() {
            return root
                .items_center()
                .justify_center()
                .gap_5()
                .pb(px(60.0))
                .child(
                    empty_state(
                        IconName::BookOpen,
                        tr!("library.empty"),
                        tr!("library.empty_hint"),
                        cx,
                    )
                    .max_w(px(420.0)),
                )
                .child(landmark("new-book", new_book("first-book")));
        }
        let nothing = books.is_empty();
        root.child(
            h_flex()
                .flex_none()
                .px(px(48.0))
                .pt_5()
                .pb_2()
                .justify_between()
                .child(
                    div()
                        .text_size(rems(1.9))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(tr!("library.title")),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .when(self.books.len() > SEARCHABLE, |this| {
                            this.child(
                                div().w(px(240.0)).child(
                                    Input::new(&self.search)
                                        .prefix(Icon::new(IconName::Search).small())
                                        .cleanable(true),
                                ),
                            )
                        })
                        .child(landmark("new-book", new_book("new-book"))),
                ),
        )
        .child(
            div()
                .id("shelves")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_start()
                        .gap_x(px(34.0))
                        .gap_y(px(38.0))
                        .px(px(48.0))
                        .pt_6()
                        .pb(px(48.0))
                        .when(nothing, |this| {
                            let soft = cx.tokens().soft;
                            this.child(div().text_color(soft).child(tr!("library.nothing_found")))
                        })
                        .children(books),
                ),
        )
    }
}
