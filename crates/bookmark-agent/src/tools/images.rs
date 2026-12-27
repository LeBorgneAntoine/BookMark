use async_trait::async_trait;
use bookmark_core::{
    Error, Result,
    ai::{ImageRequest, ImageShape, ToolSpec},
    book::ImageMeta,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{CREATE_COVER, Tool, ToolContext, ToolOutput, chapter_by_number, parse};
use crate::{events::Change, text::insert_image};

/// A picture that was paid, before it belongs to the book.
pub(crate) struct Picture {
    pub bytes: Vec<u8>,
    pub model: String,
}

pub(crate) async fn picture(
    context: &ToolContext<'_>,
    prompt: &str,
    shape: ImageShape,
) -> Result<Picture> {
    let (prompt, style) = (prompt.trim(), context.settings.image_style.trim());
    if prompt.is_empty() {
        return Err(Error::Invalid("prompt is empty".into()));
    }
    let model = &context.settings.image_model;
    let full = if style.is_empty() {
        prompt.to_owned()
    } else {
        format!("{prompt}\n\nArt direction: {style}")
    };
    let request = ImageRequest { model: model.clone(), prompt: full, shape };
    let image = context.images.generate(request).await?;
    context.charge(model, image.usage);
    Ok(Picture { bytes: image.bytes, model: model.clone() })
}

async fn draw(context: &ToolContext<'_>, prompt: &str, shape: ImageShape) -> Result<ImageMeta> {
    let image = picture(context, prompt, shape).await?;
    context.prepare_change()?;
    context.library.add_image(context.book, &image.bytes, prompt, &image.model)
}

pub struct IllustrateChapter;

#[derive(Deserialize)]
struct IllustrateArgs {
    #[serde(deserialize_with = "super::number")]
    chapter: usize,
    prompt: String,
    #[serde(default)]
    caption: String,
    after_text: Option<String>,
    shape: Option<ImageShape>,
}

#[async_trait]
impl Tool for IllustrateChapter {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: super::ILLUSTRATE_CHAPTER,
            description: "Generate an illustration and place it in a chapter. Costs money: one per request unless asked otherwise.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "chapter": {"type": "integer", "minimum": 1, "description": "Chapter number"},
                    "prompt": {"type": "string", "description": "Complete description for an image model that knows nothing about the book"},
                    "caption": {"type": "string", "description": "Short caption in the book's language, or empty"},
                    "after_text": {"type": "string", "description": "Words copied from the paragraph the picture follows. Leave out to place it at the end."},
                    "shape": {"type": "string", "enum": ["landscape", "portrait", "square"]},
                },
                "required": ["chapter", "prompt"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: IllustrateArgs = parse(args)?;
        let meta = chapter_by_number(&context.load_book()?, args.chapter)?.clone();
        let shape = args.shape.unwrap_or(ImageShape::Landscape);
        let image = draw(context, &args.prompt, shape).await?;
        context.library.edit_chapter(context.book, &meta.id, |current| {
            Ok(insert_image(current, &image.id, &args.caption, args.after_text.as_deref()))
        })?;
        Ok(ToolOutput {
            content: "The illustration is in the chapter.".into(),
            target: meta.title,
            change: Some(Change::Chapter { id: meta.id }),
        })
    }
}

pub struct CreateCover;

#[derive(Deserialize)]
struct CoverArgs {
    prompt: String,
}

#[async_trait]
impl Tool for CreateCover {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: CREATE_COVER,
            description: "Generate a cover picture and use it for the book. The title and author are printed over it by the application. Costs money.",
            parameters: json!({
                "type": "object",
                "properties": {"prompt": {"type": "string", "description": "Complete description of the picture, without any text in it"}},
                "required": ["prompt"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: CoverArgs = parse(args)?;
        let image = draw(context, &args.prompt, ImageShape::Portrait).await?;
        let book = context.library.set_cover(context.book, Some(image.id), None)?;
        Ok(ToolOutput {
            content: "The cover is in place.".into(),
            target: book.details.title,
            change: Some(Change::Book),
        })
    }
}
