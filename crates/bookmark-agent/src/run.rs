use std::{sync::Arc, time::Duration};

use bookmark_core::{
    Error, Library, Result,
    ai::{
        ChatRequest, Completion, FinishReason, ImageModel, Message, StreamEvent, StreamSink,
        TextModel, WebSearch,
    },
    book::Book,
    conversation::{ActionRecord, ConversationEntry},
    id::{BookId, ChapterId},
    ports::ExpenseStore,
    settings::AiSettings,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{
    auto::AUTO_SKILL,
    beginning::{Beginning, START_BOOK},
    crossroads,
    draft::Drafts,
    events::{AgentEvent, Change},
    prompt::{self, Material},
    review::{REVIEW_SKILL, Review},
    skills::SkillRegistry,
    tools::{self, CREATE_COVER, Ledger, OFFER_DIRECTIONS, Tool, ToolContext},
};

const RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(6)];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    pub book: BookId,
    pub prompt: String,
    /// Chapter on the author's screen.
    pub chapter: Option<ChapterId>,
    /// Text the author selected in that chapter.
    pub selection: Option<String>,
    /// Text around the selection, when the same words appear elsewhere in the chapter.
    pub surroundings: Option<String>,
    /// Skill the author chose for this request. With [`START_BOOK`], the run goes on until
    /// the book has a title, characters, a text and a cover.
    pub skill: Option<String>,
}

pub type Emit<'a> = &'a (dyn Fn(AgentEvent) + Send + Sync);

pub struct Agent {
    library: Arc<Library>,
    text: Arc<dyn TextModel>,
    images: Arc<dyn ImageModel>,
    web: Arc<dyn WebSearch>,
    expenses: Arc<dyn ExpenseStore>,
    tools: Vec<Box<dyn Tool>>,
}

pub(crate) enum End {
    Finished { step_limit_reached: bool },
    Cancelled,
    Failed(Error),
}

/// What the author will find in the conversation afterwards.
#[derive(Default)]
pub(crate) struct Transcript {
    pub(crate) text: String,
    pub(crate) actions: Vec<ActionRecord>,
}

impl End {
    fn event(self, cost: f64) -> AgentEvent {
        match self {
            Self::Finished { step_limit_reached } => {
                AgentEvent::Finished { cost, step_limit_reached }
            }
            Self::Cancelled => AgentEvent::Cancelled,
            Self::Failed(error) => {
                AgentEvent::Failed { code: error.code().into(), message: error.to_string() }
            }
        }
    }
}

impl Agent {
    pub fn new(
        library: Arc<Library>,
        text: Arc<dyn TextModel>,
        images: Arc<dyn ImageModel>,
        web: Arc<dyn WebSearch>,
        expenses: Arc<dyn ExpenseStore>,
    ) -> Self {
        Self { library, text, images, web, expenses, tools: tools::all() }
    }

    /// Carries out one request, reporting progress through `emit`. The last event is
    /// always `Finished`, `Cancelled` or `Failed`. Whatever was done is recorded in the
    /// conversation, with a checkpoint to undo it.
    pub async fn run(
        &self,
        request: RunRequest,
        settings: &AiSettings,
        skills: &SkillRegistry,
        cancel: &CancellationToken,
        emit: Emit<'_>,
    ) {
        let context = ToolContext {
            library: &self.library,
            images: self.images.as_ref(),
            web: self.web.as_ref(),
            settings,
            skills,
            book: &request.book,
            expenses: self.expenses.as_ref(),
            ledger: Ledger::default(),
        };
        if request.skill.as_deref() == Some(AUTO_SKILL) {
            let end = self.write_ahead(&context, cancel, emit).await.unwrap_or_else(End::Failed);
            emit(end.event(context.ledger.cost()));
            return;
        }
        let mut transcript = Transcript::default();
        let end = if request.skill.as_deref() == Some(REVIEW_SKILL) {
            self.reread(&request, &context, cancel, emit, &mut transcript).await
        } else {
            self.steps(&request, &context, cancel, emit, &mut transcript).await
        };
        let end = end.unwrap_or_else(End::Failed);

        let cost = context.ledger.cost();
        let checkpoint = context.ledger.checkpoint();
        // A request that failed before doing anything can simply be sent again.
        let worth_recording =
            !matches!(end, End::Failed(_)) || checkpoint.is_some() || !transcript.text.is_empty();
        if worth_recording {
            let mut reply = ConversationEntry::assistant(transcript.text.trim());
            reply.actions = transcript.actions;
            reply.sources = context.ledger.sources();
            reply.checkpoint = checkpoint;
            reply.cost = cost;
            let turn = vec![ConversationEntry::user(request.prompt.trim()), reply];
            if let Err(error) = self.library.record_turn(&request.book, turn) {
                tracing::error!(%error, "the conversation could not be saved");
            }
        }
        emit(end.event(cost));
    }

