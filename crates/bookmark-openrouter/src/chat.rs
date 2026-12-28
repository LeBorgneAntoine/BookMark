use async_trait::async_trait;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bookmark_core::{
    Error, Result,
    ai::{
        ChatRequest, Completion, FinishReason, Message, StreamEvent, StreamSink, TextModel,
        ToolCall, Usage,
    },
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    client::{ApiError, OpenRouter, api_error, check, json as decode, network, send},
    sse::SseDecoder,
    usage::{GenerationEntry, UsageEntry},
};

#[derive(Deserialize)]
struct Chunk {
    #[serde(default)]
    id: String,
    #[serde(default)]
    choices: Vec<Choice>,
    usage: Option<UsageEntry>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct Choice {
    #[serde(default)]
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct Delta {
    content: Option<String>,
    tool_calls: Option<Vec<ToolCallDelta>>,
    reasoning_details: Option<Vec<Value>>,
}

#[derive(Deserialize)]
struct ToolCallDelta {
    index: Option<usize>,
    id: Option<String>,
    function: Option<FunctionDelta>,
}

#[derive(Deserialize)]
struct FunctionDelta {
    name: Option<String>,
    arguments: Option<String>,
}

#[async_trait]
impl TextModel for OpenRouter {
    async fn complete(&self, request: ChatRequest, sink: StreamSink<'_>) -> Result<Completion> {
        let request = self.post(self.http(), "/chat/completions")?.json(&body(&request));
        let mut stream = send(request).await?.bytes_stream();
        let mut decoder = SseDecoder::default();
        let mut accumulator = Accumulator::default();
        while let Some(chunk) = stream.next().await {
            for event in decoder.push(&chunk.map_err(network)?) {
                if event == "[DONE]" {
                    return accumulator.finish();
                }
                accumulator.apply(&event, sink)?;
            }
        }
        if accumulator.finished {
            return accumulator.finish();
        }
        Err(Error::Network("the response stopped before it was complete".into()))
    }

    async fn spent(&self, id: &str) -> Result<Option<Usage>> {
        #[derive(Deserialize)]
        struct Body {
            data: GenerationEntry,
        }
        let request = self.authorised(self.http().get(self.url("/generation")))?;
        let response = request.query(&[("id", id)]).send().await.map_err(network)?;
        // It takes OpenRouter some time to know.
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let Body { data } = decode(check(response).await?).await?;
        Ok(data.into_usage())
    }

    async fn sees_pictures(&self, model: &str) -> bool {
        self.sight(model).await.unwrap_or(true)
    }
}

fn body(request: &ChatRequest) -> Value {
    let mut body = json!({
        "model": request.model,
        "messages": request.messages.iter().map(message).collect::<Vec<_>>(),
        "max_tokens": request.max_output_tokens,
        "stream": true,
    });
    if let Some(temperature) = request.temperature {
        body["temperature"] = json!(temperature);
    }
    if !request.tools.is_empty() {
        body["tools"] = request
            .tools
            .iter()
            .map(|tool| {
                json!({"type": "function", "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                }})
            })
            .collect();
    }
    body
}

fn message(message: &Message) -> Value {
    match message {
        Message::System(content) => json!({"role": "system", "content": content}),
        Message::User(content) => json!({"role": "user", "content": content}),
        Message::UserWithPictures { text, pictures } => {
            let mut parts = vec![json!({"type": "text", "text": text})];
            for picture in pictures {
                let data = STANDARD.encode(&picture.bytes);
                let url = format!("data:{};base64,{data}", picture.media_type);
                parts.push(json!({"type": "text", "text": format!("Picture: {}", picture.name)}));
                parts.push(json!({"type": "image_url", "image_url": {"url": url}}));
            }
            json!({"role": "user", "content": parts})
        }
        Message::ToolResult { call_id, content } => {
            json!({"role": "tool", "tool_call_id": call_id, "content": content})
        }
        Message::Assistant(completion) => {
            let mut value = json!({"role": "assistant", "content": completion.text});
            if !completion.tool_calls.is_empty() {
                if completion.text.is_empty() {
                    value["content"] = Value::Null;
                }
                value["tool_calls"] = completion
                    .tool_calls
                    .iter()
                    .map(|call| {
                        json!({"id": call.id, "type": "function", "function": {
                            "name": call.name,
                            "arguments": call.arguments,
                        }})
                    })
                    .collect();
            }
            if !completion.reasoning.is_empty() {
                value["reasoning_details"] = Value::Array(completion.reasoning.clone());
            }
            value
        }
    }
}

#[derive(Default)]
struct Accumulator {
    completion: Completion,
    accepted: bool,
    /// The number the provider gave each tool call.
    indexes: Vec<Option<usize>>,
    /// The provider gave up in the middle.
    broken: bool,
    finished: bool,
}

impl Accumulator {
    fn finish(mut self) -> Result<Completion> {
        if self.broken {
            return Err(Error::Provider("the provider gave up in the middle of its answer".into()));
        }
        // The result of a call has to say which one it answers.
        for (index, call) in self.completion.tool_calls.iter_mut().enumerate() {
            if call.id.is_empty() {
                call.id = format!("call_{index}");
            }
        }
        Ok(self.completion)
    }

    fn apply(&mut self, event: &str, sink: StreamSink<'_>) -> Result<()> {
        let chunk: Chunk = serde_json::from_str(event)
            .map_err(|error| Error::Provider(format!("unexpected stream event: {error}")))?;
        if !chunk.id.is_empty() && !std::mem::replace(&mut self.accepted, true) {
            sink(StreamEvent::Accepted { id: chunk.id });
        }
        if let Some(error) = chunk.error {
            let status = error.code.as_u64().and_then(|c| u16::try_from(c).ok()).unwrap_or(500);
            return Err(api_error(status, error.message));
        }
        if let Some(usage) = chunk.usage {
            self.completion.usage = usage.into();
        }
        for choice in chunk.choices {
            self.apply_delta(choice.delta, sink);
            if let Some(reason) = choice.finish_reason {
                self.finished = true;
                self.broken = reason == "error";
                self.completion.finish = match reason.as_str() {
                    "tool_calls" => FinishReason::ToolCalls,
                    "length" => FinishReason::Length,
                    "content_filter" => FinishReason::ContentFilter,
                    _ => FinishReason::Stop,
                };
            }
        }
        Ok(())
    }

    fn apply_delta(&mut self, delta: Delta, sink: StreamSink<'_>) {
        if let Some(text) = delta.content.filter(|t| !t.is_empty()) {
            self.completion.text.push_str(&text);
            sink(StreamEvent::Text(text));
        }
        for call in delta.tool_calls.unwrap_or_default() {
            self.apply_tool_call(call, sink);
        }
        for detail in delta.reasoning_details.unwrap_or_default() {
            merge_reasoning(&mut self.completion.reasoning, detail);
        }
    }

    fn apply_tool_call(&mut self, delta: ToolCallDelta, sink: StreamSink<'_>) {
        let calls = &mut self.completion.tool_calls;
        let names = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
        let begins = delta.function.as_ref().is_some_and(|function| names(&function.name));
        // Some providers leave the number out, or give the same one to every call. Another
        // name with another identifier is another call all the same.
        let known = match delta.index {
            Some(_) => self.indexes.iter().rposition(|index| *index == delta.index),
            None => calls.len().checked_sub(1),
        };
        let known = known.filter(|at| {
            let same = !names(&delta.id) || delta.id.as_ref() == Some(&calls[*at].id);
            !begins || calls[*at].name.is_empty() || same
        });
        let index = known.unwrap_or(calls.len());
        if known.is_none() {
            calls.push(ToolCall::default());
            self.indexes.push(delta.index);
        }
        let call = &mut calls[index];
        if let Some(id) = delta.id.filter(|id| !id.is_empty()) {
            call.id = id;
        }
        let Some(function) = delta.function else { return };
        if let Some(name) = function.name.filter(|n| !n.is_empty() && call.name.is_empty()) {
            call.name.clone_from(&name);
            sink(StreamEvent::ToolCallStarted { index, name });
        }
        if let Some(fragment) = function.arguments.filter(|a| !a.is_empty()) {
            call.arguments.push_str(&fragment);
            sink(StreamEvent::ToolCallArguments { index, fragment });
        }
    }
}

/// Reasoning blocks arrive in pieces. Pieces of one block share a type and an index;
/// their text is concatenated and the last non-null metadata wins.
fn merge_reasoning(blocks: &mut Vec<Value>, piece: Value) {
    let same_block = |last: &Value| {
        last["type"] == piece["type"] && last["index"] == piece["index"] && !last["index"].is_null()
    };
    let Some(last) = blocks.last_mut().filter(|last| same_block(last)) else {
        blocks.push(piece);
        return;
    };
    let (Value::Object(last), Value::Object(piece)) = (last, piece) else { return };
    for (key, value) in piece {
        match (key.as_str(), last.get_mut(&key), value) {
            (_, _, Value::Null) => {}
            ("text" | "summary" | "data", Some(Value::String(text)), Value::String(more)) => {
                text.push_str(&more);
            }
            (_, _, value) => {
                last.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reasoning_pieces_are_merged_per_block() {
        let mut blocks = Vec::new();
        for piece in [
            json!({"type": "reasoning.text", "index": 0, "text": "Let ", "signature": null}),
            json!({"type": "reasoning.text", "index": 0, "text": "me see", "signature": null}),
            json!({"type": "reasoning.text", "index": 0, "text": "", "signature": "abc"}),
            json!({"type": "reasoning.encrypted", "index": 1, "data": "x"}),
        ] {
            merge_reasoning(&mut blocks, piece);
        }
        assert_eq!(
            blocks,
            [
                json!({"type": "reasoning.text", "index": 0, "text": "Let me see", "signature": "abc"}),
                json!({"type": "reasoning.encrypted", "index": 1, "data": "x"}),
            ]
        );
    }
}
