//! Reading and writing one book.

mod auto;
pub mod beginning;
mod cast;
mod closing;
mod contents;
mod context;
mod edges;
mod editing;
mod export;
pub mod forms;
mod layout;
mod manuscript;
mod portraits;
pub mod prompt;
mod remarks;
pub mod stage;
mod talk;
mod writer;

use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use bookmark_agent::{
    AgentEvent, END_STORY, OFFER_SKILL, REVIEW_SKILL, RunRequest, START_BOOK, SkillInfo,
};
use bookmark_core::{
    Error, Library, Result,
    attachment::Attachment,
    book::{Book, BookSummary, ChapterMeta},
    context::ContextEntry,
    conversation::ConversationEntry,
    id::{BookId, ChapterId, CheckpointId},
    review::Correction,
    settings::{AiSettings, Reader},
};
use bookmark_ui::{
    ActiveTokens as _, IconName, SidePanel, TopBar, icon_button, landmark, toggle_button,
};
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Pixels, Render, SharedString, Size, Styled as _,
    Subscription, Task, Window, actions, div, prelude::FluentBuilder as _, px, size,
};
use gpui_component::{
    Disableable as _, Icon, h_flex,
    input::{InputEvent, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};

pub use self::export::{Format, export};
use self::{
    closing::{Choice, Closing},
    edges::Edges,
    forms::{BookForm, ChapterForm, Saved},
    layout::{Composer, Manuscript},
    manuscript::ManuscriptEditor,
    portraits::Portraits,
    stage::{PassageAction, Stage, StageEvent, resize_text},
    writer::{Outcome, Progress, Reaction},
};
use crate::{
    dialogs::{inform, open_form, report},
    files::{Files, takes_files},
    preferences::{Preferences, book_style, full_style, scroll_style, settings},
    services::{RunGuard, services},
    session::{self, Place},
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

struct Run {
    progress: Progress,
    /// Where the pages were last turned to, to stop following once the author leaves it.
    followed: Option<i32>,
    /// Whether text has appeared on the pages.
    wrote: bool,
    /// What was chosen on the closing page, when the run comes from there.
    choice: Option<Choice>,
    /// Whether directions are looked for once a chapter is written.
    offers: bool,
    /// The chapter to read again, when nothing else was asked for.
    rereads: Option<ChapterId>,
    /// Whether it writes the next pages of a story that goes on by itself.
    ahead: bool,
    _task: Task<()>,
}

impl Run {
    /// What the closing page says is being done. Once the text is there, all that is left
    /// is to look for directions.
    fn doing(&self) -> Option<Choice> {
        match self.choice? {
            Choice::Continue | Choice::Follow(_) if self.offers && self.progress.has_written() => {
                Some(Choice::Offer)
            }
            choice => Some(choice),
        }
    }
}

/// What the right side shows. One at a time: they share its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Panel {
    /// Who is on the pages being read.
    Cast,
    Remarks,
    /// What is remembered about the story.
    Memory,
}

const CONTENTS_WIDTH: Pixels = px(272.0);
/// Shortest time between two layouts while the window changes its size.
const FITTING: Duration = Duration::from_millis(170);

impl Panel {
    fn width(self) -> Pixels {
        match self {
            Panel::Remarks => px(340.0),
            Panel::Cast | Panel::Memory => px(312.0),
        }
    }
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
    /// Waits for the width of the text to settle.
    fitting: Option<Task<()>>,
    fitted: Option<Instant>,
    /// Size of the window, and the panels that were open, when it was last drawn.
    window: Option<Size<Pixels>>,
    panels: (bool, Option<Panel>),
    opened: bool,
    /// Whether the book is on its way from the shelf, and has to stay closed.
    travelling: bool,
    reloads: usize,
    reloading: bool,
    /// Whether another view took its place while an agent finishes its work.
    away: bool,
    /// Why a story that goes on by itself has stopped.
    stalled: Option<Outcome>,
    /// Whether the author has just asked for more, however much there is left to read.
    eager: bool,
    /// Whether the prompt is to be sent once the next pages have stopped being written.
    sends: bool,
    /// What to go back to once the next pages have stopped being written.
    undoing: Option<CheckpointId>,

    edges: Edges,
    contents_open: bool,
    /// None whenever a book is opened: the memory may tell what the reader does not know yet.
    panel: Option<Panel>,
    /// Whether the author chose to see it in spite of the warning. Asked again each time.
    context_revealed: bool,
    portraits: Entity<Portraits>,
    asking: cast::Asking,
    /// The chapter a second reader was just asked to read, to say so if it has no remark.
    reread: Option<ChapterId>,
    /// The last remark accepted, to take it back.
    correction: Option<Correction>,
    talk_open: bool,
    manuscript: Option<Entity<ManuscriptEditor>>,

    prompt: Entity<TextareaState>,
    /// What goes with the next request.
    files: Entity<Files>,
    /// What the empty prompt says now.
    placeholder: SharedString,
    /// Skill chosen by the author, or `None` to let the agent decide.
    skill: Option<String>,
    run: Option<Run>,
    /// Whether to show the last answer while the conversation is closed.
    reply: bool,
    talk_scroll: gpui::ScrollHandle,
    /// Whether the conversation stays at its end as it grows. Somebody who reads or selects
    /// what is above is not taken away from it.
    talk_follows: bool,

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
        let portraits = cx.new(|cx| Portraits::new(book.id.clone(), &context, cx));
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(tr!("prompt.placeholder"))
        });
        let files = cx.new(Files::new);
        let subscriptions =
            vec![
                cx.observe(&files, |_, _, cx| cx.notify()),
                cx.subscribe_in(&stage, window, Self::on_stage),
                cx.observe(&portraits, |_, _, cx| cx.notify()),
                cx.subscribe(&portraits, |this, _, _: &portraits::Changed, cx| this.reload(cx)),
                cx.subscribe_in(&prompt, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }
                }),
                cx.observe_global::<Preferences>(|this, cx| {
                    this.compose(cx);
                    this.stage.update(cx, |stage, cx| stage.refresh(cx));
                }),
            ];
        let mut view = Self {
            skills: services.skills().infos(),
            panel: None,
            context_revealed: false,
            portraits,
            asking: cast::Asking::default(),
            reread: None,
            correction: None,
            edges: Edges::new(),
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
            fitting: None,
            fitted: None,
            window: None,
            panels: (false, None),
            opened: false,
            travelling: false,
            reloads: 0,
            reloading: false,
            away: false,
            stalled: None,
            undoing: None,
            eager: false,
            sends: false,
            prompt,
            files,
            placeholder: SharedString::default(),
            skill: None,
            run: None,
            reply: false,
            talk_scroll: gpui::ScrollHandle::new(),
            talk_follows: true,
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
        self.stage.read(cx).chapter()
    }

    // ---- Pages -----------------------------------------------------------------------

    fn manuscript_text(&self) -> Manuscript {
        let draft = self.run.as_ref().and_then(|run| run.progress.draft.as_ref());
        // The text being written takes the place of the page that asked for it.
        let chapters = self.book.printed_chapters();
        let last = chapters.last().map(|chapter| &chapter.id);
        let closing = if draft.is_some_and(|draft| Some(&draft.chapter) == last) {
            None
        } else {
            let doing = self.run.as_ref().and_then(Run::doing);
            let goes_on = self.book.auto.on && self.stalled.is_none();
            Closing::of(&self.book, doing.or(goes_on.then_some(Choice::Auto)))
        };
        Manuscript::of(&self.book, closing, |index| {
            let id = &chapters[index].id;
            let saved = self.chapters.get(id).cloned().unwrap_or_default();
            match draft.filter(|draft| &draft.chapter == id) {
                Some(draft) => draft.over(&saved),
                None => saved,
            }
        })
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
        let settings = settings(cx);
        let room = self.text_room(cx);
        let details = &self.book.details;
        let style = match settings.book.reader {
            Reader::Book => book_style(settings, details),
            Reader::Scroll => scroll_style(settings, details, f32::from(room.width)),
            Reader::Full => full_style(settings, details, room),
        };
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
                    let before = this.stage.read(cx).position();
                    this.stage.update(cx, |stage, cx| stage.set_layout(Arc::new(layout), cx));
                    let after = this.stage.read(cx).position();
                    // The page being followed may have moved with the text before it.
                    if let Some(run) = &mut this.run
                        && run.followed == Some(before)
                    {
                        run.followed = Some(after);
                    }
                    this.open_once(cx);
                    this.follow(cx);
                }
                if std::mem::take(&mut this.compose_again) {
                    this.compose(cx);
                } else {
                    this.stage.update(cx, |stage, cx| stage.set_outdated(false, cx));
                    this.keep_ahead(cx);
                    this.ask_about_cast(cx);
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
        self.away = false;
        (self.travelling, self.opened) = (true, false);
        self.stage.update(cx, |stage, cx| stage.arrive(cx));
    }

    /// The book is close enough to its place to open.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        (self.travelling, self.away) = (false, false);
        // Otherwise it opens as soon as its pages are laid out.
        if !self.stage.read(cx).layout().faces.is_empty()
            && !std::mem::replace(&mut self.opened, true)
        {
            let place = session::place(&self.book.id, cx).unwrap_or(Place::Page(0));
            self.stage.update(cx, |stage, cx| stage.open_at(&place, cx));
        }
    }

    /// The reader is gone: what is being done is finished, and nothing else begins.
    pub fn rest(&mut self) {
        self.away = true;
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
        let place = session::place(&self.book.id, cx).unwrap_or(Place::Page(0));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(260)).await;
            let _ = this.update(cx, |this, cx| {
                this.stage.update(cx, |stage, cx| stage.open_at(&place, cx));
            });
        })
        .detach();
    }

    /// Turns to the text being written, unless the author went to read something else.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if self.travelling || !settings(cx).book.follow_writing {
            return;
        }
        if self.book.auto.on {
            self.follow_beginning(cx);
            return;
        }
        let Some(run) = &mut self.run else { return };
        let Some(draft) = &run.progress.draft else { return };
        let stage = self.stage.read(cx);
        if run.followed.is_some_and(|position| position != stage.position()) {
            return;
        }
        let Some(chapter) = stage.layout().index_of(&draft.chapter) else { return };
        run.followed = Some(self.stage.update(cx, |stage, cx| {
            stage.go_to_end(chapter, cx);
            stage.position()
        }));
    }

    pub fn go_to_chapter(&mut self, index: usize, cx: &mut Context<Self>) {
        self.stage.update(cx, |stage, cx| {
            if let Some(page) = stage.layout().first_page(index) {
                stage.go_to_page(page, cx);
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
                let place = self.stage.read(cx).place();
                session::remember_place(&self.book.id, place, cx);
            }
            StageEvent::Resized => self.fit_text(cx),
            StageEvent::SelectionChanged | StageEvent::ModeChanged => {}
            StageEvent::Act(action) => self.act(*action, window, cx),
            StageEvent::Chosen(choice) => self.choose(*choice, window, cx),
            StageEvent::Edited { chapter, source, range, text } => {
                self.save_edit(chapter, source, range, text, window, cx);
            }
        }
        self.keep_ahead(cx);
        self.ask_about_cast(cx);
        cx.notify();
    }

    /// Room for the text, once the panels have finished moving.
    fn text_room(&self, cx: &gpui::App) -> Size<Pixels> {
        // Before the first frame nobody knows. It is laid out again if it was wrong.
        let measured = self.stage.read(cx).room().unwrap_or(size(px(1200.0), px(700.0)));
        let Some(window) = self.window else { return measured };
        let contents = if self.contents_open { CONTENTS_WIDTH } else { px(0.0) };
        let panel = self.panel.map_or(px(0.0), Panel::width);
        let height = if self.edges.whole { window.height } else { measured.height };
        size((window.width - contents - panel).max(px(320.0)), height)
    }

    /// Makes room for a panel as soon as it moves, so that the text changes only once.
    fn follow_room(&mut self, window: &Window, cx: &mut Context<Self>) {
        let panels = (self.contents_open, self.panel);
        self.window = Some(window.viewport_size());
        if std::mem::replace(&mut self.panels, panels) != panels
            && settings(cx).book.reader != Reader::Book
        {
            self.fitting = None;
            self.compose(cx);
        }
    }

    /// Lays a text that fills the window out again. While the window is being pulled, the
    /// text follows in steps, each long enough to be seen.
    fn fit_text(&mut self, cx: &mut Context<Self>) {
        if settings(cx).book.reader == Reader::Book || self.fitting.is_some() {
            return;
        }
        let since = self.fitted.map_or(FITTING, |fitted| fitted.elapsed());
        let wait = FITTING.saturating_sub(since);
        self.fitting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                (this.fitting, this.fitted) = (None, Some(Instant::now()));
                this.compose(cx);
            });
        }));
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
        self.reloading = true;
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
                this.reloading = false;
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
        self.meet_characters(cx);
        let summary = self.book.summary();
        self.stage.update(cx, |stage, cx| stage.set_summary(summary, cx));
        self.compose(cx);
        cx.notify();
    }

    /// Has new characters drawn. While the AI prepares a chapter it may still change them:
    /// they wait until it writes.
    fn meet_characters(&mut self, cx: &mut Context<Self>) {
        let ready = self.run.as_ref().is_none_or(|run| run.ahead || run.wrote);
        let entries = &self.context;
        self.portraits.update(cx, |portraits, cx| portraits.meet(entries, ready, cx));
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
        self.start(prompt.into(), Vec::new(), Some(skill.into()), window, cx);
    }

    /// Does what the author chose on the closing page.
    fn choose(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        if choice == Choice::Auto {
            self.go_auto(window, cx);
            return;
        }
        let Some((prompt, skill)) = choice.request(&self.book) else {
            self.set_finished(choice == Choice::Finish, window, cx);
            return;
        };
        if self.start(prompt.into(), Vec::new(), Some(skill.into()), window, cx) {
            if let Some(run) = &mut self.run {
                run.choice = Some(choice);
            }
            // Directions appear on the page, which the conversation would hide.
            self.talk_open &= choice != Choice::Offer;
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
        let files = self.files.read(cx);
        let (has_files, reads) = (!files.is_empty(), files.is_reading());
        if (text.is_empty() && !has_files) || reads || self.is_answering() {
            return;
        }
        // A story that goes on by itself is told what should happen, not what to do.
        let is_wish = self.book.auto.on
            && !has_files
            && self.skill.is_none()
            && self.stage.read(cx).selection().is_none();
        if !is_wish && self.is_writing_ahead() {
            self.sends = true;
            self.stop(cx);
            return;
        }
        let accepted = if is_wish {
            self.wish(&text, window, cx)
        } else {
            let kept = self.files.read(cx).keep(&services(cx).library, &self.book.id);
            let files = match kept {
                Ok(files) => files,
                Err(error) => {
                    report(&error, window, cx);
                    return;
                }
            };
            let text = if text.is_empty() { tr!("prompt.files").into() } else { text };
            self.start(text, files, self.skill.clone(), window, cx)
        };
        if accepted {
            self.skill = None;
            self.prompt.update(cx, |prompt, cx| prompt.set_value("", window, cx));
            self.files.update(cx, |files, cx| files.clear(cx));
        }
    }

    /// Sends what was waiting for the next pages to stop being written.
    fn send_when_free(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sends || self.run.is_some() {
            return;
        }
        if services(cx).is_busy(&self.book.id) {
            // It is putting its things away.
            window.request_animation_frame();
            return;
        }
        self.sends = false;
        cx.defer_in(window, |this, window, cx| this.send(window, cx));
    }

    /// Has the AI complete a book that was just created: title, characters, first pages
    /// and cover. Can be asked again as long as nothing is written.
    pub fn begin(
        &mut self,
        idea: &str,
        files: Vec<Attachment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut prompt = String::from(tr!("prompt.begin"));
        if !idea.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(idea);
        }
        self.portraits.update(cx, |portraits, _| portraits.begin());
        self.start(prompt, files, Some(START_BOOK.into()), window, cx);
    }

    /// Whether not a word of the book is written.
    fn is_unwritten(&self) -> bool {
        self.book.chapters.iter().all(|chapter| chapter.word_count == 0)
    }

    fn start(
        &mut self,
        prompt: String,
        files: Vec<Attachment>,
        skill: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.save_edits(window, cx);
        let selected = self.stage.read(cx).selection().cloned();
        let chapter = selected.as_ref().map(|s| s.chapter).or_else(|| self.current_chapter(cx));
        let request = RunRequest {
            book: self.book.id.clone(),
            prompt,
            chapter: chapter.and_then(|index| Some(self.book.chapters.get(index)?.id.clone())),
            surroundings: self.stage.read(cx).surroundings(),
            selection: self.stage.read(cx).selected_text().map(str::to_owned),
            skill,
            files,
        };
        self.ask(request, window, cx)
    }

    fn save_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stage.update(cx, |stage, cx| stage.commit_edit(cx));
        if let Some(editor) = &self.manuscript {
            editor.update(cx, |editor, cx| editor.save(window, cx));
        }
    }

    fn ask(&mut self, request: RunRequest, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let guard = match services(cx).begin_run(&self.book.id) {
            Ok(guard) => guard,
            Err(error) => {
                report(&error, window, cx);
                return false;
            }
        };
        let mut ai = settings(cx).ai.clone();
        // Nobody stops at a crossroads while the story goes on by itself.
        ai.offer_directions &= !self.book.auto.on;
        self.launch(guard, request, ai, cx);
        self.reply = false;
        self.talk_open = true;
        self.talk_follows = true;
        self.stage.update(cx, |stage, cx| stage.clear_selection(cx));
        cx.notify();
        true
    }

    fn launch(
        &mut self,
        guard: RunGuard,
        request: RunRequest,
        ai: AiSettings,
        cx: &mut Context<Self>,
    ) {
        let services = services(cx);
        let progress = Progress::new(request.prompt.clone(), request.files.clone());
        let offers = ai.offer_directions;
        let rereads = (request.skill.as_deref() == Some(REVIEW_SKILL))
            .then(|| request.chapter.clone())
            .flatten();
        let task = writer::start(&services, guard, request, ai, cx, Self::on_agent);
        self.run = Some(Run {
            progress,
            followed: None,
            wrote: false,
            choice: None,
            offers,
            rereads,
            ahead: false,
            _task: task,
        });
        self.stage.update(cx, |stage, cx| stage.set_locked(true, cx));
    }

    /// Sends the last request again. What came out of it is taken back first.
    fn try_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((asked, answer)) = talk::last_turn(&self.conversation) else { return };
        let (asked, answer) = (asked.clone(), answer.clone());
        self.save_edits(window, cx);
        let services = services(cx);
        let ready = if services.is_busy(&self.book.id) {
            Err(Error::Busy)
        } else if answer.undone {
            Ok(())
        } else if let Some(checkpoint) = talk::undoable(&answer) {
            services.library.restore(&self.book.id, checkpoint).map(drop)
        } else {
            services.library.forget_last_turn(&self.book.id)
        };
        if let Err(error) = ready {
            report(&error, window, cx);
            return;
        }
        let subject = asked.subject.unwrap_or_default();
        let choice = match subject.skill.as_deref() {
            Some(END_STORY) => Some(Choice::End),
            Some(OFFER_SKILL) => Some(Choice::Offer),
            _ => None,
        };
        if subject.skill.as_deref() == Some(START_BOOK) {
            self.portraits.update(cx, |portraits, _| portraits.begin());
        }
        let request = RunRequest {
            book: self.book.id.clone(),
            prompt: asked.text,
            chapter: subject.chapter,
            selection: subject.selection,
            surroundings: subject.surroundings,
            skill: subject.skill,
            files: subject.files,
        };
        if self.ask(request, window, cx)
            && let Some(run) = &mut self.run
        {
            run.choice = choice;
        }
        self.reload(cx);
    }

    /// Puts an earlier request back in the prompt, to change it before it is sent.
    fn edit_request(
        &mut self,
        asked: &ConversationEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let skill = asked.subject.as_ref().and_then(|subject| subject.skill.clone());
        self.skill = skill.filter(|name| self.skills.iter().any(|skill| skill.name == *name));
        self.prompt.update(cx, |prompt, cx| {
            prompt.set_value(asked.text.clone(), window, cx);
            prompt.focus(window, cx);
        });
        let book = self.book.id.clone();
        self.files.update(cx, |files, cx| files.put_back(&book, asked.files(), cx));
        cx.notify();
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
                    if !run.ahead
                        && run.progress.draft.is_some()
                        && !std::mem::replace(&mut run.wrote, true)
                    {
                        self.talk_open = false;
                        self.portraits.update(cx, |portraits, cx| portraits.go_on(cx));
                    }
                    self.compose(cx);
                }
                Reaction::Reload => self.reload(cx),
                Reaction::End(outcome) if run.ahead => {
                    self.run = None;
                    self.finish_ahead(outcome, cx);
                }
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
                    let offered = run.as_ref().is_some_and(|run| {
                        run.choice == Some(Choice::Offer) && run.progress.has_offered()
                    });
                    let reread = run.as_ref().and_then(|run| run.rereads.clone());
                    let wrote = run.is_some_and(|run| run.wrote);
                    self.reply = wrote && matches!(outcome, Outcome::Finished { .. });
                    let finished = matches!(outcome, Outcome::Finished { .. });
                    self.talk_open |= !self.reply && !((offered || reread.is_some()) && finished);
                    if reread.is_some() && finished {
                        self.show_panel(Some(Panel::Remarks), cx);
                        self.reread = reread;
                    }
                    if self.book.auto.on && !finished {
                        self.stalled = Some(outcome.clone());
                    }
                    self.show_prompt(cx);
                    self.stage.update(cx, |stage, cx| stage.set_locked(false, cx));
                    self.reload(cx);
                }
            }
        }
        cx.notify();
    }

    /// Puts the book back as it was before an agent changed it, or as the agent had left it.
    fn restore(&mut self, checkpoint: &CheckpointId, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_writing_ahead() {
            self.undoing = Some(checkpoint.clone());
            self.stop(cx);
            return;
        }
        let services = services(cx);
        if services.is_busy(&self.book.id) {
            report(&Error::Busy, window, cx);
            return;
        }
        match services.library.restore(&self.book.id, checkpoint) {
            Ok(_) => {
                let mut turns = self.conversation.iter();
                let redo = turns.any(|e| e.undone && e.checkpoint.as_ref() == Some(checkpoint));
                self.reload(cx);
                inform(if redo { tr!("talk.redone") } else { tr!("talk.undone") }, window, cx);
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
        if on && self.is_writing_ahead() {
            // It stops at its last sentence, and goes on after the edits.
            self.stop(cx);
        }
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
            self.keep_ahead(cx);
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

    fn toggle_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.show_panel((self.panel != Some(panel)).then_some(panel), cx);
    }

    fn show_panel(&mut self, panel: Option<Panel>, cx: &mut Context<Self>) {
        if self.panel == panel {
            return;
        }
        if self.panel == Some(Panel::Remarks) {
            self.leave_remarks(cx);
        }
        // The warning comes back each time.
        self.context_revealed = false;
        self.panel = panel;
        self.ask_about_cast(cx);
        cx.notify();
    }

    fn export(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        // What is being typed is part of the book.
        self.flush(window, cx);
        export(&self.book.summary(), format, window, cx);
    }

    /// Fills the window's top bar.
    pub fn top_bar(&self, bar: TopBar, cx: &mut Context<Self>) -> TopBar {
        let running = self.is_running();
        let view = cx.entity();
        let has_picture = self.book.cover.image.is_some();
        let unwritten = self.is_unwritten();
        let remarks = self.book.open_remarks().count();
        let reader = settings(cx).book.reader;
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
                        item(tr!("export.epub"), IconName::BookDown, |this, window, cx| {
                            this.export(Format::Epub, window, cx);
                        })
                        .disabled(running || unwritten),
                    )
                    .item(
                        item(tr!("export.pdf"), IconName::Printer, |this, window, cx| {
                            this.export(Format::Pdf, window, cx);
                        })
                        .disabled(running || unwritten),
                    )
                    .separator()
                    .item(
                        item(tr!("cover.generate"), IconName::WandSparkles, |this, window, cx| {
                            let prompt = tr!("prompt.cover").into();
                            this.start(prompt, Vec::new(), Some("illustrate".into()), window, cx);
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
        bar.left(landmark(
            "back",
            icon_button("back", IconName::Library, tr!("shell.library"))
                .on_click(|_, window, cx| navigate(Destination::Library, window, cx)),
        ))
        .left(landmark(
            "contents",
            toggle_button(
                icon_button("contents", IconName::PanelLeft, tr!("contents.title")).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.contents_open = !this.contents_open;
                        cx.notify();
                    }),
                ),
                self.contents_open,
            ),
        ))
        .when(reader != Reader::Book && self.manuscript.is_none(), |bar| {
            let size = |id, icon, label, larger| {
                icon_button(id, icon, label).on_click(move |_, _, cx| resize_text(larger, cx))
            };
            bar.right(size("smaller", IconName::AArrowDown, tr!("book.smaller"), false))
                .right(size("larger", IconName::AArrowUp, tr!("book.larger"), true))
        })
        .right(landmark(
            "scroll",
            toggle_button(
                icon_button("scroll", IconName::GalleryVertical, tr!("book.scroll")).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.read_as(Reader::Scroll, window, cx);
                    }),
                ),
                reader == Reader::Scroll,
            ),
        ))
        .right(landmark(
            "full",
            toggle_button(
                icon_button("full", IconName::Fullscreen, tr!("book.full")).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.read_as(Reader::Full, window, cx);
                    },
                )),
                reader == Reader::Full,
            ),
        ))
        .right(landmark(
            "edit",
            toggle_button(
                icon_button("edit", IconName::SquarePen, tr!("book.edit"))
                    .disabled(self.is_answering())
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_editing(window, cx))),
                !self.is_answering() && self.is_editing(cx),
            ),
        ))
        .right(toggle_button(
            icon_button("manuscript", IconName::Scroll, tr!("book.manuscript"))
                .disabled(running)
                .on_click(cx.listener(|this, _, window, cx| this.toggle_manuscript(window, cx))),
            self.manuscript.is_some(),
        ))
        .right(menu)
        .right(landmark(
            "remarks",
            toggle_button(
                icon_button("remarks", IconName::Glasses, tr!("remarks.title"))
                    .when(remarks > 0, |this| this.label(remarks.to_string()))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_panel(Panel::Remarks, cx))),
                self.panel == Some(Panel::Remarks),
            ),
        ))
        .right(landmark(
            "cast",
            toggle_button(
                icon_button("cast", IconName::Users, tr!("cast.title"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_panel(Panel::Cast, cx))),
                self.panel == Some(Panel::Cast),
            ),
        ))
        .right(landmark(
            "context",
            toggle_button(
                icon_button("context", IconName::PanelRight, tr!("context.title"))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_panel(Panel::Memory, cx))),
                self.panel == Some(Panel::Memory),
            ),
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