    /// The author wants a second reader for the chapter on screen, and nothing else.
    async fn reread(
        &self,
        request: &RunRequest,
        context: &ToolContext<'_>,
        cancel: &CancellationToken,
        emit: Emit<'_>,
        transcript: &mut Transcript,
    ) -> Result<End> {
        let written = |id: &&ChapterId| {
            context.load_book().is_ok_and(|b| b.chapter(id).is_ok_and(|c| c.word_count > 0))
        };
        let chapter = request.chapter.as_ref().filter(written);
        let chapter = chapter.ok_or_else(|| Error::Invalid("there is no text to read".into()))?;
        let wish = request.prompt.trim();
        Ok(match self.review(chapter, wish, context, cancel, emit, transcript).await? {
            Review::Done => End::Finished { step_limit_reached: false },
            Review::Cancelled => End::Cancelled,
        })
    }

    async fn steps(
        &self,
        request: &RunRequest,
        context: &ToolContext<'_>,
        cancel: &CancellationToken,
        emit: Emit<'_>,
        transcript: &mut Transcript,
    ) -> Result<End> {
        let mut messages = self.opening(request, context)?;
        let mut beginning = match request.skill.as_deref() {
            Some(START_BOOK) => Some(Beginning::of(&context.load_book()?)),
            _ => None,
        };
        // The chapter is written and only directions are missing. Nothing that goes wrong from
        // here on may look like a failure of the chapter.
        let mut offering = false;
        for _ in 0..context.settings.max_steps {
            let book = context.load_book()?;
            let mut drafts = Drafts::default();
            let chat = ChatRequest {
                model: context.settings.text_model.clone(),
                messages: messages.clone(),
                tools: self
                    .tools
                    .iter()
                    .filter(|tool| tool.is_available(context.settings))
                    .map(|tool| tool.spec())
                    .collect(),
                temperature: context.settings.temperature,
                max_output_tokens: context.settings.max_output_tokens,
            };
            if !offering && !transcript.text.is_empty() && !transcript.text.ends_with('\n') {
                transcript.text.push_str("\n\n");
                emit(AgentEvent::Text { delta: "\n\n".into() });
            }
            // The directions belong on the last page, not in the conversation.
            let mut aside = Transcript::default();
            let told = if offering { &mut aside } else { &mut *transcript };
            let quiet = |event: AgentEvent| {
                if matches!(event, AgentEvent::ToolStarted { .. }) {
                    emit(event);
                }
            };
            let emit_answer: Emit<'_> = if offering { &quiet } else { emit };
            let answer = tokio::select! {
                biased;
                () = cancel.cancelled() => None,
                answer = self.complete(chat, &book, &mut drafts, told, emit_answer) => Some(answer),
            };
            if offering && let Some(Err(error)) = &answer {
                tracing::warn!(%error, "no directions could be offered");
                return Ok(End::Finished { step_limit_reached: false });
            }
            if offering {
                drafts = Drafts::default();
            }
            let completion = match answer {
                Some(Ok(completion)) => completion,
                interrupted => {
                    rescue(drafts, context, &book, emit)?;
                    return Ok(match interrupted {
                        Some(Err(error)) => End::Failed(error),
                        _ => End::Cancelled,
                    });
                }
            };
            context.charge(&context.settings.text_model, completion.usage);
            if completion.finish == FinishReason::ContentFilter {
                rescue(drafts, context, &book, emit)?;
                return Ok(End::Failed(Error::Refused("content filter".into())));
            }
            if completion.tool_calls.is_empty() {
                if offering {
                    return Ok(End::Finished { step_limit_reached: false });
                }
                let drew_cover = transcript.actions.iter().any(|a| a.tool == CREATE_COVER);
                let reminder = match &mut beginning {
                    Some(beginning) => beginning.reminder(
                        &context.load_book()?,
                        &self.library.context(&request.book)?,
                        drew_cover,
                    ),
                    None => None,
                };
                // Before the directions: once those are on the page, they can be followed.
                if reminder.is_none()
                    && context.settings.second_reader
                    && self.review_new(context, cancel, emit, transcript).await == Review::Cancelled
                {
                    // The text is there: stopping the reader is not stopping the writer.
                    return Ok(End::Finished { step_limit_reached: false });
                }
                let reminder = match reminder {
                    Some(reminder) => reminder,
                    None if self.should_offer(request, context, transcript)? => {
                        offering = true;
                        crossroads::question(context.skills)
                    }
                    None => return Ok(End::Finished { step_limit_reached: false }),
                };
                // Models refuse conversations with an empty answer.
                let text = if completion.text.trim().is_empty() {
                    "Done.".into()
                } else {
                    completion.text
                };
                messages.push(Message::Assistant(Completion { text, ..Default::default() }));
                messages.push(Message::User(reminder));
                continue;
            }

            let cut_off = completion.finish == FinishReason::Length;
            let calls = completion.tool_calls.clone();
            messages.push(Message::Assistant(completion));
            for call in calls {
                let result = tokio::select! {
                    biased;
                    () = cancel.cancelled() => return Ok(End::Cancelled),
                    result = self.call_tool(&call.name, &call.arguments, context, offering) => result,
                };
                let content = match result {
                    Ok(output) => {
                        transcript.actions.push(ActionRecord {
                            tool: call.name.clone(),
                            target: output.target.clone(),
                            ok: true,
                        });
                        if let Some(change) = output.change {
                            emit(AgentEvent::Changed { change });
                        }
                        emit(AgentEvent::ToolFinished {
                            tool: call.name,
                            target: output.target,
                            ok: true,
                        });
                        output.content
                    }
                    Err(error) => {
                        tracing::warn!(tool = %call.name, %error, "tool failed");
                        transcript.actions.push(ActionRecord {
                            tool: call.name.clone(),
                            target: String::new(),
                            ok: false,
                        });
                        emit(AgentEvent::ToolFinished {
                            tool: call.name,
                            target: String::new(),
                            ok: false,
                        });
                        // Without credits or a valid key every further step fails too.
                        if matches!(error, Error::Unauthorized | Error::PaymentRequired) {
                            return Ok(End::Failed(error));
                        }
                        if cut_off {
                            "Error: your answer hit the output limit, so these arguments are \
                             incomplete and nothing was saved. Write the text in shorter parts \
                             with append_to_chapter."
                                .into()
                        } else {
                            format!("Error: {error}")
                        }
                    }
                };
                messages.push(Message::ToolResult { call_id: call.id, content });
            }
            if offering && !context.load_book()?.directions().is_empty() {
                return Ok(End::Finished { step_limit_reached: false });
            }
        }
        Ok(End::Finished { step_limit_reached: !offering })
    }

