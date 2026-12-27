use async_trait::async_trait;
use bookmark_core::{
    Error, Result,
    ai::ToolSpec,
    book::{BookDetails, Division},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    APPEND_TO_CHAPTER, Tool, ToolContext, ToolOutput, WRITE_CHAPTER, chapter_by_number, parse,
};
use crate::{
    events::Change,
    prompt::chapter_list,
    text::{append_block, replace_once},
};

fn number() -> Value {
    json!({"type": "integer", "minimum": 1, "description": "Chapter number"})
}

pub struct ReadChapter;

#[derive(Deserialize)]
struct ReadArgs {
    #[serde(deserialize_with = "super::number")]
    chapter: usize,
}

#[async_trait]
impl Tool for ReadChapter {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "read_chapter",
            description: "Read the full text of a chapter, in Markdown.",
            parameters: json!({
                "type": "object",
                "properties": {"chapter": number()},
                "required": ["chapter"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: ReadArgs = parse(args)?;
        let book = context.load_book()?;
        let meta = chapter_by_number(&book, args.chapter)?;
        let content = context.library.chapter(context.book, &meta.id)?.content;
        Ok(ToolOutput {
            content: if content.trim().is_empty() {
                "(this chapter is empty)".into()
            } else {
                content
            },
            target: meta.title.clone(),
            change: None,
        })
    }
}

pub struct CreateChapter;

#[derive(Deserialize)]
struct CreateArgs {
    title: String,
    #[serde(default)]
    summary: String,
    position: Option<usize>,
}

#[async_trait]
impl Tool for CreateChapter {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "create_chapter",
            description: "Add an empty chapter to the book. Write its text afterwards with write_chapter.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": {"type": "string", "description": "Title only, without a number"},
                    "summary": {"type": "string", "description": "What happens, in two sentences"},
                    "position": {"type": "integer", "minimum": 1, "description": "Number the chapter will have. Leave out to add it at the end."},
                },
                "required": ["title", "summary"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: CreateArgs = parse(args)?;
        context.prepare_change()?;
        let position = args.position.map(|p| p.saturating_sub(1));
        let chapter =
            context.library.create_chapter(context.book, &args.title, &args.summary, position)?;
        Ok(ToolOutput {
            content: format!("Created. Chapters are now:\n{}", chapter_list(&context.load_book()?)),
            target: chapter.title,
            change: Some(Change::Book),
        })
    }
}

#[derive(Deserialize)]
struct WriteArgs {
    #[serde(deserialize_with = "super::number")]
    chapter: usize,
    content: String,
}

fn write_parameters(content: &str) -> Value {
    json!({
        "type": "object",
        // `chapter` comes first so the text can be shown while it is being written.
        "properties": {
            "chapter": number(),
            "content": {"type": "string", "description": content},
        },
        "required": ["chapter", "content"],
    })
}

fn write(
    context: &ToolContext<'_>,
    args: Value,
    edit: impl FnOnce(&str, &str) -> String,
) -> Result<ToolOutput> {
    let args: WriteArgs = parse(args)?;
    if args.content.trim().is_empty() {
        return Err(Error::Invalid("content is empty".into()));
    }
    let meta = chapter_by_number(&context.load_book()?, args.chapter)?.clone();
    context.prepare_change()?;
    context
        .library
        .edit_chapter(context.book, &meta.id, |current| Ok(edit(current, &args.content)))?;
    context.library.withdraw_directions(context.book, &meta.id)?;
    context.ledger.add_written(&meta.id);
    let words = context.load_book()?.chapter(&meta.id)?.word_count;
    Ok(ToolOutput {
        content: format!("Saved. The chapter now has {words} words."),
        target: meta.title,
        change: Some(Change::Chapter { id: meta.id }),
    })
}

pub struct WriteChapter;

#[async_trait]
impl Tool for WriteChapter {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: WRITE_CHAPTER,
            description: "Set the full text of a chapter. This replaces any text it already has.",
            parameters: write_parameters("The whole chapter in Markdown, without its title"),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        write(context, args, |_, new| new.trim().to_owned())
    }
}

pub struct AppendToChapter;

