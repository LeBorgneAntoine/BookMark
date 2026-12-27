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
    server_tool_use_details: Option<ServerTools>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ServerTools {
    web_search_requests: Option<u64>,
}

impl UsageEntry {
    /// Searches made at OpenRouter during the request.
    pub(crate) fn searches(&self) -> u64 {
        self.server_tool_use_details
            .as_ref()
            .and_then(|tools| tools.web_search_requests)
            .unwrap_or(0)
    }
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

/// What OpenRouter remembers of a request, asked for afterwards.
#[derive(Deserialize)]
pub(crate) struct GenerationEntry {
    total_cost: Option<f64>,
    native_tokens_prompt: Option<u64>,
    native_tokens_completion: Option<u64>,
    native_tokens_cached: Option<u64>,
}

impl GenerationEntry {
    pub(crate) fn into_usage(self) -> Option<Usage> {
        Some(Usage {
            cost: self.total_cost?,
            input_tokens: self.native_tokens_prompt.unwrap_or(0),
            cached_tokens: self.native_tokens_cached.unwrap_or(0),
            output_tokens: self.native_tokens_completion.unwrap_or(0),
        })
    }
}
