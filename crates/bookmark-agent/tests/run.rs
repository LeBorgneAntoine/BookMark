//! Whole runs, with a scripted model and real files.

// Helpers outside test functions are not covered by `allow-unwrap-in-tests`.
#![allow(clippy::unwrap_used)]

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use bookmark_agent::{
    Agent, AgentEvent, RunRequest, START_BOOK, SkillRegistry,
    events::{Change, ProseMode},
};
use bookmark_core::{
    Error, Library, Result,
    ai::{
        ChatRequest, Completion, FinishReason, GeneratedImage, ImageModel, ImageRequest, Message,
        SearchAnswer, SearchRequest, Source, StreamEvent, StreamSink, TextModel, ToolCall, Usage,
        WebSearch,
    },
    book::{Book, BookDetails, Division},
    context::ContextKind,
    ports::ExpenseStore,
    settings::AiSettings,
    spending::Expense,
};
use bookmark_storage::FileBookStore;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

fn paid(cost: f64) -> Usage {
    Usage { input_tokens: 1000, output_tokens: 100, cost, ..Default::default() }
}

#[derive(Default)]
struct Expenses(Mutex<Vec<Expense>>);

impl ExpenseStore for Expenses {
    fn load(&self) -> Result<Vec<Expense>> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn add(&self, expenses: &[Expense]) -> Result<()> {
        self.0.lock().unwrap().extend_from_slice(expenses);
        Ok(())
    }
}

