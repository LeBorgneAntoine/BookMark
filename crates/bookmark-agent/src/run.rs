use std::{sync::Arc, time::Duration};

use bookmark_core::{
    Error, Library, Result,
    ai::{
        ChatRequest, Completion, FinishReason, ImageModel, Message, StreamEvent, TextModel,
        WebSearch,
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
    beginning::{Beginning, START_BOOK},
    draft::Drafts,
    events::{AgentEvent, Change},
    prompt::{self, Material},
    skills::SkillRegistry,
    tools::{self, CREATE_COVER, Ledger, Tool, ToolContext},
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

enum End {
    Finished { step_limit_reached: bool },
    Cancelled,
    Failed(Error),
}

/// What the author will find in the conversation afterwards.
#[derive(Default)]
struct Transcript {
    text: String,
    actions: Vec<ActionRecord>,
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
        let mut transcript = Transcript::default();
        let end = match self.steps(&request, &context, cancel, emit, &mut transcript).await {
            Ok(end) => end,
            Err(error) => End::Failed(error),
        };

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
        emit(match end {
            End::Finished { step_limit_reached } => {
                AgentEvent::Finished { cost, step_limit_reached }
            }
            End::Cancelled => AgentEvent::Cancelled,
            End::Failed(error) => {
                AgentEvent::Failed { code: error.code().into(), message: error.to_string() }
            }
        });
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
            if !transcript.text.is_empty() && !transcript.text.ends_with('\n') {
                transcript.text.push_str("\n\n");
                emit(AgentEvent::Text { delta: "\n\n".into() });
            }
            let answer = tokio::select! {
                biased;
                () = cancel.cancelled() => None,
                answer = self.complete(chat, &book, &mut drafts, transcript, emit) => Some(answer),
            };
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
                let drew_cover = transcript.actions.iter().any(|a| a.tool == CREATE_COVER);
                let reminder = match &mut beginning {
                    Some(beginning) => beginning.reminder(
                        &context.load_book()?,
                        &self.library.context(&request.book)?,
                        drew_cover,
                    ),
                    None => None,
                };
                let Some(reminder) = reminder else {
                    return Ok(End::Finished { step_limit_reached: false });
                };
                // Models refuse conversations with an empty answer.
                let text = if completion.text.trim().is_empty() {
                    "I am not done.".into()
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
                    result = self.call_tool(&call.name, &call.arguments, context) => result,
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
        }
        Ok(End::Finished { step_limit_reached: true })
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

    /// One model call, repeated after a temporary failure if nothing was shown yet.
    async fn complete(
        &self,
        request: ChatRequest,
        book: &Book,
        drafts: &mut Drafts,
        transcript: &mut Transcript,
        emit: Emit<'_>,
    ) -> Result<Completion> {
        let mut delays = RETRY_DELAYS.iter();
        loop {
            let mut started = false;
            let mut sink = |event: StreamEvent| {
                started = true;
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
            let result = self.text.complete(request.clone(), &mut sink).await;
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
    ) -> Result<tools::ToolOutput> {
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
