use async_trait::async_trait;
use bookmark_core::{
    Error, Result,
    ai::{SearchAnswer, SearchRequest, Source, WebSearch},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    client::{ApiError, OpenRouter, api_error, json as read_json, send},
    usage::UsageEntry,
};

/// The search runs at OpenRouter, between two turns of the model.
const TOOL: &str = "openrouter:web_search";
/// Its price is the same for every model, and a key's limit always applies. Some providers
/// would search by themselves, as often as they like.
const ENGINE: &str = "exa";
const MAX_RESULTS: u32 = 5;
const MAX_CHARACTERS: u32 = 2_500;
const MAX_SEARCHES: u32 = 2;
/// Models that reason need more than the answer itself.
const MAX_TOKENS: u32 = 6_000;

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    choices: Vec<Choice>,
    usage: Option<UsageEntry>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct Choice {
    message: Answer,
}

#[derive(Deserialize)]
struct Answer {
    content: Option<String>,
    #[serde(default)]
    annotations: Option<Vec<Value>>,
}

#[async_trait]
impl WebSearch for OpenRouter {
    async fn search(&self, request: SearchRequest) -> Result<SearchAnswer> {
        let body = json!({
            "model": request.model,
            "messages": [
                {"role": "system", "content": request.instructions},
                {"role": "user", "content": request.question},
            ],
            "max_tokens": MAX_TOKENS,
            "tools": [{"type": TOOL, "parameters": {
                "engine": ENGINE,
                "max_results": MAX_RESULTS,
                "max_characters": MAX_CHARACTERS,
                "max_uses": MAX_SEARCHES,
            }}],
        });
        let request = self.post(&self.slow_http, "/chat/completions")?.json(&body);
        let response: Response = read_json(send(request).await?).await?;
        if let Some(error) = response.error {
            let status = error.code.as_u64().and_then(|c| u16::try_from(c).ok()).unwrap_or(500);
            return Err(api_error(status, error.message));
        }
        let answer = response
            .choices
            .into_iter()
            .next()
            .ok_or_else(|| Error::Provider("the search returned nothing".into()))?
            .message;
        let sources = sources(answer.annotations.unwrap_or_default());
        let usage = response.usage.unwrap_or_default();
        Ok(SearchAnswer {
            text: answer.content.unwrap_or_default().trim().to_owned(),
            searched: usage.searches() > 0 || !sources.is_empty(),
            sources,
            usage: usage.into(),
        })
    }
}

/// The pages behind an answer, once each. Only addresses a browser can open are kept.
fn sources(annotations: Vec<Value>) -> Vec<Source> {
    let mut sources: Vec<Source> = Vec::new();
    for annotation in annotations {
        let Some(citation) = annotation["type"].as_str().and_then(|kind| annotation.get(kind))
        else {
            continue;
        };
        let Some(url) = citation["url"].as_str() else { continue };
        let opens = url.starts_with("https://") || url.starts_with("http://");
        if !opens || sources.iter().any(|source| source.url == url) {
            continue;
        }
        let title = citation["title"].as_str().unwrap_or_default();
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = if title.is_empty() { url.to_owned() } else { title };
        sources.push(Source { title, url: url.to_owned() });
    }
    sources
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pages_that_open_are_sources_and_only_once() {
        let cite = |url: &str, title: &str| json!({"type": "url_citation", "url_citation": {"url": url, "title": title}});
        let found = sources(vec![
            cite("https://a.org/1", "One\n page"),
            cite("https://a.org/1", "Again"),
            cite("javascript:alert(1)", "No"),
            cite("https://b.org", ""),
            json!({"type": "file", "file": {}}),
        ]);
        assert_eq!(
            found,
            [
                Source { title: "One page".into(), url: "https://a.org/1".into() },
                Source { title: "https://b.org".into(), url: "https://b.org".into() },
            ]
        );
    }
}
