//! State of the in-app update, shared by the title bar and the settings.

use bookmark_update::{Release, Updater};
use gpui::{App, AppContext as _, Context, Entity, Global, Task};

use crate::{preferences::settings, services::services, session};

const MANIFEST: &str =
    "https://github.com/LeBorgneAntoine/BookMark/releases/latest/download/latest.json";
const PUBLIC_KEY: &str = include_str!("../update-key.pub");

pub fn updater() -> Option<Updater> {
    // Only development builds can look elsewhere for updates. The signature is always checked.
    #[cfg(debug_assertions)]
    let manifest = std::env::var("BOOKMARK_UPDATE_URL").unwrap_or_else(|_| MANIFEST.into());
    #[cfg(not(debug_assertions))]
    let manifest = MANIFEST.to_owned();
    Updater::new(manifest, PUBLIC_KEY.trim(), env!("CARGO_PKG_VERSION"))
        .inspect_err(|error| tracing::error!(%error, "updates are not available"))
        .ok()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading(f32),
    Failed,
}

pub struct Updates {
    pub status: Status,
    task: Option<Task<()>>,
}

struct Installed(Entity<Updates>);

impl Global for Installed {}

pub fn install(cx: &mut App) {
    let updates = cx.new(|_| Updates { status: Status::Idle, task: None });
    cx.set_global(Installed(updates.clone()));
    if settings(cx).general.check_for_updates && !cfg!(debug_assertions) {
        updates.update(cx, |updates, cx| updates.check(true, cx));
    }
}

pub fn updates(cx: &App) -> Entity<Updates> {
    cx.global::<Installed>().0.clone()
}

impl Updates {
    /// A `quiet` check says nothing unless there is an update.
    pub fn check(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if matches!(self.status, Status::Checking | Status::Downloading(_)) {
            return;
        }
        self.status = if quiet { Status::Idle } else { Status::Checking };
        let services = services(cx);
        let worker = services.clone();
        let check = services.spawn(async move {
            match &worker.updater {
                Some(updater) => updater.check().await.map_err(|error| error.to_string()),
                None => Err("no updater".into()),
            }
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = check.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update(cx, |this, cx| {
                this.status = match result {
                    Ok(Some(release)) => Status::Available(release),
                    Ok(None) if quiet => Status::Idle,
                    Ok(None) => Status::UpToDate,
                    Err(error) => {
                        tracing::warn!(%error, "the update check failed");
                        if quiet { Status::Idle } else { Status::Failed }
                    }
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Downloads the update, starts its installer and quits. The installer opens the new
    /// version when it is done.
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        let Status::Available(release) = self.status.clone() else { return };
        self.status = Status::Downloading(0.0);
        let services = services(cx);
        let worker = services.clone();
        let (progress, mut steps) = tokio::sync::mpsc::unbounded_channel();
        let download = services.spawn(async move {
            let Some(updater) = &worker.updater else { return Err("no updater".to_owned()) };
            updater
                .download(&release, |value| {
                    let _ = progress.send(value);
                })
                .await
                .map_err(|error| error.to_string())
        });
        self.task = Some(cx.spawn(async move |this, cx| {
            while let Some(value) = steps.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.status = Status::Downloading(value);
                    cx.notify();
                });
            }
            let started = match download.await {
                Ok(Ok(installer)) => installer.start().map_err(|error| error.to_string()),
                Ok(Err(error)) => Err(error),
                Err(error) => Err(error.to_string()),
            };
            match started {
                Ok(()) => cx.update(|cx| {
                    crate::preferences::flush(cx);
                    session::flush(cx);
                    cx.quit();
                }),
                Err(error) => {
                    tracing::error!(%error, "the update could not be installed");
                    let _ = this.update(cx, |this, cx| {
                        this.status = Status::Failed;
                        cx.notify();
                    });
                }
            }
        }));
        cx.notify();
    }
}
