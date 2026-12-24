//! Reading and writing one book.

pub mod beginning;
mod closing;
mod contents;
mod context;
mod editing;
pub mod forms;
mod layout;
mod manuscript;
pub mod prompt;
pub mod stage;
mod talk;
mod writer;

use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use bookmark_agent::{AgentEvent, RunRequest, START_BOOK, SkillInfo};
use bookmark_core::{
    Error, Library, Result,
    book::{Book, BookSummary, ChapterMeta, Division},
    context::ContextEntry,
    conversation::ConversationEntry,
    id::{BookId, ChapterId, CheckpointId},
};
use bookmark_ui::{ActiveTokens as _, IconName, SidePanel, TopBar, icon_button, toggle_button};
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement, ParentElement as _,
    PathPromptOptions, Render, SharedString, Styled as _, Subscription, Task, Window, div, px,
};
use gpui_component::{
    Disableable as _, Icon, h_flex,
    input::{InputEvent, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

use self::{
    closing::{Choice, Closing},
    forms::{BookForm, ChapterForm, Saved},
    layout::{Composer, Manuscript, ManuscriptChapter, spread_of},
    manuscript::ManuscriptEditor,
    stage::{PassageAction, Stage, StageEvent},
    writer::{Outcome, Progress, Reaction},
};
use crate::{
    dialogs::{inform, open_form, report},
    i18n::supported,
    preferences::{Preferences, book_style, settings},
    services::services,
    session,
    shell::{Destination, navigate},
    tr,
};

/// A book as read from the disk.
pub struct Loaded {
    book: Book,
    chapters: HashMap<ChapterId, Arc<str>>,
    context: Vec<ContextEntry>,
    conversation: Vec<ConversationEntry>,
}

impl Loaded {
    pub fn read(library: &Library, id: &BookId) -> Result<Self> {
        Ok(Self {
            book: library.book(id)?,
            chapters: library
                .chapters(id)?
                .into_iter()
                .map(|chapter| (chapter.id, chapter.content.into()))
                .collect(),
            context: library.context(id)?,
            conversation: library.conversation(id)?,
        })
    }
}

/// "Chapter 3", in the language of the book. Empty for what only has a title.
fn opening_label(division: Division, language: &str, number: usize) -> String {
    match division {
        Division::Chapter => tr!("page.chapter", locale = language, number = number).into(),
        Division::Scene => tr!("page.scene", locale = language, number = number).into(),
        Division::Letter => tr!("page.letter", locale = language, number = number).into(),
        Division::Story | Division::Poem | Division::Entry => String::new(),
    }
}

struct Run {
    progress: Progress,
    /// Spread the pages were last turned to, to stop following once the author leaves it.
    followed: Option<i32>,
    /// Whether text has appeared on the pages.
    wrote: bool,
    /// What was chosen on the closing page, when the run comes from there.
    choice: Option<Choice>,
    _task: Task<()>,
}

pub struct BookView {
    book: Book,
    chapters: HashMap<ChapterId, Arc<str>>,
    context: Vec<ContextEntry>,
    conversation: Vec<ConversationEntry>,
    skills: Vec<SkillInfo>,

    stage: Entity<Stage>,
    composer: Arc<Mutex<Composer>>,
    composing: bool,
    compose_again: bool,
    opened: bool,
    /// Whether the book is on its way from the shelf, and has to stay closed.
    travelling: bool,
    reloads: usize,

    contents_open: bool,
    /// Closed whenever a book is opened: it may tell what the reader does not know yet.
    context_open: bool,
    /// Whether the author chose to see it in spite of the warning. Asked again each time.
    context_revealed: bool,
    talk_open: bool,
    manuscript: Option<Entity<ManuscriptEditor>>,

    prompt: Entity<TextareaState>,
    /// Skill chosen by the author, or `None` to let the agent decide.
    skill: Option<String>,
    run: Option<Run>,
    failure: Option<Outcome>,
    /// Whether to show the last answer while the conversation is closed.
    reply: bool,
    talk_scroll: gpui::ScrollHandle,

    /// Kept while a form is open.
    form: Vec<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl BookView {
    pub fn new(loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Loaded { book, chapters, context, conversation } = loaded;
        let services = services(cx);
        let composer = Composer::new(services.library.clone(), book.id.clone());
        let composer = Arc::new(Mutex::new(composer));
        let stage = cx.new(|cx| Stage::new(book.summary(), composer.clone(), cx));
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(tr!("prompt.placeholder"))
        });
        let subscriptions =
            vec![
                cx.subscribe_in(&stage, window, Self::on_stage),
                cx.subscribe_in(&prompt, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }
                }),
                cx.observe_global_in::<Preferences>(window, |this, window, cx| {
                    let placeholder = tr!("prompt.placeholder");
                    this.prompt.update(cx, |prompt, cx| {
                        prompt.set_placeholder(placeholder, window, cx);
                    });
                    this.compose(cx);
                    this.stage.update(cx, |stage, cx| stage.refresh(cx));
                }),
            ];
        let mut view = Self {
            skills: services.skills().infos(),
            context_open: false,
            context_revealed: false,
            contents_open: false,
            talk_open: false,
            manuscript: None,
            book,
            chapters,
            context,
            conversation,
            stage,
            composer,
            composing: false,
            compose_again: false,
            opened: false,
            travelling: false,
            reloads: 0,
            prompt,
            skill: None,
            run: None,
            failure: None,
            reply: false,
            talk_scroll: gpui::ScrollHandle::new(),
            form: Vec::new(),
            _subscriptions: subscriptions,
        };
        view.compose(cx);
        view
    }

    pub fn id(&self) -> &BookId {
        &self.book.id
    }

    pub fn summary(&self) -> BookSummary {
        self.book.summary()
    }

    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    fn current_chapter(&self, cx: &gpui::App) -> Option<usize> {
        let stage = self.stage.read(cx);
        stage.layout().chapter_at(stage.spread())
    }

    // ---- Pages -----------------------------------------------------------------------

    fn manuscript_text(&self) -> Manuscript {
        let details = &self.book.details;
        let language = supported(&details.language);
        let draft = self.run.as_ref().and_then(|run| run.progress.draft.as_ref());
        // The text being written takes the place of the page that asked for it.
        let chapters = self.book.printed_chapters();
        let last = chapters.last().map(|chapter| &chapter.id);
        let closing = if draft.is_some_and(|draft| Some(&draft.chapter) == last) {
            None
        } else {
            Closing::of(&self.book, self.run.as_ref().and_then(|run| run.choice))
        };
        Manuscript {
            closing,
            title: details.title.clone(),
            author: details.author.clone(),
            genre: details.genre.clone(),
            chapters: chapters
                .iter()
                .enumerate()
                .map(|(index, chapter)| {
                    let saved = self.chapters.get(&chapter.id).cloned().unwrap_or_default();
                    ManuscriptChapter {
                        id: chapter.id.clone(),
                        label: opening_label(details.division, language, index + 1),
                        title: chapter.title.clone(),
                        content: match draft.filter(|draft| draft.chapter == chapter.id) {
                            Some(draft) => draft.over(&saved),
                            None => saved,
                        },
                    }
                })
                .collect(),
            invitation: tr!("page.invitation").into(),
            contents_heading: tr!("page.contents", locale = language).into(),
        }
    }

    /// Lays the book out on the press. Requests made meanwhile are merged into one.
    fn compose(&mut self, cx: &mut Context<Self>) {
        if self.composing {
            self.compose_again = true;
            return;
        }
        self.composing = true;
        self.stage.update(cx, |stage, cx| stage.set_outdated(true, cx));
        let manuscript = self.manuscript_text();
        let style = book_style(settings(cx), &self.book.details);
        let composer = self.composer.clone();
        let layout = services(cx).press.run(move |typesetter| {
            let mut composer = composer.lock().unwrap_or_else(PoisonError::into_inner);
            composer.compose(typesetter, &manuscript, &style)
        });
        cx.spawn(async move |this, cx| {
            let layout = layout.await;
            let _ = this.update(cx, |this, cx| {
                this.composing = false;
                if let Some(layout) = layout {
                    this.stage.update(cx, |stage, cx| stage.set_layout(Arc::new(layout), cx));
                    this.open_once(cx);
                    this.follow(cx);
                }
                if std::mem::take(&mut this.compose_again) {
                    this.compose(cx);
                } else {
                    this.stage.update(cx, |stage, cx| stage.set_outdated(false, cx));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stage(&self) -> &Entity<Stage> {
        &self.stage
    }

    /// The book comes from the shelf: it stays closed until [`Self::open`].
    pub fn arrive(&mut self, cx: &mut Context<Self>) {
        (self.travelling, self.opened) = (true, false);
        self.stage.update(cx, |stage, cx| stage.arrive(cx));
    }

    /// The book is close enough to its place to open.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.travelling = false;
        // Otherwise it opens as soon as its pages are laid out.
        if !self.stage.read(cx).layout().faces.is_empty()
            && !std::mem::replace(&mut self.opened, true)
        {
            let place = session::place(&self.book.id, cx).unwrap_or(0).max(0);
            self.stage.update(cx, |stage, cx| stage.go(place, cx));
        }
    }

    /// The book goes back to the shelf.
    pub fn depart(&mut self, cx: &mut Context<Self>) {
        (self.travelling, self.opened) = (true, false);
        self.stage.update(cx, |stage, cx| stage.depart(cx));
        if let Some(run) = &mut self.run {
            // The author may come back while the AI still writes.
            run.followed = None;
        }
    }

    /// The book appears closed, then opens where the author left it.
    fn open_once(&mut self, cx: &mut Context<Self>) {
        if self.travelling || std::mem::replace(&mut self.opened, true) {
            return;
        }
        let place = session::place(&self.book.id, cx).unwrap_or(0).max(0);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(260)).await;
            let _ = this.update(cx, |this, cx| {
                this.stage.update(cx, |stage, cx| stage.go(place, cx));
            });
        })
        .detach();
    }

    /// Turns to the text being written, unless the author went to read something else.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.travelling || !settings(cx).book.follow_writing {
            return;
        }
        let Some(run) = &mut self.run else { return };
        let Some(draft) = &run.progress.draft else { return };
        let stage = self.stage.read(cx);
        if run.followed.is_some_and(|spread| spread != stage.spread()) {
            return;
        }
        let layout = stage.layout();
        let page = layout.index_of(&draft.chapter).and_then(|index| layout.last_page(index));
        let Some(spread) = page.map(spread_of) else { return };
        run.followed = Some(spread);
        if spread != stage.spread() {
            self.stage.update(cx, |stage, cx| stage.go(spread, cx));
        }
    }

    pub fn go_to_chapter(&mut self, index: usize, cx: &mut Context<Self>) {
        self.stage.update(cx, |stage, cx| {
            if let Some(page) = stage.layout().first_page(index) {
                stage.go(spread_of(page), cx);
            }
        });
    }

    fn on_stage(
        &mut self,
        _: &Entity<Stage>,
        event: &StageEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            StageEvent::Moved => {
                let spread = self.stage.read(cx).spread();
                session::remember_place(&self.book.id, spread, cx);
            }
            StageEvent::SelectionChanged | StageEvent::ModeChanged => {}
            StageEvent::Act(action) => self.act(*action, window, cx),
            StageEvent::Chosen(choice) => self.choose(*choice, window, cx),
            StageEvent::Edited { chapter, source, range, text } => {
                self.save_edit(chapter, source, range, text, window, cx);
            }
        }
        cx.notify();
    }

    fn save_edit(
        &mut self,
        chapter: &ChapterId,
        source: &Arc<str>,
        range: &Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The paragraph was found in this very text. If it changed since, putting the edit
        // back would damage it.
        if self.chapters.get(chapter) != Some(source) {
            report(&Error::Busy, window, cx);
            return;
        }
        let content = layout::splice(source, range, text);
        self.save_chapter(chapter.clone(), content, window, cx);
    }

    /// Saves a chapter written by the author.
    fn save_chapter(
        &mut self,
        chapter: ChapterId,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let services = services(cx);
        if services.is_busy(&self.book.id) {
            report(&Error::Busy, window, cx);
            return;
        }
        if let Err(error) = services.library.write_chapter(&self.book.id, &chapter, &content) {
            report(&error, window, cx);
            return;
        }
        self.chapters.insert(chapter, content.into());
        self.compose(cx);
        self.reload(cx);
    }

    /// Reads the book again. Only the latest request counts.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.reloads += 1;
        let number = self.reloads;
        let services = services(cx);
        let id = self.book.id.clone();
        let loaded = cx.background_spawn(async move { Loaded::read(&services.library, &id) });
        cx.spawn(async move |this, cx| {
            let loaded = loaded.await;
            let _ = this.update(cx, |this, cx| {
                if this.reloads != number {
                    return;
                }
                match loaded {
                    Ok(loaded) => this.show(loaded, cx),
                    Err(error) => tracing::error!(%error, "the book could not be read again"),
                }
            });
        })
        .detach();
    }

    fn show(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        let Loaded { book, chapters, context, conversation } = loaded;
        self.book = book;
        self.chapters = chapters;
        self.context = context;
        self.conversation = conversation;
        if let Some(run) = &mut self.run {
            run.progress.draft.take_if(|draft| draft.saved);
        }
        let summary = self.book.summary();
        self.stage.update(cx, |stage, cx| stage.set_summary(summary, cx));
        self.talk_scroll.scroll_to_bottom();
        self.compose(cx);
        cx.notify();
    }

    // ---- Agents ----------------------------------------------------------------------

    fn act(&mut self, action: PassageAction, window: &mut Window, cx: &mut Context<Self>) {
        let (prompt, skill) = match action {
            PassageAction::Ask => {
                self.prompt.update(cx, |prompt, cx| prompt.focus(window, cx));
                return;
            }
            PassageAction::Rewrite => (tr!("prompt.rewrite"), "revise-passage"),
            PassageAction::Expand => (tr!("prompt.expand"), "revise-passage"),
            PassageAction::Shorten => (tr!("prompt.shorten"), "revise-passage"),
            PassageAction::Illustrate => (tr!("prompt.illustrate"), "illustrate"),
        };
        self.start(prompt.into(), Some(skill.into()), window, cx);
    }

    /// Does what the author chose on the closing page.
    fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        let Some((prompt, skill)) = choice.request(self.book.details.division) else {
            self.set_finished(choice == Choice::Finish, window, cx);
            return;
        };
        if self.start(prompt.into(), Some(skill.into()), window, cx) {
            if let Some(run) = &mut self.run {
                run.choice = Some(choice);
            }
            self.compose(cx);
        }
    }

    fn set_finished(&mut self, finished: bool, window: &mut Window, cx: &mut Context<Self>) {
        let services = services(cx);
        let result = if services.is_busy(&self.book.id) {
            Err(Error::Busy)
        } else {
            services.library.set_finished(&self.book.id, finished)
        };
        match result {
            Ok(()) => self.reload(cx),
            Err(error) => report(&error, window, cx),
        }
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.prompt.read(cx).value().trim().to_owned();
        if text.is_empty() || self.run.is_some() {
            return;
        }
        if self.start(text, self.skill.clone(), window, cx) {
            self.skill = None;
            self.prompt.update(cx, |prompt, cx| prompt.set_value("", window, cx));
        }
    }

    /// Has the AI complete a book that was just created: title, characters, first pages
    /// and cover. Can be asked again as long as nothing is written.
    pub fn begin(&mut self, idea: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut prompt = String::from(tr!("prompt.begin"));
        if !idea.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(idea);
        }
        self.start(prompt, Some(START_BOOK.into()), window, cx);
    }

    /// Whether not a word of the book is written.
    fn is_unwritten(&self) -> bool {
        self.book.chapters.iter().all(|chapter| chapter.word_count == 0)
    }

    fn start(
        &mut self,
        prompt: String,
        skill: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.stage.update(cx, |stage, cx| stage.commit_edit(cx));
        if let Some(editor) = &self.manuscript {
            editor.update(cx, |editor, cx| editor.save(window, cx));
        }
        let services = services(cx);
        let guard = match services.begin_run(&self.book.id) {
            Ok(guard) => guard,
            Err(error) => {
                report(&error, window, cx);
                return false;
            }
        };
        let selected = self.stage.read(cx).selection().cloned();
        let chapter = selected.as_ref().map(|s| s.chapter).or_else(|| self.current_chapter(cx));
        let request = RunRequest {
            book: self.book.id.clone(),
            prompt: prompt.clone(),
            chapter: chapter.and_then(|index| Some(self.book.chapters.get(index)?.id.clone())),
            surroundings: self.stage.read(cx).surroundings(),
            selection: self.stage.read(cx).selected_text().map(str::to_owned),
            skill,
        };
        let ai = settings(cx).ai.clone();
        let task = writer::start(&services, guard, request, ai, cx, Self::on_agent);
        self.run = Some(Run {
            progress: Progress::new(prompt),
            followed: None,
            wrote: false,
            choice: None,
            _task: task,
        });
        self.failure = None;
        self.reply = false;
        self.talk_open = true;
        self.talk_scroll.scroll_to_bottom();
        self.stage.update(cx, |stage, cx| {
            stage.clear_selection(cx);
            stage.set_locked(true, cx);
        });
        cx.notify();
        true
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        services(cx).cancel_run(&self.book.id);
    }

    fn on_agent(&mut self, events: Vec<AgentEvent>, cx: &mut Context<Self>) {
        for event in events {
            let Some(run) = &mut self.run else { return };
            match run.progress.apply(event) {
                Reaction::None => {}
                Reaction::Compose => {
                    // The pages are worth more than the conversation while they fill up.
                    if run.progress.draft.is_some() && !std::mem::replace(&mut run.wrote, true) {
                        self.talk_open = false;
                    }
                    self.compose(cx);
                }
                Reaction::Reload => self.reload(cx),
                Reaction::End(outcome) => {
                    // After writing, a line is enough: the text is what the author wants to see.
                    let run = self.run.take();
                    let ended = run.as_ref().is_some_and(|run| {
                        run.choice == Some(Choice::End) && run.progress.has_written()
                    });
                    if ended && outcome == (Outcome::Finished { step_limit_reached: false }) {
                        let finished = services(cx).library.set_finished(&self.book.id, true);
                        if let Err(error) = finished {
                            tracing::warn!(%error, "the book could not be marked as finished");
                        }
                    }
                    let wrote = run.is_some_and(|run| run.wrote);
                    self.reply = wrote && matches!(outcome, Outcome::Finished { .. });
                    self.talk_open |= !self.reply;
                    self.failure = match outcome {
                        Outcome::Finished { step_limit_reached: false } | Outcome::Cancelled => {
                            None
                        }
                        other => Some(other),
                    };
                    self.stage.update(cx, |stage, cx| stage.set_locked(false, cx));
                    self.reload(cx);
                }
            }
        }
        self.talk_scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Puts the book back as it was before an agent changed it.
    fn restore(&mut self, checkpoint: &CheckpointId, window: &mut Window, cx: &mut Context<Self>) {
        let services = services(cx);
        if services.is_busy(&self.book.id) {
            report(&Error::Busy, window, cx);
            return;
        }
        match services.library.restore(&self.book.id, checkpoint) {
            Ok(_) => {
                self.failure = None;
                self.reload(cx);
                inform(tr!("talk.undone"), window, cx);
            }
            Err(error) => report(&error, window, cx),
        }
    }

    // ---- Forms and menus -------------------------------------------------------------

    pub fn edit_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = cx.new(|cx| BookForm::new(&self.book, window, cx));
        self.form = vec![cx.subscribe(&form, |this, _, _: &Saved<BookId>, cx| this.reload(cx))];
        open_form(form, tr!("form.edit_book"), tr!("common.save"), 640.0, window, cx);
    }

    pub fn edit_chapter(
        &mut self,
        chapter: Option<&ChapterMeta>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, confirm) = match chapter {
            Some(_) => (tr!("form.edit_chapter"), tr!("common.save")),
            None => (tr!("form.new_chapter"), tr!("common.add")),
        };
        let form = cx.new(|cx| ChapterForm::new(self.book.id.clone(), chapter, window, cx));
        self.form = vec![cx.subscribe(&form, |this, _, _: &Saved<ChapterId>, cx| this.reload(cx))];
        open_form(form, title, confirm, 520.0, window, cx);
    }

    fn is_editing(&self, cx: &gpui::App) -> bool {
        self.manuscript.is_none() && self.stage.read(cx).is_edit_mode()
    }

    fn toggle_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.book.chapters.is_empty() {
            self.edit_chapter(None, window, cx);
            return;
        }
        let on = !self.is_editing(cx);
        if self.manuscript.is_some() {
            self.toggle_manuscript(window, cx);
        }
        self.stage.update(cx, |stage, cx| {
            stage.set_edit_mode(on, cx);
            window.focus(stage.focus_handle(), cx);
        });
        cx.notify();
    }

    fn toggle_manuscript(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self.manuscript.take() {
            editor.update(cx, |editor, cx| editor.save(window, cx));
            self.stage.update(cx, |stage, cx| window.focus(stage.focus_handle(), cx));
            cx.notify();
            return;
        }
        let index = self.current_chapter(cx).unwrap_or(0);
        let Some(chapter) = self.book.chapters.get(index) else {
            self.edit_chapter(None, window, cx);
            return;
        };
        self.stage.update(cx, |stage, cx| stage.commit_edit(cx));
        let content = self.chapters.get(&chapter.id).cloned().unwrap_or_default();
        let (id, title) = (chapter.id.clone(), chapter.title.clone());
        let editor = cx.new(|cx| ManuscriptEditor::new(id, title, content, window, cx));
        self._subscriptions.push(cx.subscribe_in(
            &editor,
            window,
            |this, _, saved: &manuscript::Written, window, cx| {
                this.save_chapter(saved.chapter.clone(), saved.content.clone(), window, cx);
            },
        ));
        self.manuscript = Some(editor);
        cx.notify();
    }

    fn import_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr!("cover.choose")),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let bytes = cx.background_spawn(async move { std::fs::read(path) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let result = bytes.map_err(Error::storage).and_then(|bytes| {
                    let library = &services(cx).library;
                    let image = library.add_image(&this.book.id, &bytes, "", "")?;
                    library.set_cover(&this.book.id, Some(image.id), None)
                });
                match result {
                    Ok(_) => this.reload(cx),
                    Err(error) => report(&error, window, cx),
                }
            });
        })
        .detach();
    }

    fn remove_cover_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match services(cx).library.set_cover(&self.book.id, None, None) {
            Ok(_) => self.reload(cx),
            Err(error) => report(&error, window, cx),
        }
    }

    /// Fills the window's top bar.
    pub fn top_bar(&self, bar: TopBar, cx: &mut Context<Self>) -> TopBar {
        let running = self.is_running();
        let view = cx.entity();
        let has_picture = self.book.cover.image.is_some();
        let menu = icon_button("book-menu", IconName::Ellipsis, tr!("book.menu"))
            .dropdown_menu_with_anchor(gpui::Anchor::TopRight, move |menu, _, _| {
                let item =
                    |label,
                     icon: IconName,
                     action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                        let view = view.clone();
                        PopupMenuItem::new(label).icon(Icon::new(icon)).on_click(
                            move |_, window, cx| {
                                view.update(cx, |view, cx| action(view, window, cx));
                            },
                        )
                    };
                menu.item(item(tr!("form.edit_book"), IconName::Pencil, Self::edit_details))
                    .separator()
                    .item(
                        item(tr!("cover.generate"), IconName::WandSparkles, |this, window, cx| {
                            let prompt = tr!("prompt.cover").into();
                            this.start(prompt, Some("illustrate".into()), window, cx);
                        })
                        .disabled(running),
                    )
                    .item(
                        item(tr!("cover.import"), IconName::Image, Self::import_cover)
                            .disabled(running),
                    )
                    .item(
                        item(tr!("cover.remove"), IconName::X, Self::remove_cover_picture)
                            .disabled(running || !has_picture),
                    )
            });
        bar.left(
            icon_button("back", IconName::Library, tr!("shell.library"))
                .on_click(|_, window, cx| navigate(Destination::Library, window, cx)),
        )
        .left(toggle_button(
            icon_button("contents", IconName::PanelLeft, tr!("contents.title")).on_click(
                cx.listener(|this, _, _, cx| {
                    this.contents_open = !this.contents_open;
                    cx.notify();
                }),
            ),
            self.contents_open,
        ))
        .right(toggle_button(
            icon_button("edit", IconName::SquarePen, tr!("book.edit"))
                .disabled(running)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_editing(window, cx))),
            !running && self.is_editing(cx),
        ))
        .right(toggle_button(
            icon_button("manuscript", IconName::Scroll, tr!("book.manuscript"))
                .disabled(running)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_manuscript(window, cx))),
            self.manuscript.is_some(),
        ))
        .right(menu)
        .right(toggle_button(
            icon_button("context", IconName::PanelRight, tr!("context.title")).on_click(
                cx.listener(|this, _, _, cx| {
                    this.context_open = !this.context_open;
                    this.context_revealed &= !this.context_open;
                    cx.notify();
                }),
            ),
            self.context_open,
        ))
    }

    pub fn title(&self) -> SharedString {
        self.book.details.title.clone().into()
    }

    /// Saves what is being typed. Called before the view goes away.
    pub fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage.update(cx, |stage, cx| stage.commit_edit(cx));
        if let Some(editor) = &self.manuscript {
            editor.update(cx, |editor, cx| editor.save(window, cx));
        }
    }
}

impl Focusable for BookView {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.stage.read(cx).focus_handle().clone()
    }
}

impl Render for BookView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.tokens();
        let contents = self.render_contents(window, cx).into_any_element();
        let context = self.render_context(window, cx).into_any_element();
        let middle = match &self.manuscript {
            Some(editor) => editor.clone().into_any_element(),
            None => self.stage.clone().into_any_element(),
        };
        h_flex()
            .size_full()
            .items_start()
            .bg(t.base)
            .child(SidePanel::left("contents-panel", px(272.0), contents).open(self.contents_open))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .child(div().flex_1().min_h_0().w_full().child(middle))
                    .child(self.render_prompt(window, cx)),
            )
            .child(SidePanel::right("context-panel", px(312.0), context).open(self.context_open))
    }
}
