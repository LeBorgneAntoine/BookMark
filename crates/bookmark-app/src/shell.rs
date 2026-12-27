//! The window: its top bar and the view it shows.

use std::time::Duration;

use bookmark_core::{id::BookId, settings::Reader};
use bookmark_ui::{ActiveTokens as _, IconName, TopBar, icon_button, motion::ease_out};
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, AppContext as _, Context, Entity,
    Focusable as _, Global, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window, actions, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    v_flex,
};

use crate::{
    book::{
        self, BookView, FullScreen, Loaded, StepBack,
        stage::{
            self, FirstPage, LargerText, LastPage, LineDown, LineUp, NextPage, PreviousPage,
            SmallerText, StopEditing,
        },
    },
    dialogs::report,
    library::LibraryView,
    passage::Passage,
    preferences,
    services::services,
    session,
    settings::{Page, SettingsView},
    tr,
    updates::{Status, updates},
};

actions!(shell, [OpenSettings, Leave, Quit]);

const FADE: Duration = Duration::from_millis(260);

#[derive(Debug, Clone, PartialEq)]
pub enum Destination {
    Library,
    Book(BookId),
    /// A book just created, for the AI to begin from the author's idea.
    NewBook {
        book: BookId,
        idea: String,
    },
    Settings(Page),
}

pub struct Shell {
    library: Entity<LibraryView>,
    book: Option<Entity<BookView>>,
    /// Books left while an agent was still writing in them.
    working: Vec<Entity<BookView>>,
    settings: Option<Entity<SettingsView>>,
    /// The book between the shelf and the reader.
    passage: Option<Passage>,
    /// Changes with every move, so each view fades in once.
    moves: usize,
    /// Whether the view fades in. It is already there after a passage.
    fades: bool,
    /// Whether the window was asked to fill the screen, for a book read that way.
    full: bool,
    title: SharedString,
    _subscriptions: Vec<Subscription>,
}

struct Current(gpui::WeakEntity<Shell>);

impl Global for Current {}

/// Goes to another view, from anywhere.
pub fn navigate(to: Destination, window: &mut Window, cx: &mut App) {
    if let Some(shell) = cx.global::<Current>().0.upgrade() {
        // The view asking may be in the middle of an update.
        window.defer(cx, move |window, cx| {
            shell.update(cx, |shell, cx| shell.go(to, window, cx));
        });
    }
}