    fn should_offer(
        &self,
        request: &RunRequest,
        context: &ToolContext<'_>,
        transcript: &Transcript,
    ) -> Result<bool> {
        let skill = request.skill.as_deref();
        Ok(context.settings.offer_directions
            && crossroads::is_reached(&context.load_book()?, skill, &transcript.actions))
    }

    fn opening(&self, request: &RunRequest, context: &ToolContext<'_>) -> Result<Vec<Message>> {
        let book = context.load_book()?;
        let entries = self.library.context(&request.book)?;
        let conversation = self.library.conversation(&request.book)?;
        let open = request
            .chapter
            .as_ref()
            .and_then(|id| book.chapters.iter().position(|chapter| &chapter.id == id))
            .map(|index| {
                let chapter = self.library.chapter(&request.book, &book.chapters[index].id)?;
                Ok::<_, Error>((index + 1, chapter.content))
            })
            .transpose()?;
        let material = Material {
            book: &book,
            context: &entries,
            conversation: &conversation,
            open_chapter: open.as_ref().map(|(number, text)| (*number, text.as_str())),
        };
        Ok(prompt::opening(request, &material, context.settings, context.skills))
    }

    /// One model call of a run with tools.
    pub(crate) async fn complete(
        &self,
        request: ChatRequest,
        book: &Book,
        drafts: &mut Drafts,
        transcript: &mut Transcript,
        emit: Emit<'_>,
    ) -> Result<Completion> {
        let mut sink = |event: StreamEvent| {
            match &event {
                StreamEvent::Text(delta) => {
                    transcript.text.push_str(delta);
                    emit(AgentEvent::Text { delta: delta.clone() });
                }
                StreamEvent::ToolCallStarted { name, .. } => {
                    emit(AgentEvent::ToolStarted { tool: name.clone() });
                }
                StreamEvent::ToolCallArguments { .. } => {}
            }
            if let Some(prose) = drafts.observe(&event, book) {
                emit(prose);
            }
        };
        self.stream(request, &mut sink).await
    }

