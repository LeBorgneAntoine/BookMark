//! The composition root: the only place that knows which implementation backs a port.

use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use bookmark_agent::{Agent, SkillRegistry};
use bookmark_core::{
    Error, Library, Result,
    id::BookId,
    ports::{ExpenseStore, SecretStore, SettingsStore},
    spending::from_conversations,
};
use bookmark_openrouter::OpenRouter;
use bookmark_storage::{FileBookStore, FileExpenseStore, FileSettingsStore, KeyringSecretStore};
use bookmark_update::Updater;
use gpui::{App, Global};
use tokio::{runtime::Runtime, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use crate::{paths::Paths, press::Press};

pub struct Services {
    pub library: Arc<Library>,
    pub settings: Arc<dyn SettingsStore>,
    pub secrets: Arc<dyn SecretStore>,
    pub expenses: Arc<dyn ExpenseStore>,
    pub openrouter: Arc<OpenRouter>,
    pub agent: Agent,
    pub updater: Option<Updater>,
    pub press: Press,
    pub paths: Paths,
    runtime: Runtime,
    runs: Mutex<HashMap<BookId, CancellationToken>>,
}

struct Installed(Arc<Services>);

impl Global for Installed {}

pub fn install(services: Services, cx: &mut App) {
    cx.set_global(Installed(Arc::new(services)));
}

pub fn services(cx: &App) -> Arc<Services> {
    cx.global::<Installed>().0.clone()
}

impl Services {
    pub fn new(paths: Paths) -> Result<Self> {
        std::fs::create_dir_all(&paths.skills).map_err(Error::storage)?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(Error::storage)?;
        let library = Arc::new(Library::new(Arc::new(FileBookStore::new(&paths.library)?)));
        let secrets: Arc<dyn SecretStore> = Arc::new(KeyringSecretStore::new(paths.secrets));
        let openrouter = Arc::new(openrouter(secrets.clone())?);
        let expenses = Arc::new(expenses(&paths, &library));
        Ok(Self {
            agent: Agent::new(
                library.clone(),
                openrouter.clone(),
                openrouter.clone(),
                openrouter.clone(),
                expenses.clone(),
            ),
            expenses,
            settings: Arc::new(FileSettingsStore::new(paths.config.join("settings.json"))),
            updater: crate::updates::updater(),
            press: Press::start(),
            library,
            secrets,
            openrouter,
            paths,
            runtime,
            runs: Mutex::default(),
        })
    }

    /// Runs network work on its own threads. The handle can be awaited from the interface.
    pub fn spawn<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> JoinHandle<T> {
        self.runtime.spawn(work)
    }

    pub fn skills(&self) -> SkillRegistry {
        SkillRegistry::load(Some(&self.paths.skills))
    }

    fn runs(&self) -> MutexGuard<'_, HashMap<BookId, CancellationToken>> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reserves a book for an agent until the returned guard is dropped.
    pub fn begin_run(self: &Arc<Self>, book: &BookId) -> Result<RunGuard> {
        let mut runs = self.runs();
        if runs.contains_key(book) {
            return Err(Error::Busy);
        }
        let token = CancellationToken::new();
        runs.insert(book.clone(), token.clone());
        Ok(RunGuard { services: self.clone(), book: book.clone(), token })
    }

    pub fn cancel_run(&self, book: &BookId) {
        if let Some(token) = self.runs().get(book) {
            token.cancel();
        }
    }

    /// The author's edits wait while an agent works, so neither overwrites the other.
    pub fn is_busy(&self, book: &BookId) -> bool {
        self.runs().contains_key(book)
    }
}

pub struct RunGuard {
    services: Arc<Services>,
    book: BookId,
    pub token: CancellationToken,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.services.runs().remove(&self.book);
    }
}

/// The record of expenses. The first time, it begins with what the conversations remember.
fn expenses(paths: &Paths, library: &Library) -> FileExpenseStore {
    let store = FileExpenseStore::new(paths.config.join("expenses.jsonl"));
    if store.is_new()
        && let Err(error) = from_conversations(library).and_then(|past| store.add(&past))
    {
        tracing::warn!(%error, "earlier expenses could not be gathered");
    }
    store
}

fn openrouter(secrets: Arc<dyn SecretStore>) -> Result<OpenRouter> {
    // Only development builds can be pointed at another server, since requests carry the key.
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("BOOKMARK_OPENROUTER_URL") {
        return OpenRouter::with_base_url(secrets, &url);
    }
    OpenRouter::new(secrets)
}
