use async_trait::async_trait;
use bookmark_core::{Error, Result, ai::ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Tool, ToolContext, ToolOutput, parse};

pub struct LoadSkill;

#[derive(Deserialize)]
struct Args {
    name: String,
}

#[async_trait]
impl Tool for LoadSkill {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: super::LOAD_SKILL,
            description: "Read the full instructions of a skill before doing that kind of work.",
            parameters: json!({
                "type": "object",
                "properties": {"name": {"type": "string", "description": "Name from the list of skills"}},
                "required": ["name"],
            }),
        }
    }

    async fn run(&self, context: &ToolContext<'_>, args: Value) -> Result<ToolOutput> {
        let args: Args = parse(args)?;
        let skill = context
            .skills
            .get(&args.name)
            .ok_or_else(|| Error::Invalid(format!("there is no skill named {}", args.name)))?;
        Ok(ToolOutput {
            content: skill.instructions.clone(),
            target: skill.name.clone(),
            change: None,
        })
    }
}
