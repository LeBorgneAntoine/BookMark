//! A second reader for what has just been written.
//!
//! It has a conversation of its own rather than the end of the writer's: somebody who did not
//! write the text sees more in it, the request stays short, and it can be another model. It
//! has a single tool and only makes remarks. The author changes the text, or does not.

use bookmark_core::{
    Error, Result,
    ai::{ChatRequest, Message, ToolSpec},
    conversation::ActionRecord,
    id::ChapterId,
    review::{MAX_REMARKS, RemarkKind, Suggestion},
};
use serde::Deserialize;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::{
    draft::Drafts,
    events::{AgentEvent, Change},
    prompt,
    run::{Agent, Emit, Transcript},
    tools::ToolContext,
};

/// How to read. A request with this skill is a review of the open chapter.
pub const REVIEW_SKILL: &str = "second-reader";
pub const REPORT_REMARKS: &str = "report_remarks";

/// Chapters read again at the end of one run, however many it wrote.
const MAX_CHAPTERS: usize = 3;
/// Small models often misquote. Told so, most of them get it right.
const ATTEMPTS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    Done,
    Cancelled,
}

#[derive(Deserialize)]
struct Args {
    remarks: Vec<RemarkArgs>,
}

#[derive(Deserialize)]
struct RemarkArgs {
    quote: String,
    /// Never guessed when it is missing: nothing would mean removing the quote.
    new_text: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    kind: String,
}

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: REPORT_REMARKS,
        description: "Give the author your remarks on the chapter, each with the text you propose instead. An empty list means that nothing needs to change.",
        parameters: json!({
            "type": "object",
            "properties": {
                "remarks": {
                    "type": "array",
                    "maxItems": MAX_REMARKS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "kind": {"type": "string", "enum": RemarkKind::ALL.map(RemarkKind::as_str)},
                            "quote": {"type": "string", "description": "The words to change, copied exactly. They must appear only once in the chapter."},
                            "new_text": {"type": "string", "description": "What to put in their place, ready to print. Empty to delete them."},
                            "note": {"type": "string", "description": "Why, in one sentence, in the language of the book. Never a secret the chapters have not told"},
                        },
                        "required": ["kind", "quote", "new_text", "note"],
                    },
                },
            },
            "required": ["remarks"],
        }),
    }
}

fn suggestions(arguments: &str) -> Result<Vec<Suggestion>> {
    let args: Args = serde_json::from_str(arguments)
        .map_err(|error| Error::Invalid(format!("arguments: {error}")))?;
    Ok(args
        .remarks
        .into_iter()
        .map(|remark| Suggestion {
            kind: RemarkKind::from_name(remark.kind.trim()).unwrap_or(RemarkKind::Flat),
            note: remark.note,
            quote: remark.quote,
            replacement: remark.new_text,
        })
        .collect())
}

impl Agent {
    /// Has the chapters written by a run read again. Whatever goes wrong, they are written:
    /// a failure only shows among the actions.
    pub(crate) async fn review_new(
        &self,
        context: &ToolContext<'_>,
        cancel: &CancellationToken,
        emit: Emit<'_>,
        transcript: &mut Transcript,
    ) -> Review {
        let written = context.ledger.written();
        for chapter in &written[written.len().saturating_sub(MAX_CHAPTERS)..] {
            match self.review(chapter, "", context, cancel, emit, transcript).await {
                Ok(Review::Done) => {}
                Ok(Review::Cancelled) => return Review::Cancelled,
                Err(error) => {
                    tracing::warn!(%error, "a chapter could not be read again");
                    // The next one would fail in the same way.
                    break;
                }
            }
        }
        Review::Done
    }

