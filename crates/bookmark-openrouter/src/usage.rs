use bookmark_core::ai::Usage;
use serde::Deserialize;

/// The end of every answer, for text and for pictures.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct UsageEntry {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    prompt_tokens_details: Option<InputDetails>,
    cost: Option<f64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct InputDetails {
    cached_tokens: Option<u64>,
}

impl From<UsageEntry> for Usage {
    fn from(entry: UsageEntry) -> Self {
        Self {
            input_tokens: entry.prompt_tokens.unwrap_or(0),
            cached_tokens: entry.prompt_tokens_details.and_then(|d| d.cached_tokens).unwrap_or(0),
            output_tokens: entry.completion_tokens.unwrap_or(0),
            cost: entry.cost.unwrap_or(0.0),
        }
    }
}