#[async_trait]
impl Tool for AppendToChapter {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: APPEND_TO_CHAPTER,
            description: "Continue a chapter: add text after what it already has.",
            parameters: write_parameters("The new text only, in Markdown"),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        write(context, args, append_block)
    }
}

pub struct ReplacePassage;

#[derive(Deserialize)]
struct ReplaceArgs {
    #[serde(deserialize_with = "super::number")]
    chapter: usize,
    old_text: String,
    new_text: String,
}

#[async_trait]
impl Tool for ReplacePassage {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "replace_passage",
            description: "Replace one passage of a chapter and leave the rest untouched.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "chapter": number(),
                    "old_text": {"type": "string", "description": "The passage, copied exactly. It must appear only once."},
                    "new_text": {"type": "string", "description": "What to put in its place. Empty to remove the passage."},
                },
                "required": ["chapter", "old_text", "new_text"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: ReplaceArgs = parse(args)?;
        let meta = chapter_by_number(&context.load_book()?, args.chapter)?.clone();
        context.prepare_change()?;
        context.library.edit_chapter(context.book, &meta.id, |current| {
            replace_once(current, &args.old_text, &args.new_text)
        })?;
        Ok(ToolOutput {
            content: "Replaced.".into(),
            target: meta.title,
            change: Some(Change::Chapter { id: meta.id }),
        })
    }
}

pub struct UpdateChapter;

#[derive(Deserialize)]
struct UpdateArgs {
    #[serde(deserialize_with = "super::number")]
    chapter: usize,
    title: Option<String>,
    summary: Option<String>,
}

#[async_trait]
impl Tool for UpdateChapter {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "update_chapter",
            description: "Change the title or the summary of a chapter. Does not touch its text.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "chapter": number(),
                    "title": {"type": "string"},
                    "summary": {"type": "string", "description": "What happens, in two or three sentences"},
                },
                "required": ["chapter"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: UpdateArgs = parse(args)?;
        let id = chapter_by_number(&context.load_book()?, args.chapter)?.id.clone();
        context.prepare_change()?;
        let meta = context.library.update_chapter(
            context.book,
            &id,
            args.title.as_deref(),
            args.summary.as_deref(),
        )?;
        Ok(ToolOutput {
            content: "Updated.".into(),
            target: meta.title,
            change: Some(Change::Book),
        })
    }
}

pub struct UpdateBook;

#[derive(Deserialize)]
struct BookArgs {
    title: Option<String>,
    genre: Option<String>,
    synopsis: Option<String>,
    style_guide: Option<String>,
    language: Option<String>,
    division: Option<Division>,
}

#[async_trait]
impl Tool for UpdateBook {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "update_book",
            description: "Change the title, genre, synopsis, style guide, language or division of the book. Give only the fields to change.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": {"type": "string"},
                    "genre": {"type": "string"},
                    "synopsis": {"type": "string"},
                    "style_guide": {"type": "string", "description": "Point of view, tense, tone, rhythm, things to avoid"},
                    "language": {"type": "string", "description": "Code of the language the book is written in, such as en or fr"},
                    "division": {"type": "string", "enum": Division::ALL.map(Division::as_str), "description": "What the book is made of"},
                },
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: BookArgs = parse(args)?;
        if let Some(language) = &args.language {
            let code = language.split('-').next().unwrap_or_default().trim();
            if !(2..=3).contains(&code.len()) || !code.chars().all(|c| c.is_ascii_lowercase()) {
                return Err(Error::Invalid("language must be a code such as en or fr".into()));
            }
        }
        let current = context.load_book()?.details;
        let details = BookDetails {
            title: args.title.unwrap_or(current.title),
            genre: args.genre.unwrap_or(current.genre),
            synopsis: args.synopsis.unwrap_or(current.synopsis),
            style_guide: args.style_guide.unwrap_or(current.style_guide),
            author: current.author,
            language: args.language.unwrap_or(current.language),
            division: args.division.unwrap_or(current.division),
        };
        context.prepare_change()?;
        let book = context.library.update_details(context.book, details)?;
        Ok(ToolOutput {
            content: "Updated.".into(),
            target: book.details.title,
            change: Some(Change::Book),
        })
    }
}
