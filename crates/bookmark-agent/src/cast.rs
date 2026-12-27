//! Notes on who is in each scene of a chapter, for the reader.

use bookmark_core::{
    Error, Result,
    ai::{ChatRequest, Message, ToolSpec},
    cast::{Cast, Presence, Scene},
    context::ContextKind,
    id::{BookId, ChapterId},
    settings::AiSettings,
};
use serde::Deserialize;
use serde_json::json;

use crate::{draft::Drafts, prompt, run::Agent, run::Transcript, skills::SkillRegistry};

pub const REPORT_CAST: &str = "report_cast";

const ATTEMPTS: usize = 2;

#[derive(Deserialize)]
struct Args {
    scenes: Vec<SceneArgs>,
}

#[derive(Deserialize)]
struct SceneArgs {
    #[serde(default)]
    start: String,
    #[serde(default)]
    present: Vec<PresenceArgs>,
}

#[derive(Deserialize)]
struct PresenceArgs {
    name: String,
    #[serde(default)]
    why: String,
}

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: REPORT_CAST,
        description: "Give the scenes of the chapter, in order, with everybody who is in them.",
        parameters: json!({
            "type": "object",
            "properties": {
                "scenes": {
                    "type": "array",
                    "minItems": 1,
                    "items": {
                        "type": "object",
                        "properties": {
                            "start": {"type": "string", "description": "The first six to twelve words of the scene, copied exactly from the chapter"},
                            "present": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "name": {"type": "string", "description": "As in the list of characters, if they are in it"},
                                        "why": {"type": "string", "description": "Who they are at this point and why they are here, in one short sentence, in the language of the book"},
                                    },
                                    "required": ["name", "why"],
                                },
                            },
                        },
                        "required": ["start", "present"],
                    },
                },
            },
            "required": ["scenes"],
        }),
    }
}

fn scenes(arguments: &str) -> Result<Vec<Scene>> {
    let args: Args = serde_json::from_str(arguments)
        .map_err(|error| Error::Invalid(format!("arguments: {error}")))?;
    let present = |present: Vec<PresenceArgs>| {
        present.into_iter().map(|one| Presence { name: one.name, why: one.why }).collect()
    };
    let scenes = args.scenes.into_iter();
    Ok(scenes.map(|scene| Scene { start: scene.start, present: present(scene.present) }).collect())
}

impl Agent {
    /// Has a chapter read to note who is in each of its scenes, and keeps the notes with it.
    pub async fn note_cast(
        &self,
        book: &BookId,
        chapter: &ChapterId,
        settings: &AiSettings,
    ) -> Result<()> {
        let skills = SkillRegistry::default();
        let context = self.context(book, settings, &skills);
        let whole = context.load_book()?;
        let content = context.library.chapter(book, chapter)?.content;
        if content.trim().is_empty() {
            return Err(Error::Invalid("there is no text to read".into()));
        }
        let entries = context.library.context(book)?;
        let names = entries.iter().filter(|entry| entry.data.kind == ContextKind::Character);
        let names: Vec<_> = names.map(|entry| entry.data.name.as_str()).collect();
        let mut messages = prompt::casting(&whole, chapter, &names, &content);
        let mut problem = Error::Provider("no notes on the characters came back".into());
        for _ in 0..ATTEMPTS {
            let request = ChatRequest {
                model: settings.text_model.clone(),
                messages: messages.clone(),
                tools: vec![spec()],
                temperature: None,
                max_output_tokens: settings.max_output_tokens,
            };
            let (mut drafts, mut aside) = (Drafts::default(), Transcript::default());
            let completion =
                self.complete(request, &whole, &mut drafts, &mut aside, &|_| {}).await?;
            context.charge(&settings.text_model, completion.usage);
            let call = completion.tool_calls.iter().find(|call| call.name == REPORT_CAST).cloned();
            let Some(call) = call else {
                messages.push(Message::User(format!(
                    "Nothing was sent. Call `{REPORT_CAST}` with the scenes of the chapter."
                )));
                continue;
            };
            match scenes(&call.arguments).and_then(|scenes| Cast::new(&content, scenes)) {
                Ok(cast) => return context.library.set_cast(book, chapter, cast),
                Err(error) => {
                    let answer = format!("Error: {error} Send the scenes again, corrected.");
                    let mut completion = completion;
                    // Every call must be answered, and only this one is.
                    completion.tool_calls.retain(|other| other.id == call.id);
                    messages.push(Message::Assistant(completion));
                    messages.push(Message::ToolResult { call_id: call.id, content: answer });
                    problem = error;
                }
            }
        }
        Err(problem)
    }
}
