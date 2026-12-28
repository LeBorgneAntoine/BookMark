//! The client against a mock server speaking OpenRouter's documented format.

// Helpers outside test functions are not covered by `allow-unwrap-in-tests`.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use base64::{Engine, engine::general_purpose::STANDARD};
use bookmark_core::{
    Error, Result,
    ai::{
        ChatRequest, Completion, FinishReason, ImageModel, ImageRequest, ImageShape, Message,
        Picture, Price, SearchRequest, Source, StreamEvent, TextModel, ToolCall, ToolSpec, Usage,
        WebSearch,
    },
    ports::SecretStore,
};
use bookmark_openrouter::OpenRouter;
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path, query_param},
};

struct Key(Option<&'static str>);

impl SecretStore for Key {
    fn api_key(&self) -> Result<Option<String>> {
        Ok(self.0.map(Into::into))
    }
    fn set_api_key(&self, _: &str) -> Result<()> {
        Ok(())
    }
    fn delete_api_key(&self) -> Result<()> {
        Ok(())
    }
}

fn client(server: &MockServer) -> OpenRouter {
    OpenRouter::with_base_url(Arc::new(Key(Some("test-key"))), &server.uri()).unwrap()
}

fn request() -> ChatRequest {
    ChatRequest {
        model: "a/b".into(),
        messages: vec![
            Message::System("sys".into()),
            Message::User("hi".into()),
            Message::Assistant(Completion {
                tool_calls: vec![ToolCall {
                    id: "c0".into(),
                    name: "look".into(),
                    arguments: "{}".into(),
                }],
                reasoning: vec![json!({"type": "reasoning.text", "text": "hm"})],
                ..Default::default()
            }),
            Message::ToolResult { call_id: "c0".into(), content: "seen".into() },
        ],
        tools: vec![ToolSpec {
            name: "look",
            description: "Looks",
            parameters: json!({"type": "object"}),
        }],
        temperature: None,
        max_output_tokens: 100,
    }
}

fn sse(events: &[Value]) -> ResponseTemplate {
    let mut body = String::from(": OPENROUTER PROCESSING\n\n");
    for event in events {
        body.push_str(&format!("data: {event}\n\n"));
    }
    body.push_str("data: [DONE]\n\n");
    ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
}

#[tokio::test]
async fn calls_are_told_apart_without_good_numbers() {
    let call = |id: &str, name: &str, text: &str| {
        json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "id": id, "function": {"name": name, "arguments": text}}
        ]}}]})
    };
    let mut bare = call("", "third", "{}");
    let entry = &mut bare["choices"][0]["delta"]["tool_calls"][0];
    entry["index"] = json!(7);
    let events = [
        call("a", "first", "{\"x\":"),
        call("a", "first", "1}"),
        call("b", "second", "{\"y\":"),
        json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": "2}"}}]}}]}),
        bare,
        json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}),
    ];
    let server = MockServer::start().await;
    let (completion, _) = chat(&server, sse(&events)).await;
    let calls: Vec<_> = completion
        .unwrap()
        .tool_calls
        .into_iter()
        .map(|call| (call.id, call.name, call.arguments))
        .collect();
    let expected =
        [("a", "first", "{\"x\":1}"), ("b", "second", "{\"y\":2}"), ("call_2", "third", "{}")];
    assert_eq!(calls, expected.map(|(id, name, text)| (id.into(), name.into(), text.into())));
}