enum Turn {
    Say(&'static str),
    Call(Vec<(&'static str, Value)>),
    /// Streams part of a tool call's arguments, then waits forever.
    Hang(&'static str, &'static str),
    /// The same, but the provider stops at its output limit.
    CutOff(&'static str, &'static str),
    Fail(fn() -> Error),
}

#[derive(Default)]
struct Script {
    turns: Mutex<VecDeque<Turn>>,
    requests: Mutex<Vec<ChatRequest>>,
}

#[async_trait]
impl TextModel for Script {
    async fn complete(&self, request: ChatRequest, sink: StreamSink<'_>) -> Result<Completion> {
        self.requests.lock().unwrap().push(request);
        let turn = self.turns.lock().unwrap().pop_front().expect("unexpected model call");
        let mut completion = Completion { usage: paid(0.01), ..Default::default() };
        match turn {
            Turn::Say(text) => {
                sink(StreamEvent::Text(text.into()));
                completion.text = text.into();
            }
            Turn::Call(calls) => {
                completion.finish = FinishReason::ToolCalls;
                for (index, (name, args)) in calls.into_iter().enumerate() {
                    let arguments = args.to_string();
                    start(sink, index, name, &arguments);
                    completion.tool_calls.push(ToolCall {
                        id: format!("call-{index}"),
                        name: name.into(),
                        arguments,
                    });
                }
            }
            Turn::Hang(name, partial) => {
                start(sink, 0, name, partial);
                std::future::pending::<()>().await;
            }
            Turn::CutOff(name, partial) => {
                start(sink, 0, name, partial);
                completion.finish = FinishReason::Length;
                completion.tool_calls.push(ToolCall {
                    id: "call-0".into(),
                    name: name.into(),
                    arguments: partial.into(),
                });
            }
            Turn::Fail(error) => return Err(error()),
        }
        Ok(completion)
    }
}

fn start(sink: StreamSink<'_>, index: usize, name: &str, arguments: &str) {
    sink(StreamEvent::ToolCallStarted { index, name: name.into() });
    for fragment in arguments.split_inclusive(' ') {
        sink(StreamEvent::ToolCallArguments { index, fragment: fragment.into() });
    }
}

#[derive(Default)]
struct Painter(Mutex<Vec<ImageRequest>>);

#[async_trait]
impl ImageModel for Painter {
    async fn generate(&self, request: ImageRequest) -> Result<GeneratedImage> {
        self.0.lock().unwrap().push(request);
        Ok(GeneratedImage { bytes: b"\x89PNG....".to_vec(), usage: paid(0.04) })
    }
}

#[derive(Default)]
struct Web(Mutex<Vec<SearchRequest>>);

#[async_trait]
impl WebSearch for Web {
    async fn search(&self, request: SearchRequest) -> Result<SearchAnswer> {
        self.0.lock().unwrap().push(request);
        Ok(SearchAnswer {
            text: "Keepers wound the clockwork every four hours.".into(),
            sources: vec![Source { title: "Lamps".into(), url: "https://a.org/lamps".into() }],
            searched: true,
            usage: paid(0.02),
        })
    }
}

struct World {
    _dir: tempfile::TempDir,
    library: Arc<Library>,
    script: Arc<Script>,
    painter: Arc<Painter>,
    web: Arc<Web>,
    expenses: Arc<Expenses>,
    book: Book,
    settings: AiSettings,
}

impl World {
    fn new(turns: Vec<Turn>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let library = Arc::new(Library::new(Arc::new(FileBookStore::new(dir.path()).unwrap())));
        let details = BookDetails { title: "The Lamp".into(), ..Default::default() };
        let book = library.create_book(details).unwrap();
        let script = Script { turns: Mutex::new(turns.into()), ..Default::default() };
        Self {
            _dir: dir,
            library,
            script: Arc::new(script),
            painter: Arc::default(),
            web: Arc::default(),
            expenses: Arc::default(),
            book,
            settings: AiSettings::default(),
        }
    }

    fn chapter(&self, title: &str, content: &str) {
        let chapter = self.library.create_chapter(&self.book.id, title, "", None).unwrap();
        self.library.write_chapter(&self.book.id, &chapter.id, content).unwrap();
    }

    fn content(&self, index: usize) -> String {
        let book = self.library.book(&self.book.id).unwrap();
        self.library.chapter(&self.book.id, &book.chapters[index].id).unwrap().content
    }

    fn request(&self) -> RunRequest {
        RunRequest {
            book: self.book.id.clone(),
            prompt: "Do it".into(),
            chapter: None,
            selection: None,
            surroundings: None,
            skill: None,
        }
    }

    async fn run(&self, request: RunRequest) -> Vec<AgentEvent> {
        self.run_until(request, |_| false).await
    }

    /// Cancels as soon as an event satisfies `stop`.
    async fn run_until(
        &self,
        request: RunRequest,
        stop: impl Fn(&AgentEvent) -> bool + Send + Sync,
    ) -> Vec<AgentEvent> {
        let agent = Agent::new(
            self.library.clone(),
            self.script.clone(),
            self.painter.clone(),
            self.web.clone(),
            self.expenses.clone(),
        );
        let events = Mutex::new(Vec::new());
        let cancel = CancellationToken::new();
        let emit = |event: AgentEvent| {
            if stop(&event) {
                cancel.cancel();
            }
            events.lock().unwrap().push(event);
        };
        agent.run(request, &self.settings, &SkillRegistry::load(None), &cancel, &emit).await;
        events.into_inner().unwrap()
    }
}

#[tokio::test]
async fn writes_a_chapter_from_nothing() {
    let world = World::new(vec![
        Turn::Call(vec![("load_skill", json!({"name": "write-chapter"}))]),
        Turn::Call(vec![("create_chapter", json!({"title": "Dusk", "summary": "It begins."}))]),
        Turn::Call(vec![("write_chapter", json!({"chapter": 1, "content": "The lamp was out."}))]),
        Turn::Say("The first chapter is there."),
    ]);
    let events = world.run(world.request()).await;

    assert_eq!(world.content(0), "The lamp was out.");
    let prose: String = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Prose { delta, mode: ProseMode::Replace, .. } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(prose, "The lamp was out.", "prose is streamed while it is written");
    assert!(
        events.iter().any(|e| matches!(e, AgentEvent::Changed { change: Change::Chapter { .. } }))
    );
    assert!(
        matches!(events.last(), Some(AgentEvent::Finished { step_limit_reached: false, cost }) if (cost - 0.04).abs() < 1e-9)
    );

    // The skill's text reached the model.
    let requests = world.script.requests.lock().unwrap();
    assert!(
        matches!(&requests[1].messages.last(), Some(Message::ToolResult { content, .. }) if content.contains("# Writing a chapter"))
    );
    drop(requests);

    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert_eq!(conversation.len(), 2);
    assert_eq!(conversation[1].actions.len(), 3);
    // The whole run can be undone at once.
    let checkpoint = conversation[1].checkpoint.clone().unwrap();
    world.library.restore(&world.book.id, &checkpoint).unwrap();
    assert!(world.library.book(&world.book.id).unwrap().chapters.is_empty());
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert!(conversation[1].checkpoint.is_none(), "it is not offered twice");
}

#[tokio::test]
async fn the_opening_prompt_describes_the_book() {
    let world = World::new(vec![Turn::Say("Noted.")]);
    world.chapter("Dusk", "The sea was flat.");
    let chapter = world.library.book(&world.book.id).unwrap().chapters[0].id.clone();
    let request = RunRequest {
        chapter: Some(chapter),
        selection: Some("was flat".into()),
        surroundings: Some("The sea was flat.".into()),
        skill: Some("revise-passage".into()),
        ..world.request()
    };
    world.run(request).await;

    let requests = world.script.requests.lock().unwrap();
    let Message::System(system) = &requests[0].messages[0] else { panic!("no system prompt") };
    for expected in [
        "Title: The Lamp",
        "1. Dusk (4 words)",
        "The sea was flat.",
        "# Revising a passage",
        "`illustrate`",
    ] {
        assert!(system.contains(expected), "missing {expected:?}");
    }
    assert!(!system.contains("# Writing a chapter"), "other skills are only listed");
    let Some(Message::User(user)) = requests[0].messages.last() else { panic!("no user message") };
    assert!(user.contains("<passage>\nwas flat\n</passage>"));
    assert!(user.contains("<surroundings>\nThe sea was flat.\n</surroundings>"));
}

#[tokio::test]
async fn mistakes_are_reported_to_the_model_and_change_nothing() {
    let world = World::new(vec![
        Turn::Call(vec![
            ("read_chapter", json!({"chapter": 7})),
            ("replace_passage", json!({"chapter": 1, "old_text": "absent", "new_text": "x"})),
            ("fly", json!({})),
            ("write_chapter", json!({"chapter": "one"})),
        ]),
        Turn::Say("Sorry."),
    ]);
    world.chapter("Dusk", "The sea was flat.");
    let events = world.run(world.request()).await;
    let failed = events.iter().filter(|e| matches!(e, AgentEvent::ToolFinished { ok: false, .. }));
    assert_eq!(failed.count(), 4);
    assert!(matches!(events.last(), Some(AgentEvent::Finished { .. })));
    assert_eq!(world.content(0), "The sea was flat.");
}

#[tokio::test]
async fn stopping_keeps_the_text_already_added() {
    let world = World::new(vec![Turn::Hang(
        "append_to_chapter",
        r#"{"chapter": 1, "content": "Then the wind rose and"#,
    )]);
    world.chapter("Dusk", "The sea was flat.");
    let events = world
        .run_until(
            world.request(),
            |e| matches!(e, AgentEvent::Prose { delta, .. } if delta == "and"),
        )
        .await;
    assert_eq!(events.last(), Some(&AgentEvent::Cancelled));
    assert_eq!(world.content(0), "The sea was flat.\n\nThen the wind rose and");
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert!(conversation[1].checkpoint.is_some(), "a partial change can be undone");
}

#[tokio::test]
async fn stopping_never_replaces_a_text_with_half_of_another() {
    let world =
        World::new(vec![Turn::Hang("write_chapter", r#"{"chapter": 1, "content": "New and"#)]);
    world.chapter("Dusk", "The sea was flat.");
    world.run_until(world.request(), |e| matches!(e, AgentEvent::Prose { .. })).await;
    assert_eq!(world.content(0), "The sea was flat.");
}

#[tokio::test]
async fn an_answer_cut_off_by_the_output_limit_can_be_resumed() {
    let world = World::new(vec![
        Turn::CutOff("write_chapter", r#"{"chapter": 1, "content": "New and"#),
        Turn::Call(vec![("append_to_chapter", json!({"chapter": 1, "content": "Shorter."}))]),
        Turn::Say("Done."),
    ]);
    world.chapter("Dusk", "The sea was flat.");
    world.run(world.request()).await;
    assert_eq!(world.content(0), "The sea was flat.\n\nShorter.");
    let requests = world.script.requests.lock().unwrap();
    assert!(
        matches!(requests[1].messages.last(), Some(Message::ToolResult { content, .. }) if content.contains("output limit"))
    );
}

#[tokio::test]
async fn looks_up_a_fact_and_keeps_its_source() {
    let ask = || ("search_web", json!({"question": "How was a lamp\n kept turning?"}));
    let world = World::new(vec![Turn::Call(vec![ask(), ask()]), Turn::Say("Every four hours.")]);
    let events = world.run(world.request()).await;

    let searches = world.web.0.lock().unwrap();
    assert_eq!(searches[0].question, "How was a lamp kept turning?");
    assert_eq!(searches[0].model, world.settings.text_model);
    let requests = world.script.requests.lock().unwrap();
    assert!(
        matches!(requests[1].messages.last(), Some(Message::ToolResult { content, .. }) if content.contains("clockwork") && content.contains("https://a.org/lamps"))
    );
    assert!(
        matches!(events.last(), Some(AgentEvent::Finished { cost, .. }) if (cost - 0.06).abs() < 1e-9)
    );
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert_eq!(conversation[1].sources.len(), 1, "a page found twice is one source");
    assert!(conversation[1].checkpoint.is_none(), "nothing in the book changed");
}

#[tokio::test]
async fn searches_are_limited_and_can_be_refused() {
    let many = (0..9).map(|_| ("search_web", json!({"question": "Why?"}))).collect();
    let mut world = World::new(vec![Turn::Call(many), Turn::Say("Enough.")]);
    world.run(world.request()).await;
    assert_eq!(world.web.0.lock().unwrap().len(), 6);

    let ask = Turn::Call(vec![("search_web", json!({"question": "Why?"}))]);
    world = World::new(vec![ask, Turn::Say("I cannot.")]);
    world.settings.web_search = false;
    world.run(world.request()).await;
    assert!(world.web.0.lock().unwrap().is_empty());
    let requests = world.script.requests.lock().unwrap();
    assert!(requests[0].tools.iter().all(|tool| tool.name != "search_web"));
    assert!(
        matches!(&requests[0].messages[0], Message::System(text) if !text.contains("search_web"))
    );
}

#[tokio::test]
async fn illustrates_and_makes_a_cover() {
    let mut world = World::new(vec![
        Turn::Call(vec![
            (
                "illustrate_chapter",
                json!({"chapter": 1, "prompt": "A lamp", "caption": "The lamp", "after_text": "First"}),
            ),
            ("create_cover", json!({"prompt": "A lighthouse"})),
        ]),
        Turn::Say("Done."),
    ]);
    world.settings.image_style = "Ink wash".into();
    world.chapter("Dusk", "First.\n\nSecond.");
    let events = world.run(world.request()).await;

    let book = world.library.book(&world.book.id).unwrap();
    assert_eq!(book.images.len(), 2);
    assert_eq!(book.cover.image.as_ref(), Some(&book.images[1].id));
    assert_eq!(
        world.content(0),
        format!("First.\n\n![The lamp](image:{})\n\nSecond.", book.images[0].id)
    );
    assert!(world.painter.0.lock().unwrap()[0].prompt.ends_with("Art direction: Ink wash"));
    assert!(
        matches!(events.last(), Some(AgentEvent::Finished { cost, .. }) if (cost - 0.10).abs() < 1e-9)
    );
    // Every request is recorded under the model that did it.
    let (text, image) = (&world.settings.text_model, &world.settings.image_model);
    let expenses = world.expenses.load().unwrap();
    let models: Vec<_> = expenses.iter().filter_map(|expense| expense.model.as_ref()).collect();
    assert_eq!(models, [text, image, image, text]);
    assert!(expenses.iter().all(|e| e.book == world.book.id && e.usage.input_tokens == 1000));
}

#[tokio::test]
async fn context_is_updated_by_name() {
    let world = World::new(vec![
        Turn::Call(vec![
            ("save_context", json!({"kind": "character", "name": "Mara", "summary": "Keeper"})),
            (
                "save_context",
                json!({"kind": "character", "name": "mara", "summary": "Lighthouse keeper"}),
            ),
            (
                "save_context",
                json!({"kind": "relationship", "name": "Mara and Tom", "summary": "Siblings", "related": ["Mara", "Tom"]}),
            ),
        ]),
        Turn::Say("Done."),
    ]);
    world.run(world.request()).await;
    let entries = world.library.context(&world.book.id).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].data.summary, "Lighthouse keeper");
    assert_eq!(entries[1].data.kind, ContextKind::Relationship);
    assert_eq!(entries[1].data.related, [entries[0].id.clone()]);
}

#[tokio::test]
async fn a_failure_before_any_work_leaves_no_trace() {
    let world = World::new(vec![Turn::Fail(|| Error::PaymentRequired)]);
    let events = world.run(world.request()).await;
    assert!(
        matches!(events.as_slice(), [AgentEvent::Failed { code, .. }] if code == "payment_required")
    );
    assert!(world.library.conversation(&world.book.id).unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn temporary_failures_are_retried() {
    let world = World::new(vec![
        Turn::Fail(|| Error::RateLimited),
        Turn::Fail(|| Error::Network("reset".into())),
        Turn::Say("Hello."),
    ]);
    let events = world.run(world.request()).await;
    assert!(matches!(events.last(), Some(AgentEvent::Finished { .. })));
}

#[tokio::test]
async fn a_run_stops_at_the_step_limit() {
    let read = || Turn::Call(vec![("read_chapter", json!({"chapter": 1}))]);
    let mut world = World::new(vec![read(), read(), read()]);
    world.settings.max_steps = 3;
    world.chapter("Dusk", "x");
    let events = world.run(world.request()).await;
    assert!(matches!(events.last(), Some(AgentEvent::Finished { step_limit_reached: true, .. })));
}

fn begin(world: &World) -> RunRequest {
    RunRequest { skill: Some(START_BOOK.into()), ..world.request() }
}

#[tokio::test]
async fn a_book_begun_half_way_is_finished() {
    let world = World::new(vec![
        Turn::Call(vec![(
            "update_book",
            json!({"title": "Nine Times", "genre": "Comedy", "synopsis": "An examiner.", "language": "fr", "division": "story"}),
        )]),
        // A small model that stops too early, twice.
        Turn::Say("Here is your book!"),
        Turn::Call(vec![
            ("save_context", json!({"kind": "character", "name": "Odile", "summary": "Examiner"})),
            ("create_chapter", json!({"title": "Tuesday", "summary": "He fails."})),
            ("write_chapter", json!({"chapter": 1, "content": "He thanked her."})),
        ]),
        Turn::Say("Done."),
        Turn::Call(vec![("create_cover", json!({"prompt": "A dented car"}))]),
        Turn::Say("It is ready."),
    ]);
    let events = world.run(begin(&world)).await;
    assert!(matches!(events.last(), Some(AgentEvent::Finished { step_limit_reached: false, .. })));

    let book = world.library.book(&world.book.id).unwrap();
    assert_eq!((book.details.title.as_str(), book.details.language.as_str()), ("Nine Times", "fr"));
    assert_eq!(book.details.division, Division::Story);
    assert!(book.cover.image.is_some());
    assert_eq!(world.content(0), "He thanked her.");

    let requests = world.script.requests.lock().unwrap();
    let Message::System(system) = &requests[0].messages[0] else { panic!("no system prompt") };
    assert!(system.contains("# Drawn by lot") && system.contains("the trouble: "));
    assert!(system.contains("# Starting a book"));
    let reminder = |index: usize| match requests[index].messages.last() {
        Some(Message::User(text)) => text.clone(),
        other => panic!("no reminder: {other:?}"),
    };
    assert!(reminder(2).contains("save_context") && !reminder(2).contains("update_book"));
    assert!(reminder(4).contains("create_cover") && !reminder(4).contains("write_chapter"));
    drop(requests);

    // One entry for the author, undone in one go.
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert_eq!(conversation.len(), 2);
    world.library.restore(&world.book.id, conversation[1].checkpoint.as_ref().unwrap()).unwrap();
    assert_eq!(world.library.book(&world.book.id).unwrap().details.title, "The Lamp");
}

#[tokio::test]
async fn a_model_that_does_nothing_is_not_asked_forever() {
    let world = World::new(vec![Turn::Say("What genre?"), Turn::Say(""), Turn::Say("Please?")]);
    let events = world.run(begin(&world)).await;
    assert!(matches!(events.last(), Some(AgentEvent::Finished { .. })));
}

#[tokio::test]
async fn other_requests_end_when_the_model_says_so() {
    let world = World::new(vec![Turn::Say("Noted.")]);
    world.run(world.request()).await;
    let requests = world.script.requests.lock().unwrap();
    let Message::System(system) = &requests[0].messages[0] else { panic!("no system prompt") };
    assert!(!system.contains("Drawn by lot"));
}

#[tokio::test]
async fn a_language_must_be_a_code() {
    let world = World::new(vec![
        Turn::Call(vec![("update_book", json!({"language": "French", "title": "Sel"}))]),
        Turn::Say("Sorry."),
    ]);
    world.run(world.request()).await;
    assert_eq!(world.library.book(&world.book.id).unwrap().details.title, "The Lamp");
}
