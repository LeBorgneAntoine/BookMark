//! BookMark: create your own books, with AI as the writer and you as the builder.
//!
//! This crate is the interface. It connects the views to the services of the other crates.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod book;
mod covers;
mod dialogs;
mod files;
mod fonts;
mod i18n;
mod instance;
mod library;
mod logging;
mod news;
mod passage;
mod paths;
mod preferences;
mod press;
mod services;
mod session;
mod settings;
mod shell;
mod updates;

use std::process::ExitCode;

use bookmark_ui::Icons;
use gpui::{App, AppContext as _, WindowOptions, px, size};
use gpui_component::{Root, TitleBar};

use crate::{instance::Instance, paths::Paths, services::Services, shell::Shell};

rust_i18n::i18n!("locales", fallback = "en");

fn main() -> ExitCode {
    let paths = match Paths::resolve() {
        Ok(paths) => paths,
        Err(error) => return fail(&error),
    };
    logging::init(&paths.logs);
    let instance = match Instance::claim(&paths.config) {
        Ok(Some(instance)) => instance,
        Ok(None) => return ExitCode::SUCCESS,
        Err(error) => return fail(&error),
    };
    let services = match Services::new(paths) {
        Ok(services) => services,
        Err(error) => return fail(&error),
    };
    gpui_platform::application().with_assets(Icons).run(move |cx| start(services, instance, cx));
    ExitCode::SUCCESS
}

fn fail(error: &dyn std::fmt::Display) -> ExitCode {
    tracing::error!(%error, "BookMark could not start");
    eprintln!("BookMark could not start: {error}");
    ExitCode::FAILURE
}

fn start(services: Services, mut instance: Instance, cx: &mut App) {
    gpui_component::init(cx);
    fonts::install(cx);
    services::install(services, cx);
    preferences::install(cx);
    session::install(cx);
    news::install(cx);
    covers::install(cx);
    updates::install(cx);
    shell::bind_keys(cx);

    let options = WindowOptions {
        window_bounds: Some(session::window_bounds(cx)),
        window_min_size: Some(size(px(920.0), px(620.0))),
        ..TitleBar::window_options()
    };
    let opened = cx.open_window(options, |window, cx| {
        let shell = cx.new(|cx| Shell::new(window, cx));
        let closing = shell.clone();
        window.on_window_should_close(cx, move |window, cx| {
            closing.update(cx, |shell, cx| shell.flush(window, cx));
            true
        });
        cx.new(|cx| Root::new(shell, window, cx))
    });
    let (wake, mut woken) = tokio::sync::mpsc::unbounded_channel();
    instance.on_wake(move || {
        let _ = wake.send(());
    });
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        // Keeps the place taken until the application quits.
        let _instance = instance;
        let window = match opened.await {
            Ok(window) => window,
            Err(error) => {
                tracing::error!(%error, "the window could not be opened");
                cx.update(|cx| cx.quit());
                return;
            }
        };
        cx.update(|cx| cx.activate(true));
        while woken.recv().await.is_some() {
            let _ = window.update(cx, |_, window, cx| {
                window.activate_window();
                cx.activate(true);
            });
        }
    })
    .detach();
}