#[tokio::test]
async fn an_answer_broken_off_is_a_failure_and_its_cost_can_be_asked() {
    let events = [
        json!({"id": "gen-1", "choices": [{"delta": {"content": "On"}}]}),
        json!({"id": "gen-1", "choices": [{"delta": {}, "finish_reason": "error"}]}),
    ];
    let server = MockServer::start().await;
    let (completion, seen) = chat(&server, sse(&events)).await;
    assert!(matches!(completion, Err(Error::Provider(_))));
    assert_eq!(seen[0], StreamEvent::Accepted { id: "gen-1".into() });

    assert_eq!(client(&server).spent("gen-1").await.unwrap(), None, "not known yet");
    let data = json!({"data": {"total_cost": 0.002, "native_tokens_prompt": 900,
        "native_tokens_completion": 40, "native_tokens_cached": null, "cancelled": true}});
    Mock::given(method("GET"))
        .and(path("/generation"))
        .and(query_param("id", "gen-1"))
        .and(header("Authorization", "Bearer test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(data))
        .mount(&server)
        .await;
    let usage = client(&server).spent("gen-1").await.unwrap().unwrap();
    assert_eq!((usage.cost, usage.input_tokens, usage.output_tokens), (0.002, 900, 40));
}

async fn chat(
    server: &MockServer,
    response: ResponseTemplate,
) -> (Result<Completion>, Vec<StreamEvent>) {
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("authorization", "Bearer test-key"))
        .respond_with(response)
        .mount(server)
        .await;
    let mut events = Vec::new();
    let result = client(server).complete(request(), &mut |event| events.push(event)).await;
    (result, events)
}

#[tokio::test]
async fn streams_text_and_parallel_tool_calls() {
    let server = MockServer::start().await;
    let delta =
        |delta: Value| json!({"choices": [{"index": 0, "delta": delta, "finish_reason": null}]});
    let (result, events) = chat(
        &server,
        sse(&[
            delta(json!({"role": "assistant", "content": "On "})),
            delta(json!({"content": "it."})),
            delta(json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {"name": "look", "arguments": ""}}]})),
            delta(json!({"tool_calls": [{"index": 0, "function": {"arguments": "{\"a\""}}]})),
            delta(json!({"tool_calls": [{"index": 0, "function": {"arguments": ":1}"}}]})),
            delta(json!({"tool_calls": [{"index": 1, "id": "c2", "type": "function", "function": {"name": "look", "arguments": "{}"}}]})),
            json!({"choices": [{"index": 0, "delta": {"content": ""}, "finish_reason": "tool_calls"}]}),
            json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}], "usage": {"prompt_tokens": 9, "prompt_tokens_details": {"cached_tokens": 4}, "completion_tokens": 2, "cost": 0.5}}),
        ]),
    )
    .await;

    let completion = result.unwrap();
    assert_eq!(completion.text, "On it.");
    assert_eq!(completion.finish, FinishReason::ToolCalls);
    let usage = Usage { input_tokens: 9, cached_tokens: 4, output_tokens: 2, cost: 0.5 };
    assert_eq!(completion.usage, usage);
    let calls: Vec<_> =
        completion.tool_calls.iter().map(|c| (c.id.as_str(), c.arguments.as_str())).collect();
    assert_eq!(calls, [("c1", "{\"a\":1}"), ("c2", "{}")]);
    assert_eq!(events[0], StreamEvent::Text("On ".into()));
    assert_eq!(events[2], StreamEvent::ToolCallStarted { index: 0, name: "look".into() });

    // The history is sent back in the format the API expects.
    let sent: Value = server.received_requests().await.unwrap()[0].body_json().unwrap();
    assert_eq!(sent["messages"][2]["content"], Value::Null);
    assert_eq!(sent["messages"][2]["tool_calls"][0]["function"]["name"], "look");
    assert_eq!(sent["messages"][2]["reasoning_details"][0]["text"], "hm");
    assert_eq!(sent["messages"][3]["tool_call_id"], "c0");
    assert!(sent.get("temperature").is_none());
}

#[tokio::test]
async fn reports_errors_sent_in_the_middle_of_a_stream() {
    let server = MockServer::start().await;
    let (result, _) = chat(
        &server,
        sse(&[json!({"error": {"code": 429, "message": "slow down"}, "choices": [{"index": 0, "delta": {"content": ""}, "finish_reason": "error"}]})]),
    )
    .await;
    assert!(matches!(result, Err(Error::RateLimited)));
}