pub fn bind_keys(cx: &mut App) {
    let stage = Some(stage::KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("right", NextPage, stage),
        KeyBinding::new("pagedown", NextPage, stage),
        KeyBinding::new("space", NextPage, stage),
        KeyBinding::new("left", PreviousPage, stage),
        KeyBinding::new("pageup", PreviousPage, stage),
        KeyBinding::new("down", LineDown, stage),
        KeyBinding::new("up", LineUp, stage),
        KeyBinding::new("ctrl-=", LargerText, stage),
        KeyBinding::new("ctrl-+", LargerText, stage),
        KeyBinding::new("ctrl--", SmallerText, stage),
        KeyBinding::new("home", FirstPage, stage),
        KeyBinding::new("end", LastPage, stage),
        KeyBinding::new("escape", StopEditing, stage),
        KeyBinding::new("escape", StepBack, Some(book::KEY_CONTEXT)),
        KeyBinding::new("f11", FullScreen, Some(book::KEY_CONTEXT)),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("escape", Leave, Some("Settings")),
        KeyBinding::new("ctrl-q", Quit, None),
    ]);
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let current = Current(cx.weak_entity());
        cx.set_global(current);
        let library = cx.new(|cx| LibraryView::new(window, cx));
        let updates = updates(cx);
        window.on_next_frame(|window, cx| session::settle_window(window, cx));
        let subscriptions = vec![
            cx.observe(&updates, |_, _, cx| cx.notify()),
            cx.observe_window_bounds(window, |_, window, cx| {
                session::remember_window(window, cx);
            }),
            cx.observe_window_appearance(window, |_, _, cx| crate::preferences::apply(cx)),
        ];
        Self {
            library,
            book: None,
            working: Vec::new(),
            settings: None,
            passage: None,
            moves: 0,
            fades: true,
            full: false,
            title: SharedString::default(),
            _subscriptions: subscriptions,
        }
    }

    fn go(&mut self, to: Destination, window: &mut Window, cx: &mut Context<Self>) {
        match to {
            Destination::Settings(page) => {
                if let Some(book) = &self.book {
                    book.update(cx, |book, cx| book.flush(window, cx));
                }
                match &self.settings {
                    Some(settings) => settings.update(cx, |settings, cx| settings.show(page, cx)),
                    None => {
                        let settings = cx.new(|cx| SettingsView::new(page, window, cx));
                        settings.focus_handle(cx).focus(window, cx);
                        self.settings = Some(settings);
                    }
                }
            }
            Destination::Library => {
                let from_book = self.settings.take().is_none();
                let book = self.book.clone().filter(|_| from_book && !cx.reduce_motion());
                self.close_book(window, cx);
                self.library.update(cx, |library, cx| library.reload(cx));
                self.library.focus_handle(cx).focus(window, cx);
                if let Some(book) = book {
                    self.send_to_shelf(book, cx);
                    return;
                }
            }
            Destination::Book(id) => {
                self.settings = None;
                let same = self.book.as_ref().is_some_and(|book| *book.read(cx).id() == id);
                if !same {
                    if let Some(passage) =
                        self.passage.as_mut().filter(|passage| *passage.id() == id)
                    {
                        // It was on its way back.
                        let book = passage.book().clone();
                        self.working.retain(|other| *other != book);
                        passage.turn_back(cx);
                        book.focus_handle(cx).focus(window, cx);
                        self.book = Some(book);
                        cx.notify();
                        return;
                    }
                    self.close_book(window, cx);
                    self.open_book(id, None, window, cx);
                    return;
                }
            }
            Destination::NewBook { book, idea } => {
                self.settings = None;
                self.close_book(window, cx);
                self.open_book(book, Some(idea), window, cx);
                return;
            }
        }
        self.end_passage(cx);
        self.appear(cx);
    }

    /// Fades the view in.
    fn appear(&mut self, cx: &mut Context<Self>) {
        self.moves += 1;
        self.fades = true;
        cx.notify();
    }

    /// Shows a book, which comes from its place on the shelf when it is in sight.
    fn show_book(&mut self, book: Entity<BookView>, window: &mut Window, cx: &mut Context<Self>) {
        self.end_passage(cx);
        book.focus_handle(cx).focus(window, cx);
        let id = book.read(cx).id().clone();
        let library = self.library.read(cx);
        let start = library.summary(&id).cloned().zip(library.place(&id));
        self.book = Some(book.clone());
        match start.filter(|_| !cx.reduce_motion()) {
            Some((summary, from)) => {
                self.library.update(cx, |library, cx| library.set_away(Some(id), cx));
                self.passage = Some(Passage::to_reader(summary, book, from, cx));
                self.fades = false;
                cx.notify();
            }
            None => {
                // It may have been closed on its way to the shelf.
                book.update(cx, |book, cx| book.open(cx));
                self.appear(cx);
            }
        }
    }

    fn send_to_shelf(&mut self, book: Entity<BookView>, cx: &mut Context<Self>) {
        match self.passage.as_mut().filter(|passage| *passage.book() == book) {
            Some(passage) => passage.turn_back(cx),
            None => {
                self.end_passage(cx);
                let summary = book.read(cx).summary();
                self.library.update(cx, |library, cx| {
                    library.forget_places();
                    library.set_away(Some(summary.id.clone()), cx);
                });
                self.passage = Some(Passage::to_shelf(summary, book, cx));
            }
        }
        self.fades = false;
        cx.notify();
    }

    fn end_passage(&mut self, cx: &mut Context<Self>) {
        if let Some(passage) = self.passage.take() {
            passage.finish(cx);
            self.library.update(cx, |library, cx| library.set_away(None, cx));
        }
    }

    fn open_book(
        &mut self,
        id: BookId,
        idea: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(at) = self.working.iter().position(|book| *book.read(cx).id() == id) {
            let book = self.working.remove(at);
            self.show_book(book, window, cx);
            return;
        }
        let services = services(cx);
        let loaded = cx.background_spawn(async move { Loaded::read(&services.library, &id) });
        cx.spawn_in(window, async move |this, cx| {
            let loaded = loaded.await;
            let _ = this.update_in(cx, |this, window, cx| match loaded {
                Ok(loaded) => {
                    let book = cx.new(|cx| BookView::new(loaded, window, cx));
                    this.show_book(book.clone(), window, cx);
                    if let Some(idea) = idea {
                        book.update(cx, |book, cx| book.begin(&idea, window, cx));
                    }
                }
                Err(error) => report(&error, window, cx),
            });
        })
        .detach();
    }

    fn close_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.working.retain(|book| book.read(cx).is_running());
        if let Some(book) = self.book.take() {
            book.update(cx, |book, cx| book.flush(window, cx));
            if book.read(cx).is_running() {
                book.update(cx, |book, _| book.rest());
                self.working.push(book);
            }
        }
    }

    /// Leaves the settings for the view under them.
    fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.take().is_some() {
            let focus = match &self.book {
                Some(book) => book.focus_handle(cx),
                None => self.library.focus_handle(cx),
            };
            focus.focus(window, cx);
            self.appear(cx);
        }
    }

    /// Saves everything still being typed.
    pub fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(book) = &self.book {
            book.update(cx, |book, cx| book.flush(window, cx));
        }
        crate::preferences::flush(cx);
        session::flush(cx);
    }

    /// Gives the screen to a book that is read on all of it, once it has come from the shelf.
    /// Returns whether its pages are alone there.
    fn fill_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let reads_full =
            self.book.is_some() && preferences::settings(cx).book.reader == Reader::Full;
        let full = reads_full && (self.full || (self.passage.is_none() && self.settings.is_none()));
        if std::mem::replace(&mut self.full, full) != full {
            // Later: the window must not change its size while it is drawn.
            cx.defer_in(window, |this, window, cx| {
                if window.is_fullscreen() == this.full {
                    return;
                }
                window.toggle_fullscreen();
                // A window that was as large as the screen already does not tell.
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(60)).await;
                    let _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            });
        }
        let Some(book) = &self.book else { return false };
        // The window takes a moment, and pages made for its old size would show enlarged.
        let there = full && window.is_fullscreen();
        let whole = there && self.settings.is_none() && book.read(cx).can_be_whole();
        book.update(cx, |book, cx| {
            book.set_whole(whole, cx);
            book.tick_edges(window, cx);
        });
        whole
    }

    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush(window, cx);
        window.remove_window();
    }

    fn update_button(cx: &App) -> Option<AnyElement> {
        let label = match &updates(cx).read(cx).status {
            Status::Available(_) => tr!("shell.update"),
            Status::Downloading(progress) => {
                tr!("shell.updating", percent = (progress * 100.0) as u32)
            }
            _ => return None,
        };
        Some(
            Button::new("update")
                .small()
                .primary()
                .icon(Icon::new(IconName::Download))
                .label(label)
                .on_click(|_, window, cx| {
                    navigate(Destination::Settings(Page::About), window, cx);
                })
                .into_any_element(),
        )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(passage) = &mut self.passage {
            if passage.advance(&self.library, cx) {
                window.request_animation_frame();
            } else {
                self.end_passage(cx);
            }
        }
        let t = cx.tokens();
        let labels = [
            tr!("window.minimize"),
            tr!("window.maximize"),
            tr!("window.restore"),
            tr!("window.close"),
        ];
        let title = match (&self.settings, &self.book) {
            (Some(_), _) => tr!("settings.title"),
            (None, Some(book)) => book.read(cx).title(),
            (None, None) => "BookMark".into(),
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title.clone();
        }
        let whole = self.fill_screen(window, cx);
        let bar = TopBar::new(title, labels)
            .when(self.full, |bar| {
                bar.full_screen(
                    tr!("book.leave_full"),
                    cx.listener(|_, _, _, cx| {
                        preferences::change(cx, |settings| settings.book.reader = Reader::Book);
                        cx.notify();
                    }),
                    cx.listener(|this, _, window, cx| this.quit(window, cx)),
                )
            })
            .when_some(Self::update_button(cx), TopBar::right);
        let settings_button = || {
            icon_button("settings", IconName::Settings, tr!("settings.title")).on_click(
                |_, window, cx| {
                    navigate(Destination::Settings(Page::General), window, cx);
                },
            )
        };
        let (bar, view) = match (&self.settings, &self.book) {
            (Some(settings), _) => (
                bar.left(icon_button("leave", IconName::ChevronLeft, tr!("common.back")).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.leave_settings(window, cx);
                    }),
                )),
                settings.clone().into_any_element(),
            ),
            (None, Some(book)) => (
                book.update(cx, |book, cx| book.top_bar(bar, cx)).right(settings_button()),
                book.clone().into_any_element(),
            ),
            (None, None) => (bar.right(settings_button()), self.library.clone().into_any_element()),
        };
        // The view it comes from stays under the other until that one is there.
        let below = self.passage.as_ref().map(|passage| {
            let below = match passage.is_opening() {
                true => self.library.clone().into_any_element(),
                false => passage.book().clone().into_any_element(),
            };
            (below, passage.unveiled().max(0.004))
        });
        let travelling =
            self.passage.as_ref().map(|passage| passage.render(&self.library, window, cx));
        let seen = self.book.as_ref().map_or(1.0, |book| book.read(cx).bar_seen());
        let mut bar = Some(bar);
        let area = div().flex_1().min_h_0().w_full().relative();
        v_flex()
            .size_full()
            .relative()
            .bg(t.base)
            .text_color(t.text)
            .on_action(cx.listener(|_, _: &OpenSettings, window, cx| {
                navigate(Destination::Settings(Page::General), window, cx);
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.leave_settings(window, cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| this.quit(window, cx)))
            .when(!whole, |this| this.children(bar.take()))
            .child(match (below, self.fades) {
                (Some((below, seen)), _) => area
                    .child(div().absolute().size_full().child(below))
                    .child(
                        div().size_full().relative().bg(t.base).occlude().opacity(seen).child(view),
                    )
                    .into_any_element(),
                (None, true) => area
                    .child(view)
                    .with_animation(
                        ("view", self.moves),
                        Animation::new(FADE).with_easing(ease_out),
                        |this, t| this.opacity(t).pt(px(10.0 * (1.0 - t))),
                    )
                    .into_any_element(),
                (None, false) => area.child(view).into_any_element(),
            })
            .children(travelling)
            .children(bar.take().filter(|_| seen > 0.0).map(|bar| {
                // Over the pages, which do not move for it.
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(-46.0 * (1.0 - seen)))
                    .occlude()
                    .shadow_lg()
                    .child(bar)
            }))
    }
}
