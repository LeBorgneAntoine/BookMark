//! The window: its top bar and the view it shows.

use std::time::Duration;

use bookmark_core::id::BookId;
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
        BookView, Loaded,
        stage::{self, FirstPage, LastPage, NextPage, PreviousPage},
    },
    dialogs::report,
    library::LibraryView,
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
    /// Changes with every move, so each view fades in once.
    moves: usize,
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
        KeyBinding::new("home", FirstPage, stage),
        KeyBinding::new("end", LastPage, stage),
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
            moves: 0,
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
                self.settings = None;
                self.close_book(window, cx);
                self.library.update(cx, |library, cx| library.reload(cx));
                self.library.focus_handle(cx).focus(window, cx);
            }
            Destination::Book(id) => {
                self.settings = None;
                let same = self.book.as_ref().is_some_and(|book| *book.read(cx).id() == id);
                if !same {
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
        self.moves += 1;
        cx.notify();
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
            book.focus_handle(cx).focus(window, cx);
            self.book = Some(book);
            self.moves += 1;
            cx.notify();
            return;
        }
        let services = services(cx);
        let loaded = cx.background_spawn(async move { Loaded::read(&services.library, &id) });
        cx.spawn_in(window, async move |this, cx| {
            let loaded = loaded.await;
            let _ = this.update_in(cx, |this, window, cx| match loaded {
                Ok(loaded) => {
                    let book = cx.new(|cx| BookView::new(loaded, window, cx));
                    book.focus_handle(cx).focus(window, cx);
                    if let Some(idea) = idea {
                        book.update(cx, |book, cx| book.begin(&idea, window, cx));
                    }
                    this.book = Some(book);
                    this.moves += 1;
                    cx.notify();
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
            self.moves += 1;
            cx.notify();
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
        let bar = TopBar::new(title, labels).when_some(Self::update_button(cx), TopBar::right);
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
        v_flex()
            .size_full()
            .bg(t.base)
            .text_color(t.text)
            .on_action(cx.listener(|_, _: &OpenSettings, window, cx| {
                navigate(Destination::Settings(Page::General), window, cx);
            }))
            .on_action(cx.listener(|this, _: &Leave, window, cx| this.leave_settings(window, cx)))
            .on_action(cx.listener(|_, _: &Quit, window, _| window.remove_window()))
            .child(bar)
            .child(div().flex_1().min_h_0().w_full().relative().child(view).with_animation(
                ("view", self.moves),
                Animation::new(FADE).with_easing(ease_out),
                |this, t| this.opacity(t).pt(px(10.0 * (1.0 - t))),
            ))
    }
}