#[tokio::test]
async fn a_truncated_stream_is_an_error() {
    let server = MockServer::start().await;
    let body =
        "data: {\"choices\":[{\"delta\":{\"content\":\"Once\"},\"finish_reason\":null}]}\n\n";
    let (result, events) =
        chat(&server, ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")).await;
    assert!(matches!(result, Err(Error::Network(_))));
    assert_eq!(events, [StreamEvent::Text("Once".into())]);
}

#[tokio::test]
async fn maps_http_errors() {
    for (status, code) in
        [(401, "unauthorized"), (402, "payment_required"), (403, "refused"), (502, "provider")]
    {
        let server = MockServer::start().await;
        let body = json!({"error": {"code": status, "message": "no"}});
        let (result, _) = chat(&server, ResponseTemplate::new(status).set_body_json(body)).await;
        assert_eq!(result.unwrap_err().code(), code);
    }
}

#[tokio::test]
async fn a_missing_key_never_reaches_the_network() {
    let server = MockServer::start().await;
    let client = OpenRouter::with_base_url(Arc::new(Key(None)), &server.uri()).unwrap();
    let result = client.complete(request(), &mut |_| {}).await;
    assert!(matches!(result, Err(Error::MissingApiKey)));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn generates_images_with_supported_parameters_only() {
    let server = MockServer::start().await;
    Mock::given(path("/images/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [
            {"id": "x/draw", "name": "Draw", "supported_parameters": {"aspect_ratio": {"type": "enum", "values": ["1:1", "3:4"]}, "input_references": {"type": "range", "min": 0, "max": 4}}},
            {"id": "x/vector", "name": "Vector", "supported_parameters": {"aspect_ratio": {"type": "enum", "values": ["1:1"]}, "output_format": {"type": "enum", "values": ["svg"]}}},
            {"id": "x/edit", "name": "Edit", "supported_parameters": {"aspect_ratio": {"type": "enum", "values": ["1:1"]}, "input_references": {"type": "range", "min": 1, "max": 8}}},
            {"id": "x/erase", "name": "Erase", "supported_parameters": {"n": {"type": "range"}}},
        ]})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/images/models/x/draw/endpoints"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"id": "x/draw", "endpoints": [{"pricing": [
                {"billable": "input_image", "unit": "image", "cost_usd": 0.001},
                {"billable": "output_image", "unit": "image", "cost_usd": 0.06, "variant": "2k"},
                {"billable": "output_image", "unit": "image", "cost_usd": 0.03, "variant": "1k"},
            ]}]}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/images"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "created": 1, "data": [{"b64_json": STANDARD.encode("pixels"), "media_type": "image/png"}],
            "usage": {"cost": 0.04}
        })))
        .mount(&server)
        .await;

    let client = client(&server);
    let models = client.image_models().await.unwrap();
    assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["x/draw"]);
    assert_eq!(models[0].price, Price::Picture { from: 0.03, more: true });
    // Prices are asked for once.
    assert_eq!(client.image_models().await.unwrap(), models);

    let image = client
        .generate(ImageRequest {
            model: "x/draw".into(),
            prompt: "a lamp".into(),
            shape: ImageShape::Portrait,
        })
        .await
        .unwrap();
    assert_eq!((image.bytes.as_slice(), image.usage.cost), (b"pixels".as_slice(), 0.04));
    let requests = server.received_requests().await.unwrap();
    let sent: Value = requests.last().unwrap().body_json().unwrap();
    assert_eq!(sent["aspect_ratio"], "3:4");
    // A model that needs a picture to start from is never asked, even if it was chosen.
    let edit =
        ImageRequest { model: "x/edit".into(), prompt: "a lamp".into(), shape: ImageShape::Square };
    assert_eq!(client.generate(edit).await.unwrap_err().code(), "cannot_draw");
    assert_eq!(server.received_requests().await.unwrap().len(), requests.len());
    assert!(sent.get("output_format").is_none());
}

#[tokio::test]
async fn lists_text_models_with_prices_per_million() {
    let server = MockServer::start().await;
    Mock::given(path("/models"))
        .and(query_param("supported_parameters", "tools"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": [
            {"id": "a/b", "name": "B", "context_length": 1000, "pricing": {"prompt": "0.000002", "completion": "0.00001", "input_cache_read": "0.0000002"}},
            {"id": "a/b:batch", "name": "B batch", "pricing": {}},
            {"id": "a/auto", "name": "Auto", "context_length": null, "pricing": {"prompt": "-1", "completion": "-1"}},
        ]})))
        .mount(&server)
        .await;
    let models = client(&server).text_models().await.unwrap();
    assert_eq!(models.len(), 2);
    let Price::Tokens { input, output, cached: Some(cached) } = models[0].price else {
        panic!("{:?}", models[0].price)
    };
    let expected = [(input, 2.0), (output, 10.0), (cached, 0.2)];
    assert!(expected.iter().all(|(price, value)| (price - value).abs() < 1e-9));
    assert_eq!(models[1].price, Price::Unknown);
}

#[tokio::test]
async fn checks_a_key() {
    let server = MockServer::start().await;
    Mock::given(path("/key"))
        .and(header("authorization", "Bearer good"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"data": {"label": "sk-or-v1-abc...123", "usage": 1.5, "usage_monthly": 0.5, "limit_remaining": null, "limit_reset": null, "free_model_daily_requests": {"used": 3, "limit": 50, "remaining": 47}}}),
        ))
        .mount(&server)
        .await;
    Mock::given(path("/key"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({"error": {"code": 401, "message": "nope"}})),
        )
        .with_priority(10)
        .mount(&server)
        .await;
    let client = client(&server);
    let info = client.check_key(" good ").await.unwrap();
    assert_eq!((info.usage, info.usage_monthly, info.usage_daily), (1.5, 0.5, 0.0));
    assert_eq!(info.free_requests, Some((3, 50)));
    assert!(matches!(client.check_key("bad").await, Err(Error::Unauthorized)));
}

