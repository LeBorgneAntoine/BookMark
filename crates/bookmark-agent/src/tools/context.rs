use async_trait::async_trait;
use bookmark_core::{
    Error, Result,
    ai::ToolSpec,
    context::{ContextData, ContextKind, find_by_name},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Tool, ToolContext, ToolOutput, parse};
use crate::events::Change;

pub struct ReadContext;

#[derive(Deserialize)]
struct ReadArgs {
    name: String,
}

#[async_trait]
impl Tool for ReadContext {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "read_context",
            description: "Read everything recorded about a character, place, relationship or other context entry.",
            parameters: json!({
                "type": "object",
                "properties": {"name": {"type": "string", "description": "Name as listed in the context"}},
                "required": ["name"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: ReadArgs = parse(args)?;
        let entries = context.library.context(context.book)?;
        let entry = find_by_name(&entries, &args.name)
            .ok_or_else(|| Error::Invalid(format!("there is no entry named {}", args.name)))?;
        let related: Vec<_> = entry
            .data
            .related
            .iter()
            .filter_map(|id| entries.iter().find(|e| &e.id == id))
            .map(|e| e.data.name.as_str())
            .collect();
        let content = json!({
            "kind": entry.data.kind,
            "name": entry.data.name,
            "summary": entry.data.summary,
            "details": entry.data.details,
            "related": related,
        });
        Ok(ToolOutput {
            content: content.to_string(),
            target: entry.data.name.clone(),
            change: None,
        })
    }
}

pub struct SaveContext;

#[derive(Deserialize)]
struct SaveArgs {
    kind: ContextKind,
    name: String,
    summary: String,
    #[serde(default)]
    details: String,
    #[serde(default)]
    related: Vec<String>,
}

#[async_trait]
impl Tool for SaveContext {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "save_context",
            description: "Record something every agent must remember. An entry with the same name is replaced, so read it first and keep what is still true.",
            parameters: json!({
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ContextKind::ALL.map(ContextKind::as_str)},
                    "name": {"type": "string"},
                    "summary": {"type": "string", "description": "One line, always visible to every agent"},
                    "details": {"type": "string", "description": "Full notes in Markdown"},
                    "related": {"type": "array", "items": {"type": "string"}, "description": "Names of other entries this one is about"},
                },
                "required": ["kind", "name", "summary"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: SaveArgs = parse(args)?;
        let entries = context.library.context(context.book)?;
        let existing = find_by_name(&entries, &args.name);
        let (related, unknown): (Vec<_>, Vec<_>) = args
            .related
            .iter()
            .map(|name| (name, find_by_name(&entries, name)))
            .partition(|(_, entry)| entry.is_some());
        let data = ContextData {
            kind: args.kind,
            name: args.name,
            summary: args.summary,
            details: args.details,
            pinned: existing.is_some_and(|e| e.data.pinned),
            related: related.into_iter().filter_map(|(_, e)| Some(e?.id.clone())).collect(),
            portrait: None,
        };
        context.prepare_change()?;
        let id = existing.map(|e| e.id.clone());
        let entry = context.library.save_context(context.book, id, data)?;
        let mut content = String::from("Saved.");
        if !unknown.is_empty() {
            let names: Vec<_> = unknown.into_iter().map(|(name, _)| name.as_str()).collect();
            content.push_str(&format!(
                " Not linked, because they have no entry yet: {}.",
                names.join(", ")
            ));
        }
        Ok(ToolOutput { content, target: entry.data.name, change: Some(Change::Context) })
    }
}
