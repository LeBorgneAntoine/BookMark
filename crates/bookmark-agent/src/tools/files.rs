//! The files the author gave, now or earlier in the conversation.

use async_trait::async_trait;
use bookmark_core::{Error, Result, ai::ToolSpec, attachment::Attachment, id::ChapterId};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Tool, ToolContext, ToolOutput, chapter_by_number, parse};
use crate::{events::Change, files, text::insert_image};

/// The latest file a model may mean by a name. Small models shorten them.
fn find<'a>(files: &[&'a Attachment], name: &str) -> Result<&'a Attachment> {
    let name = name.trim().to_lowercase();
    let same = files.iter().find(|file| file.name.to_lowercase() == name);
    let alike = || files.iter().find(|f| !name.is_empty() && f.name.to_lowercase().contains(&name));
    let only = || files.first().filter(|_| files.len() == 1);
    same.or_else(alike).or_else(only).copied().ok_or_else(|| {
        let known: Vec<_> = files.iter().map(|file| file.name.as_str()).collect();
        Error::Invalid(format!("there is no file “{name}”; the author gave: {}", known.join(", ")))
    })
}

pub struct ReadDocument;

#[derive(Deserialize)]
struct ReadArgs {
    name: String,
    #[serde(default = "first", deserialize_with = "super::number")]
    part: usize,
}

fn first() -> usize {
    1
}

#[async_trait]
impl Tool for ReadDocument {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: super::READ_DOCUMENT,
            description: "Read a document the author gave with this request or an earlier one. Long documents come in parts.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "Name of the file"},
                    "part": {"type": "integer", "minimum": 1, "description": "Which part, 1 by default"},
                },
                "required": ["name"],
            }),
        }
    }

    fn is_available(&self, context: &ToolContext<'_>) -> bool {
        context.files.iter().any(|file| file.document().is_some())
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: ReadArgs = parse(args)?;
        let documents = context.files.iter().filter(|file| file.document().is_some());
        let documents: Vec<_> = documents.collect();
        let file = find(&documents, &args.name)?;
        let id = file.document().ok_or(Error::NotFound { what: "document" })?;
        let text = context.library.document(context.book, id)?;
        let content = files::part(&file.name, &text, args.part).ok_or_else(|| {
            let count = files::parts(&text).len();
            Error::Invalid(format!("this document has {count} parts"))
        })?;
        Ok(ToolOutput { content, target: file.name.clone(), change: None })
    }
}

pub struct UsePicture;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Place {
    Cover,
    Chapter,
}

#[derive(Deserialize)]
struct UseArgs {
    picture: String,
    place: Place,
    #[serde(default, deserialize_with = "some_number")]
    chapter: Option<usize>,
    #[serde(default)]
    caption: String,
    after_text: Option<String>,
}

fn some_number<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<usize>, D::Error> {
    #[derive(Deserialize)]
    struct Number(#[serde(deserialize_with = "super::number")] usize);
    Ok(Option::<Number>::deserialize(from)?.map(|number| number.0))
}

#[async_trait]
impl Tool for UsePicture {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: super::USE_PICTURE,
            description: "Print a picture the author gave, exactly as it is, on the cover or in a chapter. Free. To draw a new picture, use the other tools.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "picture": {"type": "string", "description": "Name of the picture's file"},
                    "place": {"type": "string", "enum": ["cover", "chapter"]},
                    "chapter": {"type": "integer", "minimum": 1, "description": "Chapter number, for a picture in a chapter"},
                    "caption": {"type": "string", "description": "Short caption in the book's language, or empty"},
                    "after_text": {"type": "string", "description": "Words copied from the paragraph the picture follows. Leave out to place it at the end."},
                },
                "required": ["picture", "place"],
            }),
        }
    }

    fn is_available(&self, context: &ToolContext<'_>) -> bool {
        context.files.iter().any(|file| file.picture().is_some())
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: UseArgs = parse(args)?;
        let pictures = context.files.iter().filter(|file| file.picture().is_some());
        let pictures: Vec<_> = pictures.collect();
        let file = find(&pictures, &args.picture)?;
        let picture = file.picture().ok_or(Error::NotFound { what: "image" })?;
        let book = context.load_book()?;
        match args.place {
            Place::Cover => {
                context.prepare_change()?;
                context.library.set_cover(context.book, Some(picture.clone()), None)?;
                Ok(ToolOutput {
                    content: "The picture is on the cover.".into(),
                    target: file.name.clone(),
                    change: Some(Change::Book),
                })
            }
            Place::Chapter => {
                let number = args.chapter.ok_or_else(|| {
                    Error::Invalid("say which chapter the picture goes in".into())
                })?;
                let id: ChapterId = chapter_by_number(&book, number)?.id.clone();
                context.prepare_change()?;
                context.library.edit_chapter(context.book, &id, |current| {
                    Ok(insert_image(current, picture, &args.caption, args.after_text.as_deref()))
                })?;
                Ok(ToolOutput {
                    content: "The picture is in the chapter.".into(),
                    target: file.name.clone(),
                    change: Some(Change::Chapter { id }),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bookmark_core::{attachment::Content, id::ImageId};

    use super::*;

    #[test]
    fn finds_the_file_a_model_means() {
        let file = |name: &str| Attachment {
            name: name.into(),
            content: Content::Picture(ImageId::new()),
        };
        let files = [file("Ada.png"), file("harbour at night.jpg"), file("ada.png")];
        let all: Vec<_> = files.iter().collect();
        let found = |name: &str| find(&all, name).map(|file| &file.content);
        assert_eq!(found("ada.png").unwrap(), &files[0].content, "the latest comes first");
        assert_eq!(found("harbour").unwrap(), &files[1].content);
        assert!(found("").is_err() && found("Marec").is_err());
        assert!(find(&all[..1], "the portrait").is_ok());
    }
}