#[tokio::test]
async fn reads_what_is_left_on_the_account() {
    let server = MockServer::start().await;
    Mock::given(path("/credits"))
        .and(header("authorization", "Bearer good"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"data": {"total_credits": 100.5, "total_usage": 25.75}})),
        )
        .mount(&server)
        .await;
    assert_eq!(client(&server).credits("good").await.unwrap().left(), 74.75);
}

#[tokio::test]
async fn searches_the_web_and_names_its_sources() {
    let server = MockServer::start().await;
    let citation = |url: &str| json!({"type": "url_citation", "url_citation": {"url": url, "title": "Lamps", "start_index": 0, "end_index": 5}});
    Mock::given(path("/chat/completions"))
        .and(header("authorization", "Bearer test-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{"index": 0, "finish_reason": "stop", "message": {
                "role": "assistant", "content": " By clockwork. ",
                "annotations": [citation("https://a.org"), citation("https://a.org")],
            }}],
            "usage": {"prompt_tokens": 3000, "completion_tokens": 90, "cost": 0.012,
                "server_tool_use_details": {"web_search_requests": 1}},
        })))
        .mount(&server)
        .await;
    let request = SearchRequest {
        model: "a/b".into(),
        instructions: "Look it up.".into(),
        question: "How?".into(),
    };
    let answer = client(&server).search(request).await.unwrap();
    assert_eq!((answer.text.as_str(), answer.searched), ("By clockwork.", true));
    assert_eq!(answer.sources, [Source { title: "Lamps".into(), url: "https://a.org".into() }]);
    assert_eq!(answer.usage.cost, 0.012);

    let sent: Value = server.received_requests().await.unwrap()[0].body_json().unwrap();
    assert_eq!(sent["tools"][0]["type"], "openrouter:web_search");
    assert_eq!(sent["tools"][0]["parameters"]["engine"], "exa");
    assert_eq!(sent["messages"][1]["content"], "How?");
}

/// Talks to the real, public catalogues. Run with `cargo test -- --ignored`.
#[tokio::test]
#[ignore = "needs network access"]
async fn live_catalogues_match_the_parser() {
    let client = OpenRouter::new(Arc::new(Key(None))).unwrap();
    let (text, images) = tokio::join!(client.text_models(), client.image_models());
    let (text, images) = (text.unwrap(), images.unwrap());
    let defaults = bookmark_core::settings::AiSettings::default();
    assert!(text.iter().any(|m| m.id == defaults.text_model), "default text model is gone");
    assert!(images.iter().any(|m| m.id == defaults.image_model), "default image model is gone");
    let unknown = images.iter().filter(|m| m.price == Price::Unknown).count();
    assert!(unknown * 4 < images.len(), "{unknown} of {} prices are unknown", images.len());
}

#[tokio::test]
async fn pictures_are_sent_with_their_names() {
    let server = MockServer::start().await;
    let answer =
        sse(&[json!({"choices": [{"delta": {"content": "A face."}, "finish_reason": "stop"}]})]);
    Mock::given(method("POST")).respond_with(answer).mount(&server).await;
    let picture = Picture {
        name: "ada.png".into(),
        media_type: "image/png",
        bytes: b"PNG".as_slice().into(),
    };
    let message = Message::UserWithPictures { text: "Who?".into(), pictures: vec![picture] };
    let request = ChatRequest { messages: vec![message], ..request() };
    client(&server).complete(request, &mut |_| {}).await.unwrap();
    let sent: Value = server.received_requests().await.unwrap()[0].body_json().unwrap();
    let url = format!("data:image/png;base64,{}", STANDARD.encode("PNG"));
    assert_eq!(
        sent["messages"][0],
        json!({"role": "user", "content": [
            {"type": "text", "text": "Who?"},
            {"type": "text", "text": "Picture: ada.png"},
            {"type": "image_url", "image_url": {"url": url}},
        ]})
    );
}

#[tokio::test]
async fn knows_which_models_can_see() {
    let server = MockServer::start().await;
    let models = json!({"data": [
        {"id": "a/seer", "architecture": {"input_modalities": ["text", "image"]}},
        {"id": "a/reader", "architecture": {"input_modalities": ["text"]}},
        {"id": "a/odd"},
    ]});
    Mock::given(method("GET"))
        .and(path("/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(models))
        .expect(1)
        .mount(&server)
        .await;
    let client = client(&server);
    assert!(client.sees_pictures("a/seer").await && client.sees_pictures("a/seer:nitro").await);
    assert!(!client.sees_pictures("a/reader").await);
    // The provider will tell.
    assert!(client.sees_pictures("a/odd").await && client.sees_pictures("a/new").await);
}

#[tokio::test]
async fn a_model_can_see_as_long_as_nobody_says_otherwise() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(500)).mount(&server).await;
    assert!(client(&server).sees_pictures("a/reader").await);
}