    /// One model call, repeated after a temporary failure if nothing was shown yet.
    pub(crate) async fn stream(
        &self,
        request: ChatRequest,
        sink: StreamSink<'_>,
    ) -> Result<Completion> {
        let mut delays = RETRY_DELAYS.iter();
        loop {
            let mut started = false;
            let mut watched = |event: StreamEvent| {
                started = true;
                sink(event);
            };
            let result = self.text.complete(request.clone(), &mut watched).await;
            match (result, delays.next()) {
                (Err(Error::RateLimited | Error::Network(_)), Some(delay)) if !started => {
                    tokio::time::sleep(*delay).await;
                }
                (result, _) => return result,
            }
        }
    }

    async fn call_tool(
        &self,
        name: &str,
        arguments: &str,
        context: &ToolContext<'_>,
        offering: bool,
    ) -> Result<tools::ToolOutput> {
        // The other tools stay in the request, so the provider can reuse what it has read.
        if offering && name != OFFER_DIRECTIONS {
            return Err(Error::Invalid(format!("only {OFFER_DIRECTIONS} can be used now")));
        }
        let tool = self
            .tools
            .iter()
            .find(|tool| tool.spec().name == name && tool.is_available(context.settings))
            .ok_or_else(|| Error::Invalid(format!("there is no tool named {name}")))?;
        let arguments = if arguments.trim().is_empty() { "{}" } else { arguments };
        let arguments: Value = serde_json::from_str(arguments)
            .map_err(|error| Error::Invalid(format!("arguments are not valid JSON: {error}")))?;
        tool.run(context, arguments).await
    }
}

fn rescue(drafts: Drafts, context: &ToolContext<'_>, book: &Book, emit: Emit<'_>) -> Result<()> {
    if drafts.has_prose() {
        context.prepare_change()?;
        if drafts.rescue(context.library, context.book, book)? {
            for chapter in &book.chapters {
                emit(AgentEvent::Changed { change: Change::Chapter { id: chapter.id.clone() } });
            }
        }
    }
    Ok(())
}
