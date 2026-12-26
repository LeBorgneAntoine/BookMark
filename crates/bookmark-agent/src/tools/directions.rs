use async_trait::async_trait;
use bookmark_core::{
    Result,
    ai::ToolSpec,
    book::{DIRECTIONS, Direction},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{OFFER_DIRECTIONS, Tool, ToolContext, ToolOutput, parse};
use crate::events::Change;

/// Changes nothing in the story, so it takes no checkpoint: there is nothing to undo.
pub struct OfferDirections;

#[derive(Deserialize)]
struct Args {
    directions: Vec<Direction>,
}

#[async_trait]
impl Tool for OfferDirections {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: OFFER_DIRECTIONS,
            description: "Offer the author three ways the story could go on after its last chapter. They are printed on the last page, where the author picks one.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "directions": {
                        "type": "array",
                        "minItems": DIRECTIONS,
                        "maxItems": DIRECTIONS,
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": {"type": "string", "description": "Two to six words: what happens"},
                                "text": {"type": "string", "description": "One sentence of 12 to 22 words that tempts without telling the result"},
                            },
                            "required": ["title", "text"],
                        },
                    },
                },
                "required": ["directions"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: Args = parse(args)?;
        context.library.offer_directions(context.book, args.directions)?;
        Ok(ToolOutput {
            content: "The author sees them on the last page and will pick one.".into(),
            target: String::new(),
            change: Some(Change::Book),
        })
    }
}
