//! Ports to AI providers, independent of any vendor.

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Result;

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    System(String),
    User(String),
    /// The author's words, with pictures to look at.
    UserWithPictures {
        text: String,
        pictures: Vec<Picture>,
    },
    Assistant(Completion),
    ToolResult {
        call_id: String,
        content: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub name: String,
    pub media_type: &'static str,
    /// Shared, since every step of a run sends the whole conversation again.
    pub bytes: Arc<[u8]>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Raw JSON, exactly as the model produced it.
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON Schema of the arguments.
    pub parameters: Value,
}

#[derive(Debug, Clone)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub temperature: Option<f32>,
    pub max_output_tokens: u32,
}

/// Incremental output, in the order the model produces it.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// The provider has taken the request, under this name. It may be billed from now on.
    Accepted {
        id: String,
    },
    Text(String),
    ToolCallStarted {
        index: usize,
        name: String,
    },
    ToolCallArguments {
        index: usize,
        fragment: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FinishReason {
    #[default]
    Stop,
    ToolCalls,
    Length,
    ContentFilter,
}

/// What one request took, as reported by the provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub input_tokens: u64,
    /// The part of the input the provider had kept from an earlier request.
    pub cached_tokens: u64,
    pub output_tokens: u64,
    /// US dollars.
    pub cost: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Completion {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub finish: FinishReason,
    pub usage: Usage,
    /// Opaque reasoning blocks that must be sent back unchanged during tool use.
    pub reasoning: Vec<Value>,
}

pub type StreamSink<'a> = &'a mut (dyn FnMut(StreamEvent) + Send);

#[async_trait]
pub trait TextModel: Send + Sync {
    /// Runs one completion. Dropping the future cancels the request.
    async fn complete(&self, request: ChatRequest, sink: StreamSink<'_>) -> Result<Completion>;

    /// What an interrupted completion was billed, or `None` while it is not known.
    async fn spent(&self, id: &str) -> Result<Option<Usage>>;

    /// Whether a model can look at pictures. When in doubt, it can: the provider says so
    /// clearly when it is not true.
    async fn sees_pictures(&self, _model: &str) -> bool {
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageShape {
    Portrait,
    Landscape,
    Square,
}

#[derive(Debug, Clone)]
pub struct ImageRequest {
    pub model: String,
    pub prompt: String,
    pub shape: ImageShape,
}

#[derive(Debug, Clone)]
pub struct GeneratedImage {
    pub bytes: Vec<u8>,
    pub usage: Usage,
}

#[async_trait]
pub trait ImageModel: Send + Sync {
    async fn generate(&self, request: ImageRequest) -> Result<GeneratedImage>;
}

/// A page of the web.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub title: String,
    /// Always `http` or `https`.
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchRequest {
    /// The model that reads the pages and answers.
    pub model: String,
    pub instructions: String,
    pub question: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SearchAnswer {
    pub text: String,
    pub sources: Vec<Source>,
    /// Models may answer without searching.
    pub searched: bool,
    pub usage: Usage,
}

#[async_trait]
pub trait WebSearch: Send + Sync {
    async fn search(&self, request: SearchRequest) -> Result<SearchAnswer>;
}

/// What a model charges, in US dollars.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Price {
    /// Per million tokens. `cached` is for input the provider still remembers.
    Tokens { input: f64, output: f64, cached: Option<f64> },
    /// Per picture. `more` when some sizes or options cost more.
    Picture { from: f64, more: bool },
    /// Per million tokens of picture.
    PictureTokens(f64),
    /// Depends on the request, or not published.
    Unknown,
}

/// A model offered in the pickers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub context_length: Option<u32>,
    pub price: Price,
}

/// State of the configured API key. Never contains the key itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiKeyInfo {
    pub label: String,
    /// US dollars spent with this key.
    pub usage: f64,
    /// The same since the day, the week and the month began, in universal time.
    pub usage_daily: f64,
    pub usage_weekly: f64,
    pub usage_monthly: f64,
    /// The most this key may spend, if it has a limit.
    pub limit: Option<f64>,
    /// US dollars left, or `None` when the key has no limit.
    pub limit_remaining: Option<f64>,
    /// How often the limit starts again: `daily`, `weekly` or `monthly`.
    pub limit_reset: Option<String>,
    /// Requests to free models today, and how many are allowed.
    pub free_requests: Option<(u64, u64)>,
}

/// Money on the account, whichever key spends it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Credits {
    pub purchased: f64,
    pub used: f64,
}

impl Credits {
    pub fn left(&self) -> f64 {
        self.purchased - self.used
    }
}