actions!(book, [FullScreen, StepBack]);

pub const KEY_CONTEXT: &str = "Book";

impl Focusable for BookView {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.stage.read(cx).focus_handle().clone()
    }
}

impl Render for BookView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_room(window, cx);
        self.send_when_free(window, cx);
        let t = cx.tokens();
        let contents = self.render_contents(window, cx).into_any_element();
        let context = self.render_context(window, cx).into_any_element();
        let remarks = self.render_remarks(cx).into_any_element();
        let cast = self.render_cast(window, cx).into_any_element();
        let shown = self.panel;
        let shows = |panel| shown == Some(panel);
        let middle = match &self.manuscript {
            Some(editor) => editor.clone().into_any_element(),
            None => self.stage.clone().into_any_element(),
        };
        let contents =
            SidePanel::left("contents-panel", CONTENTS_WIDTH, contents).open(self.contents_open);
        let panels = [
            SidePanel::right("remarks-panel", Panel::Remarks.width(), remarks)
                .open(shows(Panel::Remarks)),
            SidePanel::right("cast-panel", Panel::Cast.width(), cast).open(shows(Panel::Cast)),
            SidePanel::right("context-panel", Panel::Memory.width(), context)
                .open(shows(Panel::Memory)),
        ];
        let view = h_flex()
            .id("book")
            .key_context(KEY_CONTEXT)
            .size_full()
            .items_start()
            .bg(t.base)
            .on_action(cx.listener(|this, _: &FullScreen, window, cx| {
                this.read_as(Reader::Full, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StepBack, window, cx| this.step_back(window, cx)));
        let whole = self.edges.whole;
        // Alone in the window, the pages also take the place of the prompt, which comes over
        // them. They leave room for the panels, or these would hide the text.
        let seen = self.prompt_seen();
        let prompt = (seen > 0.0).then(|| self.render_prompt(window, cx));
        let prompt_text = self.prompt.clone();
        let dropped = move |window: &mut Window, cx: &mut gpui::App| {
            prompt_text.update(cx, |prompt, cx| prompt.focus(window, cx));
        };
        let view = view
            .when(whole, |this| this.on_mouse_move(cx.listener(Self::point_at_edges)))
            .child(contents)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .child(div().flex_1().min_h_0().w_full().child(middle))
                    .children(prompt.map(|prompt| {
                        div()
                            .when(whole, |this| {
                                let below = px(-28.0 * (1.0 - seen));
                                this.absolute().left_0().right_0().bottom(below).opacity(seen)
                            })
                            .child(prompt)
                    })),
            )
            .children(panels);
        takes_files(view, &self.files, dropped, cx)
    }
}
