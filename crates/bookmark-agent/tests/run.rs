//! Whole runs, with a scripted model and real files.

// Helpers outside test functions are not covered by `allow-unwrap-in-tests`.
#![allow(clippy::unwrap_used)]

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use async_trait::async_trait;
use bookmark_agent::{
    AUTO_SKILL, Agent, AgentEvent, END_STORY, OFFER_SKILL, REVIEW_SKILL, RunRequest, START_BOOK,
    SkillRegistry,
    events::{Change, ProseMode},
};
use bookmark_core::{
    Error, Library, Result,
    ai::{
        ChatRequest, Completion, FinishReason, GeneratedImage, ImageModel, ImageRequest, Message,
        SearchAnswer, SearchRequest, Source, StreamEvent, StreamSink, TextModel, ToolCall, Usage,
        WebSearch,
    },
    attachment::{Attachment, Given},
    book::{Book, BookDetails, Division},
    context::ContextKind,
    conversation::Interruption,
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
    Tell(String),
    /// Streams a text, then waits forever.
    Trail(String),
    Call(Vec<(&'static str, Value)>),
    /// Streams part of a tool call's arguments, then waits forever.
    Hang(&'static str, &'static str),
    /// Is accepted, then waits forever.
    Think,
    /// The same as `Hang`, but the provider stops at its output limit.
    CutOff(&'static str, &'static str),
    Fail(fn() -> Error),
}

#[derive(Default)]
struct Script {
    lookups: AtomicUsize,
    blind: AtomicBool,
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
            Turn::Tell(text) => {
                for word in text.split_inclusive(' ') {
                    sink(StreamEvent::Text(word.into()));
                }
                completion.text = text;
            }
            Turn::Trail(text) => {
                sink(StreamEvent::Text(text));
                std::future::pending::<()>().await;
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
            Turn::Think => {
                sink(StreamEvent::Accepted { id: "gen-1".into() });
                sink(StreamEvent::Text("Well".into()));
                std::future::pending::<()>().await;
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

    async fn spent(&self, id: &str) -> Result<Option<Usage>> {
        assert_eq!(id, "gen-1");
        // Not known the first time.
        let asked = self.lookups.fetch_add(1, Ordering::Relaxed);
        Ok((asked > 0).then(|| paid(0.03)))
    }

    async fn sees_pictures(&self, model: &str) -> bool {
        assert_eq!(model, AiSettings::default().text_model);
        !self.blind.load(Ordering::Relaxed)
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
            // Extra steps after each chapter, tried on their own below.
            settings: AiSettings {
                offer_directions: false,
                second_reader: false,
                ..Default::default()
            },
        }
    }

    fn agent(&self) -> Agent {
        Agent::new(
            self.library.clone(),
            self.script.clone(),
            self.painter.clone(),
            self.web.clone(),
            self.expenses.clone(),
        )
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
            prompt: "Can you do it?".into(),
            chapter: None,
            selection: None,
            surroundings: None,
            skill: None,
            files: Vec::new(),
        }
    }

    fn give(&self, name: &str, given: Given) -> Attachment {
        self.library.keep_file(&self.book.id, name, &given).unwrap()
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
        let agent = self.agent();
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
    assert!(conversation[1].undone);
    // And put back.
    let back = conversation[1].checkpoint.clone().unwrap();
    world.library.restore(&world.book.id, &back).unwrap();
    assert_eq!(world.content(0), "The lamp was out.");
    assert!(!world.library.conversation(&world.book.id).unwrap()[1].undone);
    world.library.forget_last_turn(&world.book.id).unwrap();
    assert!(world.library.conversation(&world.book.id).unwrap().is_empty());
}

#[tokio::test]
async fn the_opening_prompt_describes_the_book() {
    let world = World::new(vec![Turn::Say("Which words?")]);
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
async fn a_text_cut_off_or_badly_written_down_is_saved() {
    let world = World::new(vec![
        Turn::CutOff("append_to_chapter", r#"{"chapter": 1, "content": "The wind rose. Then"#),
        // No quotation mark at the end, a quoted number, and real line breaks.
        Turn::CutOff("append_to_chapter", "{\"chapter\": \"1\", \"content\": \"Rain.\n\nMore."),
        Turn::Say("Done."),
    ]);
    world.chapter("Dusk", "The sea was flat.");
    world.run(world.request()).await;
    assert_eq!(world.content(0), "The sea was flat.\n\nThe wind rose.\n\nRain.\n\nMore.");
    let requests = world.script.requests.lock().unwrap();
    assert!(
        matches!(requests[1].messages.last(), Some(Message::ToolResult { content, .. }) if content.contains("…The wind rose.\n"))
    );
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert!(conversation[1].actions.iter().all(|action| action.ok));
}

#[tokio::test]
async fn a_text_that_never_fits_is_not_paid_for_again_and_again() {
    let cut = || Turn::CutOff("write_chapter", r#"{"chapter": 1, "content": "New. And"#);
    let world = World::new(vec![cut(), cut(), cut()]);
    world.chapter("Dusk", "The sea was flat.");
    let events = world.run(world.request()).await;
    assert!(matches!(events.last(), Some(AgentEvent::Failed { code, .. }) if code == "provider"));
    assert_eq!(world.content(0), "The sea was flat.");
}

#[tokio::test]
async fn a_model_that_only_promises_a_text_is_asked_for_it_once() {
    let request =
        |world: &World| RunRequest { skill: Some("write-chapter".into()), ..world.request() };
    let world = World::new(vec![
        Turn::Say("I will write it now."),
        Turn::Call(vec![("append_to_chapter", json!({"chapter": 1, "content": "Rain."}))]),
        Turn::Say("It is there."),
    ]);
    world.chapter("Dusk", "The sea was flat.");
    world.run(request(&world)).await;
    assert_eq!(world.content(0), "The sea was flat.\n\nRain.");

    let world = World::new(vec![Turn::Say("I will."), Turn::Say("The book is unchanged.")]);
    let events = world.run(request(&world)).await;
    assert!(matches!(events.last(), Some(AgentEvent::Finished { .. })));
}

#[tokio::test]
async fn an_empty_answer_is_a_failure_that_tells_its_cost() {
    let world = World::new(vec![Turn::Say(""), Turn::Say("")]);
    let events = world.run(world.request()).await;
    assert!(matches!(events.last(), Some(AgentEvent::Failed { code, .. }) if code == "no_answer"));
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert_eq!(conversation[0].text, "Can you do it?");
    assert_eq!(conversation[1].interruption, Some(Interruption::Failed("no_answer".into())));
    assert!((conversation[1].cost - 0.02).abs() < 1e-9);
}

#[tokio::test(start_paused = true)]
async fn what_a_stopped_answer_costs_is_looked_up() {
    let world = World::new(vec![Turn::Think]);
    let events = world.run_until(world.request(), |e| matches!(e, AgentEvent::Text { .. })).await;
    assert_eq!(events.last(), Some(&AgentEvent::Cancelled));
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert_eq!(conversation[1].interruption, Some(Interruption::Stopped));
    assert!(world.expenses.load().unwrap().is_empty());
    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
    let expenses = world.expenses.load().unwrap();
    assert_eq!(expenses.len(), 1);
    assert_eq!(expenses[0].usage, paid(0.03));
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

fn three_ways() -> Value {
    let way = |title: &str| json!({"title": title, "text": "Somebody picks up."});
    json!({"directions": [way("Run"), way("Stay"), way("Ask")]})
}

fn write_one() -> Vec<Turn> {
    vec![
        Turn::Call(vec![("write_chapter", json!({"chapter": 1, "content": "The lamp was out."}))]),
        Turn::Say("The chapter is there."),
    ]
}

/// A book with an empty chapter, whose author wants directions.
fn at_the_crossroads(turns: Vec<Turn>) -> World {
    let mut world = World::new(turns);
    world.library.create_chapter(&world.book.id, "Dusk", "", None).unwrap();
    world.settings.offer_directions = true;
    world
}

#[tokio::test]
async fn a_new_chapter_ends_with_directions_to_choose_from() {
    let mut turns = write_one();
    // It is held to this one task, and corrected when it does it badly.
    turns.push(Turn::Call(vec![
        ("create_chapter", json!({"title": "Next", "summary": ""})),
        ("offer_directions", json!({"directions": []})),
    ]));
    turns.push(Turn::Call(vec![("offer_directions", three_ways())]));
    let world = at_the_crossroads(turns);
    let events = world.run(world.request()).await;

    let book = world.library.book(&world.book.id).unwrap();
    assert_eq!(book.directions().len(), 3);
    assert_eq!(book.chapters.len(), 1);
    assert!(
        matches!(events.last(), Some(AgentEvent::Finished { step_limit_reached: false, .. })),
        "it stops there, without another answer to pay for"
    );
    let requests = world.script.requests.lock().unwrap();
    assert!(
        matches!(requests[2].messages.last(), Some(Message::User(text)) if text.contains("# Offering directions"))
    );
    // Undoing the chapter also takes its directions away.
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert_eq!(conversation[1].text, "The chapter is there.");
    let checkpoint = conversation[1].checkpoint.clone().unwrap();
    world.library.restore(&world.book.id, &checkpoint).unwrap();
    assert!(world.library.book(&world.book.id).unwrap().directions().is_empty());
}

#[tokio::test]
async fn missing_directions_never_spoil_the_chapter() {
    for last in [
        Turn::Fail(|| Error::PaymentRequired),
        Turn::Say("1. She runs. 2. She stays. 3. Her father is alive."),
    ] {
        let mut turns = write_one();
        turns.push(last);
        let world = at_the_crossroads(turns);
        let events = world.run(world.request()).await;
        assert!(matches!(events.last(), Some(AgentEvent::Finished { .. })));
        assert_eq!(world.content(0), "The lamp was out.");
        let conversation = world.library.conversation(&world.book.id).unwrap();
        assert_eq!(conversation[1].text, "The chapter is there.");
        let said =
            |e: &AgentEvent| matches!(e, AgentEvent::Text { delta } if delta.contains("father"));
        assert!(!events.iter().any(said), "what it says instead could spoil the story");
    }
}

#[tokio::test]
async fn directions_are_not_imposed() {
    // Neither after an ending nor when the author does not want them: a further model call
    // would fail this test.
    let world = at_the_crossroads(write_one());
    world.run(RunRequest { skill: Some(END_STORY.into()), ..world.request() }).await;
    let mut world = at_the_crossroads(write_one());
    world.settings.offer_directions = false;
    world.run(world.request()).await;

    // They can always be asked for, and there is nothing to undo.
    let world = World::new(vec![
        Turn::Call(vec![("offer_directions", three_ways())]),
        Turn::Say("Your turn."),
    ]);
    world.chapter("Dusk", "The sea was flat.");
    world.run(RunRequest { skill: Some(OFFER_SKILL.into()), ..world.request() }).await;
    assert_eq!(world.library.book(&world.book.id).unwrap().directions().len(), 3);
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert!(conversation[1].checkpoint.is_none());
}

#[tokio::test]
async fn a_chapter_written_again_gets_new_directions() {
    let mut turns = write_one();
    turns.push(Turn::Call(vec![("offer_directions", three_ways())]));
    turns.extend(write_one());
    let way = |title: &str| json!({"title": title, "text": ""});
    let others = json!({"directions": [way("Swim"), way("Lie"), way("Wait")]});
    turns.push(Turn::Call(vec![("offer_directions", others)]));
    let world = at_the_crossroads(turns);
    world.run(world.request()).await;
    world.run(world.request()).await;
    assert_eq!(world.library.book(&world.book.id).unwrap().directions()[0].title, "Swim");
}

fn remarks(list: &[(&str, &str)]) -> Value {
    let remark = |(quote, new): &(&str, &str)| json!({"kind": "flat", "quote": quote, "new_text": new, "note": "Dull."});
    json!({"remarks": list.iter().map(remark).collect::<Vec<_>>()})
}

fn open_remarks(world: &World) -> Vec<String> {
    let book = world.library.book(&world.book.id).unwrap();
    book.open_remarks().map(|remark| remark.quote.clone()).collect()
}

#[tokio::test]
async fn a_new_chapter_is_read_again_by_another_model() {
    let mut turns = write_one();
    // It is told when it misquotes, and what it can still use is kept.
    turns.push(Turn::Call(vec![("report_remarks", remarks(&[("The lamp was off.", "Dark.")]))]));
    turns.push(Turn::Call(vec![("report_remarks", remarks(&[("The lamp was out.", "Dark.")]))]));
    turns.push(Turn::Call(vec![("offer_directions", three_ways())]));
    let mut world = at_the_crossroads(turns);
    world.settings.second_reader = true;
    world.settings.reader_model = "small/reader".into();
    let events = world.run(world.request()).await;

    assert!(matches!(events.last(), Some(AgentEvent::Finished { .. })));
    assert_eq!(open_remarks(&world), ["The lamp was out."]);
    assert_eq!(world.content(0), "The lamp was out.", "only the author changes it");
    let requests = world.script.requests.lock().unwrap();
    let models: Vec<_> = requests.iter().map(|request| request.model.as_str()).collect();
    let writer = world.settings.text_model.as_str();
    assert_eq!(models, [writer, writer, "small/reader", "small/reader", writer]);
    assert_eq!(requests[2].tools.len(), 1);
    assert!(
        matches!(requests[3].messages.last(), Some(Message::ToolResult { content, .. }) if content.contains("copy it exactly"))
    );
    assert_eq!(world.expenses.0.lock().unwrap()[2].model.as_deref(), Some("small/reader"));

    // Undoing the chapter also takes its remarks away.
    let conversation = world.library.conversation(&world.book.id).unwrap();
    let checkpoint = conversation[1].checkpoint.clone().unwrap();
    world.library.restore(&world.book.id, &checkpoint).unwrap();
    assert!(open_remarks(&world).is_empty());
}

#[tokio::test]
async fn a_missing_reader_never_spoils_the_chapter() {
    let silent = || Turn::Say("Lovely! Her father is alive, by the way.");
    for last in [vec![Turn::Fail(|| Error::PaymentRequired)], vec![silent(), silent()]] {
        let mut turns = write_one();
        turns.extend(last);
        let mut world = at_the_crossroads(turns);
        world.settings.offer_directions = false;
        world.settings.second_reader = true;
        let events = world.run(world.request()).await;
        assert!(matches!(events.last(), Some(AgentEvent::Finished { .. })));
        let conversation = world.library.conversation(&world.book.id).unwrap();
        assert_eq!(conversation[1].text, "The chapter is there.");
        assert!(!conversation[1].actions.last().unwrap().ok, "it is said");
        assert!(!events.iter().any(|event| format!("{event:?}").contains("father")));
    }

    // Stopping it keeps the chapter too.
    let mut turns = write_one();
    turns.push(Turn::Hang("report_remarks", "{"));
    let mut world = at_the_crossroads(turns);
    world.settings.second_reader = true;
    let reading =
        |e: &AgentEvent| matches!(e, AgentEvent::ToolStarted { tool } if tool == "report_remarks");
    let events = world.run_until(world.request(), reading).await;
    assert!(matches!(events.last(), Some(AgentEvent::Finished { .. })));
    assert_eq!(world.content(0), "The lamp was out.");
}

#[tokio::test]
async fn the_author_can_ask_for_a_second_reader() {
    let mut world = World::new(vec![
        Turn::Call(vec![("report_remarks", remarks(&[("flat", "still")]))]),
        Turn::Call(vec![("report_remarks", remarks(&[]))]),
        Turn::Fail(|| Error::PaymentRequired),
    ]);
    world.chapter("Dusk", "The sea was flat.");
    let first = world.library.book(&world.book.id).unwrap().chapters[0].id.clone();
    let ask = RunRequest {
        skill: Some(REVIEW_SKILL.into()),
        chapter: Some(first.clone()),
        ..world.request()
    };
    world.run(ask.clone()).await;
    assert_eq!(open_remarks(&world), ["flat"]);
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert_eq!(conversation[1].actions[0].target, "Dusk");
    assert!(conversation[1].checkpoint.is_none(), "nothing to undo");

    world.run(ask.clone()).await;
    assert!(open_remarks(&world).is_empty(), "nothing left to say");
    // Asked for on its own, a failure is one.
    let events = world.run(ask.clone()).await;
    assert!(matches!(events.last(), Some(AgentEvent::Failed { .. })));

    world.library.write_chapter(&world.book.id, &first, "").unwrap();
    world.settings.second_reader = true;
    let events = world.run(ask).await;
    assert!(matches!(events.last(), Some(AgentEvent::Failed { .. })), "nothing to read");
}

fn prose(sentence: &str) -> String {
    vec![sentence; 30].join(" ")
}

fn ahead(world: &World) -> RunRequest {
    RunRequest { skill: Some(AUTO_SKILL.into()), ..world.request() }
}

fn asked(world: &World, request: usize) -> String {
    match &world.script.requests.lock().unwrap()[request].messages[1] {
        Message::User(text) => text.clone(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_story_goes_on_ahead_of_its_reader() {
    let after = "<summary>Ada lands.</summary><memory>character | Bo | A dog that bites\n\
                 character | Ada | Has lost her boat</memory><notes>Bo will bite.</notes>";
    let world = World::new(vec![
        Turn::Tell(format!("# Chapter 2: The Quay\n\n{}\n\n{after}", prose("She lands."))),
        Turn::Tell(prose("Bo barks.")),
    ]);
    world.chapter("Mine", "The boat left.");
    let ada = bookmark_core::context::ContextData {
        kind: ContextKind::Character,
        name: "Ada".into(),
        summary: "Clockmaker".into(),
        details: "Grey eyes.".into(),
        pinned: true,
        related: Vec::new(),
        portrait: None,
    };
    world.library.save_context(&world.book.id, None, ada).unwrap();
    world.library.start_auto(&world.book.id).unwrap();
    world.library.wish(&world.book.id, "A dog appears").unwrap();

    let events = world.run(ahead(&world)).await;
    assert!(matches!(events.last(), Some(AgentEvent::Finished { cost, .. }) if *cost > 0.0));
    let shown: String = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Prose { delta, mode: ProseMode::Append, .. } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(shown, prose("She lands."), "shown while it is written");
    assert_eq!((world.content(0), world.content(1)), ("The boat left.".into(), shown));
    let book = world.library.book(&world.book.id).unwrap();
    assert_eq!((&*book.chapters[1].title, &*book.chapters[1].summary), ("The Quay", "Ada lands."));
    assert_eq!((&*book.auto.notes, book.auto.wishes.len()), ("Bo will bite.", 0));
    let entries = world.library.context(&world.book.id).unwrap();
    assert_eq!((&*entries[1].data.name, &*entries[1].data.summary), ("Bo", "A dog that bites"));
    let ada = &entries[0].data;
    assert!(ada.summary == "Has lost her boat" && ada.details == "Grey eyes." && ada.pinned);

    world.run(ahead(&world)).await;
    assert!(world.content(1).contains("She lands.\n\nBo barks."));
    let (first, second) = (asked(&world, 0), asked(&world, 1));
    assert!(first.contains("The boat left.") && first.contains("- A dog appears"));
    assert!(first.contains("Begin chapter 2"));
    assert!(second.contains("Go on with chapter 2") && second.contains("Bo will bite."));
    assert!(!second.contains("A dog appears"));
    // It has its own instructions, no tools, and leaves the conversation alone.
    assert!(world.script.requests.lock().unwrap().iter().all(|r| r.tools.is_empty()));
    assert!(world.library.conversation(&world.book.id).unwrap().is_empty());
}

#[tokio::test]
async fn an_interrupted_part_keeps_its_whole_sentences() {
    let world = World::new(vec![
        Turn::Trail("# Quay\n\nShe lands. The dog ba".into()),
        Turn::Tell(prose("It barks.")),
    ]);
    world.library.start_auto(&world.book.id).unwrap();
    let written = |e: &AgentEvent| matches!(e, AgentEvent::Prose { .. });
    let events = world.run_until(ahead(&world), written).await;
    assert_eq!(events.last(), Some(&AgentEvent::Cancelled));
    assert_eq!(world.content(0), "She lands.");
    world.run(ahead(&world)).await;
    assert_eq!(world.content(0), format!("She lands.\n\n{}", prose("It barks.")));
}

#[tokio::test]
async fn excuses_never_reach_the_book() {
    let sorry = || Turn::Say("# Sorry\n\nI cannot write this.");
    let world = World::new(vec![sorry(), Turn::Tell(prose("It rains.")), sorry(), sorry()]);
    world.library.start_auto(&world.book.id).unwrap();
    let events = world.run(ahead(&world)).await;
    assert!(matches!(events.last(), Some(AgentEvent::Finished { .. })));
    assert_eq!(world.content(0), prose("It rains."));

    let events = world.run(ahead(&world)).await;
    assert!(matches!(events.last(), Some(AgentEvent::Failed { .. })));
    assert_eq!(world.content(0), prose("It rains."));
}

#[tokio::test]
async fn a_story_can_be_brought_to_its_end() {
    let world = World::new(vec![
        Turn::Tell(format!("# One\n\n{}", prose("It ends soon."))),
        Turn::Tell(prose("It nearly ends.")),
        Turn::Tell(prose("It ends.")),
    ]);
    world.library.start_auto(&world.book.id).unwrap();
    world.library.end_auto(&world.book.id).unwrap();
    for _ in 0..3 {
        assert!(!world.library.book(&world.book.id).unwrap().finished);
        world.run(ahead(&world)).await;
    }
    assert!(asked(&world, 0).contains("3 parts are left"));
    assert!(asked(&world, 2).contains("the very last page"));
    let book = world.library.book(&world.book.id).unwrap();
    assert!(book.finished && !book.auto.on);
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
async fn a_failure_before_any_work_keeps_the_request() {
    let world = World::new(vec![Turn::Fail(|| Error::PaymentRequired)]);
    let events = world.run(world.request()).await;
    assert!(
        matches!(events.as_slice(), [AgentEvent::Failed { code, .. }] if code == "payment_required")
    );
    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert_eq!(conversation[0].text, "Can you do it?");
    assert!(conversation[1].is_void() && conversation[1].cost == 0.0);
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

#[tokio::test]
async fn a_character_gets_a_portrait_without_a_word_in_the_conversation() {
    let mut world = World::new(vec![]);
    world.settings.image_style = "Ink".into();
    let data = bookmark_core::context::ContextData {
        kind: ContextKind::Character,
        name: "Ada".into(),
        summary: "Clockmaker of forty".into(),
        details: "Grey eyes.".into(),
        pinned: false,
        related: Vec::new(),
        portrait: None,
    };
    let ada = world.library.save_context(&world.book.id, None, data).unwrap().id;
    world.agent().draw_portrait(&world.book.id, &ada, &world.settings).await.unwrap();
    let drawn = world.painter.0.lock().unwrap()[0].clone();
    assert_eq!(drawn.model, world.settings.image_model);
    let asked = drawn.prompt;
    assert!(asked.contains("Clockmaker of forty") && asked.contains("Grey eyes."));
    assert!(asked.contains("Art direction: Ink"));
    let entries = world.library.context(&world.book.id).unwrap();
    let portrait = entries[0].data.portrait.clone().unwrap();
    assert!(world.library.image(&world.book.id, &portrait).is_ok());
    assert_eq!(world.expenses.0.lock().unwrap().len(), 1);
    assert!(world.library.conversation(&world.book.id).unwrap().is_empty());
}

#[tokio::test]
async fn the_cast_is_noted_without_the_secrets_of_the_story() {
    let scenes = |start: &str, name: &str| {
        json!({"scenes": [
            {"start": "The boat", "present": [{"name": "Ada", "why": "Leaves home", "main": "true", "role": "Clockmaker", "tie": null}]},
            {"start": start, "present": [{"name": name, "why": "Rings the bell", "tie": "Ada's ferryman"}]},
        ]})
    };
    let world = World::new(vec![
        Turn::Say("Ada is there."),
        Turn::Call(vec![("report_cast", json!({"scenes": []}))]),
    ]);
    world.chapter("One", "The boat left.\n\nA bell rang. Marec was there.");
    let secret = bookmark_core::context::ContextData {
        kind: ContextKind::Character,
        name: "Old Marec".into(),
        summary: "The murderer".into(),
        details: String::new(),
        pinned: true,
        related: Vec::new(),
        portrait: None,
    };
    world.library.save_context(&world.book.id, None, secret).unwrap();
    let book = world.library.book(&world.book.id).unwrap();
    let chapter = book.chapters[0].id.clone();
    let agent = world.agent();
    let failed = agent.note_cast(&book.id, &chapter, &world.settings).await;
    assert!(failed.is_err(), "it was asked twice, and not more");

    world
        .script
        .turns
        .lock()
        .unwrap()
        .push_back(Turn::Call(vec![("report_cast", scenes("A bell rang.", "Marec"))]));
    agent.note_cast(&book.id, &chapter, &world.settings).await.unwrap();
    let cast = world.library.book(&book.id).unwrap().chapters[0].cast.clone().unwrap();
    assert_eq!(cast.scenes.len(), 2);
    let ada = &cast.scenes[0].present[0].standing;
    assert!(ada.main && ada.role == "Clockmaker" && ada.tie.is_empty());

    // The next chapter is read with what the reader was told in this one.
    world.chapter("Two", "Marec rang again.");
    let next = world.library.book(&book.id).unwrap().chapters[1].id.clone();
    let again = Turn::Call(vec![("report_cast", scenes("", "Marec"))]);
    world.script.turns.lock().unwrap().push_back(again);
    agent.note_cast(&book.id, &next, &world.settings).await.unwrap();
    let requests = world.script.requests.lock().unwrap();
    let Message::System(told) = &requests.last().unwrap().messages[0] else { panic!() };
    assert!(told.contains("- Old Marec | tie: Ada's ferryman"));
    for message in requests.iter().flat_map(|request| &request.messages) {
        assert!(!format!("{message:?}").contains("murderer"));
    }
}

/// The last words of the author in a request, with the names of the pictures shown.
fn shown(request: &ChatRequest) -> (String, Vec<String>) {
    match request.messages.last() {
        Some(Message::User(text)) => (text.clone(), Vec::new()),
        Some(Message::UserWithPictures { text, pictures }) => {
            (text.clone(), pictures.iter().map(|picture| picture.name.clone()).collect())
        }
        other => panic!("not the author: {other:?}"),
    }
}

fn has_tool(request: &ChatRequest, name: &str) -> bool {
    request.tools.iter().any(|tool| tool.name == name)
}

#[tokio::test]
async fn files_come_with_the_request_and_can_be_found_again() {
    let world = World::new(vec![
        Turn::Say("A tide table and a face. Shall I use them?"),
        Turn::Call(vec![("read_document", json!({"name": "tides", "part": "2"}))]),
        Turn::Say("High water is at six. Shall I write it?"),
    ]);
    let tides = format!("Low at noon.\n\n{}\n\nHigh at six.", "Slack water. ".repeat(3000));
    let files = vec![
        world.give("tides.docx", Given::Document(tides)),
        world.give("ada.png", Given::Picture(b"\x89PNG....".to_vec())),
    ];
    world.run(RunRequest { files: files.clone(), ..world.request() }).await;
    world.run(RunRequest { prompt: "And at six?".into(), ..world.request() }).await;

    let requests = world.script.requests.lock().unwrap();
    let (text, pictures) = shown(&requests[0]);
    assert!(text.starts_with("Can you do it?\n\nI give you these files"));
    assert!(text.contains("Low at noon.") && !text.contains("High at six."));
    assert_eq!(pictures, ["ada.png"]);
    assert!(has_tool(&requests[0], "read_document") && has_tool(&requests[0], "use_picture"));

    let earlier = "Can you do it?\n\n(I gave you files with this: tides.docx, ada.png.)";
    assert!(requests[1].messages.contains(&Message::User(earlier.into())));
    let Some(Message::ToolResult { content, .. }) = requests[2].messages.last() else { panic!() };
    assert!(content.contains("part=\"2 of 2\"") && content.contains("High at six."));

    let conversation = world.library.conversation(&world.book.id).unwrap();
    assert_eq!(conversation[0].files(), files);
    drop(requests);

    // Once the conversation is forgotten, so is what was in the document.
    world.library.clear_conversation(&world.book.id).unwrap();
    assert!(world.library.document(&world.book.id, files[0].document().unwrap()).is_err());
    assert!(world.library.image(&world.book.id, files[1].picture().unwrap()).is_ok());
}

#[tokio::test]
async fn a_picture_of_the_author_is_printed_as_it_is_and_costs_nothing() {
    let world = World::new(vec![
        Turn::Call(vec![
            ("use_picture", json!({"picture": "ada.png", "place": "cover"})),
            (
                "use_picture",
                json!({"picture": "ada.png", "place": "chapter", "chapter": 1, "after_text": "One."}),
            ),
            ("use_picture", json!({"picture": "ada.png", "place": "chapter"})),
        ]),
        Turn::Say("It is there."),
    ]);
    world.chapter("First", "One.\n\nTwo.");
    let ada = world.give("ada.png", Given::Picture(b"\x89PNG....".to_vec()));
    let picture = ada.picture().unwrap().clone();
    world.run(RunRequest { files: vec![ada], ..world.request() }).await;

    let book = world.library.book(&world.book.id).unwrap();
    assert_eq!(book.cover.image.as_ref(), Some(&picture));
    let content = world.content(0);
    let place = content.find(picture.as_str()).unwrap();
    assert!(content.find("One.").unwrap() < place && place < content.find("Two.").unwrap());
    assert!(world.painter.0.lock().unwrap().is_empty());
    let answer = &world.library.conversation(&world.book.id).unwrap()[1];
    let done: Vec<_> = answer.actions.iter().map(|action| action.ok).collect();
    assert_eq!(done, [true, true, false], "a chapter has to be named");

    world.library.restore(&world.book.id, answer.checkpoint.as_ref().unwrap()).unwrap();
    assert_eq!(world.content(0), "One.\n\nTwo.");
}

#[tokio::test]
async fn a_model_that_cannot_see_is_told_so() {
    let world = World::new(vec![Turn::Say("What is on it?")]);
    world.script.blind.store(true, Ordering::Relaxed);
    let ada = world.give("ada.png", Given::Picture(b"\x89PNG....".to_vec()));
    world.run(RunRequest { files: vec![ada], ..world.request() }).await;
    let requests = world.script.requests.lock().unwrap();
    let (text, pictures) = shown(&requests[0]);
    assert!(pictures.is_empty() && text.contains("You cannot look at pictures"));
    assert!(has_tool(&requests[0], "use_picture") && !has_tool(&requests[0], "read_document"));
}