    /// Reads one chapter and leaves remarks on it. `wish` is what the author asked for.
    pub(crate) async fn review(
        &self,
        chapter: &ChapterId,
        wish: &str,
        context: &ToolContext<'_>,
        cancel: &CancellationToken,
        emit: Emit<'_>,
        transcript: &mut Transcript,
    ) -> Result<Review> {
        let title = context.load_book()?.chapter(chapter)?.title.clone();
        emit(AgentEvent::ToolStarted { tool: REPORT_REMARKS.into() });
        let result = tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(Review::Cancelled),
            result = self.read_again(chapter, wish, context) => result,
        };
        let (ok, target) = (result.is_ok(), title);
        let action = ActionRecord { tool: REPORT_REMARKS.into(), target: target.clone(), ok };
        transcript.actions.push(action);
        if ok {
            emit(AgentEvent::Changed { change: Change::Book });
        }
        emit(AgentEvent::ToolFinished { tool: REPORT_REMARKS.into(), target, ok });
        result.map(|()| Review::Done)
    }

    async fn read_again(
        &self,
        chapter: &ChapterId,
        wish: &str,
        context: &ToolContext<'_>,
    ) -> Result<()> {
        let book = context.load_book()?;
        let mut messages = {
            let number = book.chapters.iter().position(|c| &c.id == chapter).unwrap_or(0);
            let mut texts = Vec::new();
            for meta in &book.chapters[..=number] {
                texts.push(context.library.chapter(context.book, &meta.id)?.content);
            }
            let entries = context.library.context(context.book)?;
            prompt::reading(&book, &entries, &texts, wish, context.settings, context.skills)
        };
        let mut problem = Error::Provider("the second reader gave no remarks".into());
        for _ in 0..ATTEMPTS {
            let model = context.settings.reader();
            let request = ChatRequest {
                model: model.to_owned(),
                messages: messages.clone(),
                tools: vec![spec()],
                temperature: None,
                max_output_tokens: context.settings.max_output_tokens,
            };
            // What it says besides its remarks could spoil the story.
            let (mut drafts, mut aside) = (Drafts::default(), Transcript::default());
            let completion =
                self.complete(request, &book, &mut drafts, &mut aside, &|_| {}).await?;
            context.charge(model, completion.usage);
            let call = completion.tool_calls.iter().find(|call| call.name == REPORT_REMARKS);
            let Some(call) = call.cloned() else {
                messages.push(Message::User(format!(
                    "Nothing was sent. Call `{REPORT_REMARKS}` with your remarks."
                )));
                continue;
            };
            let kept = suggestions(&call.arguments).and_then(|suggestions| {
                context.library.review_chapter(context.book, chapter, suggestions)
            });
            match kept {
                Ok(_) => return Ok(()),
                Err(error @ Error::Invalid(_)) => {
                    let content = format!("Error: {error} Send your remarks again, corrected.");
                    let mut answer = completion;
                    // Every call must be answered, and only this one is.
                    answer.tool_calls.retain(|other| other.id == call.id);
                    messages.push(Message::Assistant(answer));
                    messages.push(Message::ToolResult { call_id: call.id, content });
                    problem = error;
                }
                Err(error) => return Err(error),
            }
        }
        Err(problem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_text_is_never_taken_for_a_deletion() {
        assert!(suggestions(r#"{"remarks":[{"quote":"The sea."}]}"#).is_err());
        let read = suggestions(r#"{"remarks":[{"quote":"a","new_text":"","kind":"odd"}]}"#);
        assert_eq!(read.unwrap()[0].kind, RemarkKind::Flat);
        assert!(suggestions(r#"{"remarks":[]}"#).unwrap().is_empty());
    }

    #[test]
    fn the_lesson_names_every_kind() {
        let skills = crate::SkillRegistry::load(None);
        let lesson = &skills.get(REVIEW_SKILL).unwrap().instructions;
        for kind in RemarkKind::ALL {
            assert!(lesson.contains(&format!("**{}**", kind.as_str())), "{kind:?}");
        }
        let properties = spec().parameters["properties"]["remarks"]["items"]["properties"].clone();
        for name in properties.as_object().map(serde_json::Map::keys).unwrap() {
            assert!(lesson.contains(&format!("**{name}**")), "{name}");
        }
    }

    #[test]
    fn the_schema_is_well_formed() {
        let item = spec().parameters["properties"]["remarks"]["items"].clone();
        for required in item["required"].as_array().unwrap() {
            assert!(item["properties"].get(required.as_str().unwrap()).is_some());
        }
    }
}
