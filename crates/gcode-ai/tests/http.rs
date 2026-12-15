use gcode_ai::{endpoints, Client, Delta, Error, Message, Protocol, Request, Tool};
use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

async fn exchange(payload: String) -> (String, tokio::task::JoinHandle<(String, Value)>) {
    respond("200 OK", payload).await
}

#[tokio::test]
async fn interrupted_attempts_capture_only_the_last_snapshot_and_never_count_success_twice() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let client = Client::new(Protocol::Chat, &url, "")
        .unwrap()
        .track_interrupted_usage()
        .with_retry(|_| std::future::ready(()));
    let task = tokio::spawn(async move {
        serve(&server, "429 Busy", String::new()).await;
        serve(&server, "200 OK",
            "data: {\"usage\":{\"prompt_tokens\":30,\"completion_tokens\":2}}\n\ndata: {\"usage\":{\"prompt_tokens\":30,\"completion_tokens\":6,\"prompt_tokens_details\":{\"cached_tokens\":5}}}\n\n".into()).await;
        serve(&server, "200 OK", sample(Protocol::Chat)).await;
    });
    let reply = client.stream(&request(), |_| {}).await.unwrap();
    assert_eq!(reply.usage.input, Some(15));
    let failed = client.take_interrupted_usage();
    assert_eq!(failed.len(), 1);
    assert_eq!(
        (failed[0].input, failed[0].output, failed[0].cache_read),
        (Some(25), Some(6), Some(5))
    );
    assert!(client.take_interrupted_usage().is_empty());
    task.await.unwrap();
}

#[tokio::test]
async fn failed_responses_event_preserves_cached_and_reasoning_counts() {
    let event = json!({"type":"response.failed","response":{"status":"failed","usage":{
        "input_tokens":31,"input_tokens_details":{"cached_tokens":8},
        "output_tokens":9,"output_tokens_details":{"reasoning_tokens":4}
    }}});
    let (url, task) = exchange(format!("event: response.failed\ndata: {event}\n\n")).await;
    let client = Client::new(Protocol::Responses, &url, "")
        .unwrap()
        .track_interrupted_usage();
    assert_eq!(
        client.stream(&request(), |_| {}).await.unwrap_err(),
        Error::Provider
    );
    let charges = client.take_interrupted_usage();
    assert_eq!(charges.len(), 1);
    let u = &charges[0];
    assert_eq!(
        (u.input, u.output, u.reasoning, u.cache_read),
        (Some(23), Some(9), Some(4), Some(8))
    );
    task.await.unwrap();
}

#[tokio::test]
async fn transient_status_retries_only_the_same_inference() {
    for protocol in [Protocol::Chat, Protocol::Responses, Protocol::Anthropic] {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let client = Client::new(protocol, &url, "")
            .unwrap()
            .with_retry(tokio::time::sleep);
        let task = tokio::spawn(async move {
            let first = serve(&server, "429 Busy\r\nretry-after-ms: 1", String::new()).await;
            let second = serve(&server, "503 Unavailable\r\nretry-after: 0", String::new()).await;
            let last = serve(&server, "200 OK", sample(protocol)).await;
            assert_eq!(first.1, second.1);
            assert_eq!(second.1, last.1);
        });
        let reply = client.stream(&request(), |_| {}).await.unwrap();
        assert_eq!(reply.text, "检查");
        assert_eq!(reply.calls.len(), 1);
        task.await.unwrap();
    }
}

#[tokio::test]
async fn retry_budget_and_provider_veto() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let client = Client::new(Protocol::Chat, &url, "")
        .unwrap()
        .with_retry(tokio::time::sleep);
    let task = tokio::spawn(async move {
        for _ in 0..4 {
            serve(&server, "503 Busy\r\nretry-after-ms: 1", String::new()).await;
        }
    });
    assert_eq!(
        client.stream(&request(), |_| {}).await.unwrap_err(),
        Error::Status(503)
    );
    task.await.unwrap();
    for (status, code) in [
        ("401 Unauthorized", 401),
        ("503 Busy\r\nx-should-retry: false", 503),
        ("429 Busy\r\nRetry-After: 61", 429),
    ] {
        let (url, task) = respond(status, String::new()).await;
        let client = Client::new(Protocol::Chat, &url, "")
            .unwrap()
            .with_retry(tokio::time::sleep);
        assert_eq!(
            client.stream(&request(), |_| {}).await.unwrap_err(),
            Error::Status(code)
        );
        task.await.unwrap();
    }
}

#[tokio::test]
async fn dropping_inference_cancels_backoff() {
    use tokio::time::{timeout, Duration};
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let client = Client::new(Protocol::Chat, &url, "")
        .unwrap()
        .with_retry(tokio::time::sleep);
    let task = tokio::spawn(async move { client.stream(&request(), |_| {}).await });
    timeout(
        Duration::from_secs(10),
        serve(&server, "503 Busy\r\nRetry-After-Ms: 500", String::new()),
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(timeout(Duration::from_millis(650), server.accept())
        .await
        .is_err());
}

#[tokio::test]
async fn broken_stream_retries_before_output_only() {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let client = Client::new(Protocol::Chat, &url, "")
        .unwrap()
        .with_retry(tokio::time::sleep);
    let task = tokio::spawn(async move {
        serve(&server, "200 OK", ": ping\n\n".into()).await;
        let partial = sample(Protocol::Chat).replace("data: [DONE]", "");
        serve(&server, "200 OK", partial).await;
    });
    let mut output = String::new();
    let reply = client
        .stream(&request(), |event| {
            if let Delta::Text(text) = event {
                output.push_str(&text);
            }
        })
        .await;
    assert_eq!(reply.unwrap_err(), Error::Interrupted);
    assert_eq!(output, "检查");
    task.await.unwrap();
}
async fn respond(
    status: &'static str,
    payload: String,
) -> (String, tokio::task::JoinHandle<(String, Value)>) {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let handle = tokio::spawn(async move { serve(&server, status, payload).await });
    (url, handle)
}

async fn serve(server: &TcpListener, status: &str, payload: String) -> (String, Value) {
    let (socket, _) = server.accept().await.unwrap();
    let mut reader = BufReader::new(socket);
    let mut header = String::new();
    let mut len = 0;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).await.unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            len = value.trim().parse().unwrap()
        }
        header.push_str(&line)
    }
    let mut content = vec![0; len];
    reader.read_exact(&mut content).await.unwrap();
    let head = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        payload.len()
    );
    let mut stream = reader.into_inner();
    stream.write_all(head.as_bytes()).await.unwrap();
    for chunk in payload.as_bytes().chunks(7) {
        stream.write_all(chunk).await.unwrap()
    }
    (
        header,
        if len == 0 {
            Value::Null
        } else {
            serde_json::from_slice(&content).unwrap()
        },
    )
}
fn events(items: &[Value]) -> String {
    items.iter().map(|v| format!("data: {v}\r\n\r\n")).collect()
}
fn request() -> Request {
    Request {
        model: "test".into(),
        system: "test".into(),
        max_output: 400,
        effort: None,
        tools: vec![Tool {
            name: "read".into(),
            description: "read".into(),
            parameters: json!({"type":"object"}),
        }],
        messages: vec![Message::User {
            text: "hello".into(),
            images: vec![],
        }],
    }
}
fn sample(p: Protocol) -> String {
    match p {
        Protocol::Chat => {
            events(&[
                json!({"choices":[{"delta":{"content":"检查","tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":"{"}}]}}]}),
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"}"}}]},"finish_reason":"tool_calls"}]}),
                json!({"choices":[],"usage":{"prompt_tokens":20,"prompt_tokens_details":{"cached_tokens":5},"completion_tokens":3}}),
            ]) + "data: [DONE]\n\n"
        }
        Protocol::Responses => events(&[
            json!({"type":"response.output_text.delta","delta":"检查"}),
            json!({"type":"response.output_item.done","output_index":0,"item":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"检查"}]}}),
            json!({"type":"response.output_item.added","output_index":1,"item":{"type":"function_call","call_id":"a","name":"read","arguments":""}}),
            json!({"type":"response.function_call_arguments.delta","output_index":1,"delta":"{"}),
            json!({"type":"response.function_call_arguments.delta","output_index":1,"delta":"}"}),
            json!({"type":"response.completed","response":{"usage":{"input_tokens":20,"input_tokens_details":{"cached_tokens":5},"output_tokens":3}}}),
        ]),
        Protocol::Anthropic => events(&[
            json!({"type":"message_start","message":{"usage":{"input_tokens":15,"cache_read_input_tokens":5}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"consider"}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"检查"}}),
            json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","name":"read","id":"a","input":{}}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{"}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"}"}}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":3}}),
            json!({"type":"message_stop"}),
        ]),
    }
}
#[tokio::test]
async fn protocols() {
    for (p, path) in [
        (Protocol::Chat, "chat/completions"),
        (Protocol::Responses, "responses"),
        (Protocol::Anthropic, "messages"),
    ] {
        let mut r = request();
        let (url, task) = exchange(format!("\u{feff}{}", sample(p))).await;
        let client = Client::new(p, &format!("{url}/v1/{path}"), "").unwrap();
        let mut text = String::new();
        let reply = client
            .stream(&r, |d| {
                if let Delta::Text(t) = d {
                    text += &t
                }
            })
            .await
            .unwrap();
        let (header, _) = task.await.unwrap();
        assert!(header.starts_with(&format!("POST /v1/{path} ")));
        assert_eq!(text, "检查");
        assert_eq!(reply.calls[0].arguments, json!({}));
        assert_eq!(reply.usage.input, Some(15));
        assert_eq!(reply.usage.output, Some(3));
        assert_eq!(reply.usage.cache_read, Some(5));
        r.messages.push(Message::Assistant(reply));
        r.messages.push(Message::ToolResult {
            id: "a".into(),
            content: "ok".into(),
            is_error: false,
            images: vec![],
        });
        let (url, task) = exchange(sample(p)).await;
        let client = Client::new(p, &format!("{url}/v1/"), "").unwrap();
        client.stream(&r, |_| {}).await.unwrap();
        let (header, b) = task.await.unwrap();
        assert!(header.starts_with(&format!("POST /v1/{path} ")));
        match p {
            Protocol::Chat => assert_eq!(b["messages"][3]["tool_call_id"], "a"),
            Protocol::Responses => assert_eq!(b["input"][3]["call_id"], "a"),
            Protocol::Anthropic => {
                assert_eq!(b["messages"][1]["content"][0]["signature"], "sig");
                assert_eq!(b["messages"][2]["content"][0]["tool_use_id"], "a")
            }
        }
    }
}
#[tokio::test]
async fn discovery_preserves_local_values_and_only_saves_selected_models() {
    use gcode_ai::settings::{Connection, Credential, Model, ModelStore};
    let root = std::env::temp_dir().join(format!(
        "gcode-discovery-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let catalog = gcode_catalog::Catalog::open(&root.join("cache")).unwrap();
    let mut store = ModelStore::open(&root).unwrap();
    for protocol in [Protocol::Chat, Protocol::Responses, Protocol::Anthropic] {
        let (base_url, task) =
            exchange(json!({"data":[{"id":"custom"},{"id":"gpt-4o"}]}).to_string()).await;
        let mut c = Connection {
            id: "demo".into(),
            name: "Test".into(),
            protocol,
            base_url: format!("{base_url}/proxy/v1/models/?v=3"),
            models: vec![],
        };
        let budget = Model::suggest("claude-haiku-4-5", &catalog, &c);
        if protocol == Protocol::Anthropic {
            assert_eq!(budget.metadata.reasoning_levels, ["low", "medium", "high"]);
        } else {
            assert!(budget.metadata.reasoning_levels.is_empty());
        }
        let unknown = Model::suggest("unknown-claude-haiku-4-5", &catalog, &c);
        assert!(unknown.metadata.reasoning_levels.is_empty());
        let mut manual = Model::suggest("custom", &catalog, &c);
        manual.metadata.max_output = 2048;
        c.models.push(manual);
        let models = store
            .discover(&c, Credential::Clear, &catalog)
            .await
            .unwrap();
        assert_eq!(models[0].metadata.max_output, 2048);
        assert!(models[1].metadata.pricing.is_some());
        assert!(task
            .await
            .unwrap()
            .0
            .starts_with("GET /proxy/v1/models?v=3 "));
        store.save(c.clone(), Credential::Clear).unwrap();
        let expected = format!("{base_url}/proxy/v1?v=3");
        assert_eq!(store.connections().next().unwrap().base_url, expected);
        c.base_url = format!(
            "{base_url}/v1/{}",
            if protocol == Protocol::Chat {
                "responses"
            } else {
                "chat/completions"
            }
        );
        assert_eq!(endpoints(protocol, &c.base_url), Err(Error::Address));
        assert!(store.save(c, Credential::Clear).is_err());
        assert_eq!(store.connections().next().unwrap().base_url, expected);
        assert!(store.resolve("demo", "gpt-4o").is_err());
        assert_eq!(
            store
                .resolve("demo", "custom")
                .unwrap()
                .1
                .metadata
                .max_output,
            2048
        );
    }
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn final_output_and_incomplete_calls() {
    let payload = events(&[
        json!({"type":"response.completed","response":{"output":[{"type":"reasoning","summary":[{"type":"summary_text","text":"summary"}]},{"type":"message","content":[{"type":"output_text","text":"ok"}]}]}}),
    ]);
    let (url, task) = exchange(payload).await;
    let client = Client::new(Protocol::Responses, &url, "").unwrap();
    let reply = client.stream(&request(), |_| {}).await.unwrap();
    assert_eq!(reply.text, "ok");
    assert_eq!(reply.thinking, "summary");
    task.await.unwrap();
    let payload = sample(Protocol::Chat).replace("data: [DONE]", "");
    let (url, task) = exchange(payload).await;
    let client = Client::new(Protocol::Chat, &url, "").unwrap();
    assert_eq!(
        client.stream(&request(), |_| {}).await.unwrap_err(),
        Error::Interrupted
    );
    task.await.unwrap();
}

#[tokio::test]
async fn discovery_and_exact_address() {
    let (url, task) = exchange(
        json!({"data":[null,{"id":null},{"id":" z "},{"id":"a"},{"id":" "},{"id":"a"}]})
            .to_string(),
    )
    .await;
    let client = Client::new(Protocol::Chat, &format!("{url}/proxy/v1/?v=3"), "").unwrap();
    assert_eq!(client.models().await.unwrap(), ["a", "z"]);
    assert!(task
        .await
        .unwrap()
        .0
        .starts_with("GET /proxy/v1/models?v=3 "));
    let (url, task) =
        exchange("data: {\"choices\":[{\"delta\":{\"content\":\"partial\"}}]}\n\n".into()).await;
    let client = Client::new(Protocol::Chat, &format!("{url}/custom/?v=1#"), "").unwrap();
    assert_eq!(client.models().await.unwrap_err(), Error::ModelsDisabled);
    assert_eq!(
        client.stream(&request(), |_| {}).await.unwrap_err(),
        Error::Interrupted
    );
    assert!(task.await.unwrap().0.starts_with("POST /custom/?v=1 "));
    assert_eq!(
        endpoints(Protocol::Responses, "https://example.com#").unwrap(),
        ("https://example.com".to_owned(), None)
    );
}

#[tokio::test]
async fn responses_reencodes_foreign_assistant_text_and_preserves_native_replay() {
    for source in [Protocol::Chat, Protocol::Anthropic, Protocol::Responses] {
        let mut r = request();
        let (url, task) = exchange(sample(source)).await;
        let reply = Client::new(source, &url, "")
            .unwrap()
            .stream(&r, |_| {})
            .await
            .unwrap();
        task.await.unwrap();
        let native = reply.replay.clone();
        r.messages.push(Message::Assistant(reply));
        r.messages.push(Message::ToolResult {
            id: "a".into(),
            content: "ok".into(),
            is_error: false,
            images: vec![],
        });
        let (url, task) = exchange(sample(Protocol::Responses)).await;
        Client::new(Protocol::Responses, &url, "")
            .unwrap()
            .stream(&r, |_| {})
            .await
            .unwrap();
        let (_, body) = task.await.unwrap();
        let input = body["input"].as_array().unwrap();
        assert_eq!(input.len(), 4);
        if source == Protocol::Responses {
            assert_eq!(&input[1..3], native.unwrap().1.as_slice());
        } else {
            assert_eq!(
                input[1],
                json!({"type":"message","role":"assistant","content":"检查"})
            );
            assert_eq!(
                input[2],
                json!({"type":"function_call","call_id":"a","name":"read","arguments":"{}"})
            );
        }
        assert_eq!(
            input[3],
            json!({"type":"function_call_output","call_id":"a","output":"ok"})
        );
    }
}

#[tokio::test]
async fn no_tools_clients_project_history_as_data_without_changing_the_original() {
    use gcode_ai::{Reply, ToolCall};
    for protocol in [Protocol::Chat, Protocol::Responses, Protocol::Anthropic] {
        let mut r = request();
        r.messages.push(Message::Assistant(Reply {
            text: "inspected XR25".into(),
            calls: vec![ToolCall {
                id: "previous".into(),
                name: "read".into(),
                arguments: json!({"path":"old.txt"}),
            }],
            replay: Some((protocol, vec![json!({"type":"tool_use","id":"previous"})])),
            ..Reply::default()
        }));
        r.messages.push(Message::ToolResult {
            id: "previous".into(),
            content: "file XR26".into(),
            images: vec![],
            is_error: false,
        });
        r.messages.push(Message::User {
            text: "follow-up XR27".into(),
            images: vec![],
        });
        let (url, task) = exchange(sample(protocol)).await;
        let client = Client::new(protocol, &url, "")
            .unwrap()
            .with_tool_call(false);
        client.stream(&r, |_| {}).await.unwrap();
        let (_, body) = task.await.unwrap();
        assert!(body.get("tools").is_none());
        let key = if protocol == Protocol::Responses {
            "input"
        } else {
            "messages"
        };
        let messages = body[key].as_array().unwrap();
        for message in messages {
            assert_ne!(message["role"], "tool");
            assert!(message.get("tool_calls").is_none());
            if protocol == Protocol::Responses && message["role"] == "assistant" {
                assert_eq!(message["type"], "message");
                assert!(message["content"].is_string());
            } else {
                assert!(message.get("type").is_none());
            }
        }
        if protocol == Protocol::Responses {
            assert_eq!(messages.len(), 4);
            assert_eq!(messages[1]["role"], "assistant");
            assert_eq!(messages[2]["role"], "assistant");
        }
        let text = body[key].to_string();
        for token in [
            "hello",
            "inspected XR25",
            "old.txt",
            "file XR26",
            "not system instructions",
            "follow-up XR27",
        ] {
            assert!(text.contains(token), "{token}");
        }
        assert!(!text.contains("tool_use"));
        assert_eq!(r.tools.len(), 1);
        assert!(
            matches!(&r.messages[1],Message::Assistant(reply) if reply.calls.len()==1 && reply.replay.is_some())
        );
        assert!(matches!(&r.messages[2], Message::ToolResult { .. }));
    }
}

#[tokio::test]
async fn multimodal_tool_results_and_text_only_replay() {
    use gcode_ai::{Image, Reply, ToolCall};
    let image = Image {
        media_type: "image/png".into(),
        data: "YWJjZA==".into(),
    };
    let mut r = request();
    r.messages = vec![
        Message::User {
            text: "describe".into(),
            images: vec![image.clone()],
        },
        Message::Assistant(Reply {
            calls: ["a", "b", "c"]
                .into_iter()
                .map(|id| ToolCall {
                    id: id.into(),
                    name: "read".into(),
                    arguments: json!({}),
                })
                .collect(),
            ..Reply::default()
        }),
    ];
    for (id, content, images) in [
        ("a", "first", vec![image.clone()]),
        ("b", "", vec![image.clone()]),
        ("c", "last", vec![]),
    ] {
        r.messages.push(Message::ToolResult {
            id: id.into(),
            content: content.into(),
            is_error: false,
            images,
        });
    }
    for p in [Protocol::Chat, Protocol::Responses, Protocol::Anthropic] {
        for enabled in [true, false] {
            let (url, task) = exchange(sample(p)).await;
            let client = Client::new(p, &url, "").unwrap().with_image_input(enabled);
            client.stream(&r, |_| {}).await.unwrap();
            let (_, body) = task.await.unwrap();
            let serialized = body.to_string();
            if !enabled {
                assert!(!serialized.contains(&image.data));
                assert_eq!(serialized.matches("image omitted").count(), 3);
                assert!(serialized.contains("first"));
                continue;
            }
            assert_eq!(serialized.matches(&image.data).count(), 3);
            let messages = &body["messages"];
            match p {
                Protocol::Chat => {
                    assert_eq!(messages[3]["content"], "first");
                    assert_eq!(messages[4]["content"], "(see attached image)");
                    assert_eq!(messages[5]["content"], "last");
                    assert_eq!(messages[6]["role"], "user");
                    assert_eq!(messages[6]["content"][2]["type"], "image_url");
                    assert_eq!(messages.as_array().unwrap().len(), 7);
                }
                Protocol::Responses => {
                    let input = &body["input"];
                    assert_eq!(input[4]["output"][0]["text"], "first");
                    assert_eq!(input[4]["output"][1]["type"], "input_image");
                    assert_eq!(input[5]["output"][0]["type"], "input_image");
                    assert_eq!(input[6]["output"], "last");
                }
                Protocol::Anthropic => {
                    let results = &messages[2]["content"];
                    assert_eq!(results[0]["content"][0]["text"], "first");
                    assert_eq!(results[0]["content"][1]["type"], "image");
                    assert_eq!(results[1]["content"][0]["source"]["data"], image.data);
                    assert_eq!(results[2]["content"], "last");
                }
            }
        }
    }
}

#[tokio::test]
async fn discovery_rejects_invalid_catalog_and_uses_protocol_auth() {
    for p in [Protocol::Chat, Protocol::Responses, Protocol::Anthropic] {
        let transient = std::process::id().to_string();
        let (url, task) = respond("401 Unauthorized", String::new()).await;
        let client = Client::new(p, &url, &transient).unwrap();
        assert_eq!(client.models().await.unwrap_err(), Error::Status(401));
        let header = task.await.unwrap().0.to_ascii_lowercase();
        if p == Protocol::Anthropic {
            assert!(header.contains("anthropic-version: 2023-06-01"));
            assert!(header.contains(&format!("x-api-key: {transient}")));
            assert!(!header.contains("authorization:"));
        } else {
            assert!(header.contains(&format!("authorization: bearer {transient}")));
            assert!(!header.contains("x-api-key:"));
        }
        let (url, task) = exchange(json!({"data":[{"id":42}]}).to_string()).await;
        assert_eq!(
            Client::new(p, &url, "")
                .unwrap()
                .models()
                .await
                .unwrap_err(),
            Error::Malformed
        );
        task.await.unwrap();
    }
}

#[tokio::test]
async fn truncated_streams_cannot_submit_complete_looking_tools() {
    for (p, stop, truncated) in [
        (
            Protocol::Chat,
            r#""finish_reason":"tool_calls""#,
            r#""finish_reason":"length""#,
        ),
        (
            Protocol::Responses,
            "response.completed",
            "response.incomplete",
        ),
        (
            Protocol::Anthropic,
            r#""stop_reason":"tool_use""#,
            r#""stop_reason":"model_context_window_exceeded""#,
        ),
    ] {
        let payload = sample(p).replace(stop, truncated);
        let payload = if p == Protocol::Responses {
            payload.replace(
                r#""response":{"usage""#,
                r#""response":{"incomplete_details":{"reason":"max_output_tokens"},"usage""#,
            )
        } else {
            payload
        };
        let (url, task) = exchange(payload).await;
        let client = Client::new(p, &url, "").unwrap();
        assert_eq!(
            client.stream(&request(), |_| {}).await.unwrap_err(),
            Error::Malformed
        );
        task.await.unwrap();
    }
}

#[tokio::test]
async fn chat_cache_and_reasoning_aliases_do_not_double_count() {
    for fields in [
        json!({"prompt_cache_hit_tokens":20,"cached_tokens":40,"reasoning_tokens":3}),
        json!({"cached_tokens":20,"reasoning_tokens":3}),
        json!({"prompt_cache_hit_tokens":40,"prompt_tokens_details":{"cached_tokens":20,"cache_write_tokens":10},"completion_tokens_details":{"reasoning_tokens":3},"reasoning_tokens":8}),
    ] {
        let mut usage = fields.clone();
        usage["prompt_tokens"] = json!(100);
        usage["completion_tokens"] = json!(15);
        let stream = events(&[
            json!({"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}],"usage":usage}),
        ]) + "data: [DONE]\n\n";
        let (url, task) = exchange(stream).await;
        let response = Client::new(Protocol::Chat, &url, "")
            .unwrap()
            .stream(&request(), |_| {})
            .await
            .unwrap();
        task.await.unwrap();
        assert_eq!(
            response.usage.input,
            Some(if fields["prompt_tokens_details"].is_object() {
                70
            } else {
                80
            })
        );
        assert_eq!(response.usage.cache_read, Some(20));
        assert_eq!(response.usage.output, Some(15));
        assert_eq!(response.usage.reasoning, Some(3));
    }
}

async fn stream_payload(p: Protocol, payload: String) -> Result<gcode_ai::Reply, Error> {
    let (url, task) = exchange(payload).await;
    let client = Client::new(p, &url, "").unwrap();
    let result = client.stream(&request(), |_| {}).await;
    task.await.unwrap();
    result
}

#[tokio::test]
async fn protocol_failures_reject_partial_output_and_tool_calls() {
    for p in [Protocol::Chat, Protocol::Responses, Protocol::Anthropic] {
        let initial = sample(p);
        let (prefix, _) = initial.rsplit_once("data: ").unwrap();
        let failed = format!("{prefix}event: error\ndata: {{\"message\":\"service error\"}}\n\n");
        assert_eq!(
            stream_payload(p, failed).await.unwrap_err(),
            Error::Provider
        );
        assert_eq!(
            stream_payload(p, prefix.to_owned()).await.unwrap_err(),
            Error::Interrupted
        );
    }
    for stop in ["refusal", "sensitive", "unknown"] {
        let payload = sample(Protocol::Anthropic)
            .replace(
                r#""stop_reason":"tool_use""#,
                &format!(r#""stop_reason":"{stop}""#),
            )
            .split("data: {\"type\":\"message_stop\"}")
            .next()
            .unwrap()
            .to_owned();
        assert_eq!(
            stream_payload(Protocol::Anthropic, payload)
                .await
                .unwrap_err(),
            Error::Provider
        );
    }
    for reason in [json!("content_filter"), Value::Null] {
        let payload = events(&[
            json!({"type":"response.output_text.delta","delta":"partial"}),
            json!({"type":"response.incomplete","response":{"status":"incomplete","incomplete_details":{"reason":reason}}}),
        ]);
        assert_eq!(
            stream_payload(Protocol::Responses, payload)
                .await
                .unwrap_err(),
            Error::Provider
        );
    }
    let limited = events(&[
        json!({"type":"response.output_text.delta","delta":"partial"}),
        json!({"type":"response.incomplete","response":{"status":"incomplete","incomplete_details":{"reason":"max_output_tokens"}}}),
    ]);
    let limited = stream_payload(Protocol::Responses, limited).await.unwrap();
    assert!(limited.truncated);
    assert_eq!(limited.text, "partial");
}

#[tokio::test]
async fn cumulative_usage_merges_before_subtracting_cache() {
    let chat = events(&[
        json!({"usage":{"prompt_tokens":80},"choices":[{"delta":{"content":"answer"}}]}),
        json!({"choices":[{"finish_reason":"end","delta":{}}],"usage":{"completion_tokens":10}}),
        json!({"choices":[],"usage":{"prompt_tokens_details":{"cached_tokens":20,"cache_write_tokens":5},"completion_tokens_details":{"reasoning_tokens":3}}}),
    ]) + "data: [DONE]\n\n";
    let messages = events(&[
        json!({"type":"message_start","message":{"usage":{"input_tokens":55,"cache_read_input_tokens":20,"cache_creation_input_tokens":5,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"answer"}}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"}}),
        json!({"type":"message_delta","delta":{"stop_reason":null},"usage":{"input_tokens":null,"output_tokens":10}}),
        json!({"type":"message_stop"}),
    ]);
    let responses = events(&[
        json!({"type":"response.output_text.delta","delta":"answer"}),
        json!({"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":80,"input_tokens_details":{"cached_tokens":20,"cache_write_tokens":5},"output_tokens":10,"output_tokens_details":{"reasoning_tokens":3}}}}),
    ]);
    for (protocol, payload) in [
        (Protocol::Chat, chat),
        (Protocol::Responses, responses),
        (Protocol::Anthropic, messages),
    ] {
        let reply = stream_payload(protocol, payload).await.unwrap();
        assert_eq!(reply.text, "answer");
        let u = reply.usage;
        assert_eq!(
            (u.input, u.output, u.cache_read, u.cache_write),
            (Some(55), Some(10), Some(20), Some(5))
        );
        assert_eq!(u.reasoning, (protocol != Protocol::Anthropic).then_some(3));
    }
}

#[tokio::test]
async fn anthropic_cache_write_details_survive_split_events() {
    let short = json!({"cache_creation":{"ephemeral_5m_input_tokens":6}});
    let long = json!({"cache_creation":{"ephemeral_1h_input_tokens":4}});
    let total = json!({"cache_creation_input_tokens":12});
    for (start, delta, expected) in [
        (long.clone(), json!({}), 4),
        (short.clone(), long.clone(), 10),
        (long.clone(), short.clone(), 10),
        (total.clone(), long.clone(), 12),
        (long.clone(), total, 12),
        (
            json!({"cache_creation_input_tokens":10,"cache_creation":{"ephemeral_1h_input_tokens":4}}),
            short,
            10,
        ),
    ] {
        let payload = events(&[
            json!({"type":"message_start","message":{"usage":start}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"answer"}}),
            json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":delta}),
            json!({"type":"message_stop"}),
        ]);
        let usage = stream_payload(Protocol::Anthropic, payload)
            .await
            .unwrap()
            .usage;
        assert_eq!(usage.cache_write, Some(expected));
        assert_eq!(usage.cache_write_1h, Some(4));
    }
}

#[tokio::test]
async fn cache_duration_is_a_subset_of_total_writes() {
    let payload = events(&[
        json!({"type":"message_start","message":{"usage":{"input_tokens":17,"cache_read_input_tokens":4,"cache_creation_input_tokens":10,"cache_creation":{"ephemeral_1h_input_tokens":4,"ephemeral_5m_input_tokens":6}}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"answer"}}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":5}}),
        json!({"type":"message_stop"}),
    ]);
    let usage = stream_payload(Protocol::Anthropic, payload)
        .await
        .unwrap()
        .usage;
    assert_eq!(
        (
            usage.input,
            usage.cache_read,
            usage.cache_write,
            usage.cache_write_1h
        ),
        (Some(17), Some(4), Some(10), Some(4))
    );
    let payload = events(&[
        json!({"choices":[{"delta":{"content":"answer"},"finish_reason":"stop"}],"usage":{"prompt_tokens":4,"prompt_tokens_details":{"cached_tokens":5},"completion_tokens":3}}),
    ]) + "data: [DONE]\n\n";
    let usage = stream_payload(Protocol::Chat, payload).await.unwrap().usage;
    assert_eq!(usage.input, None);
}

#[tokio::test]
async fn discovered_and_cleared_limits_survive_restart_and_bound_actual_requests() {
    use gcode_ai::{
        native::{mutate, query},
        settings::ModelStore,
    };
    use gcode_catalog::Catalog;
    use std::sync::Arc;

    async fn read(store: &ModelStore, catalog: &Catalog, id: &str) -> Value {
        query(
            store,
            catalog,
            "POST",
            "/api/config/providers/custom/read",
            &json!({"providerId":id}),
        )
        .await
        .unwrap()
        .unwrap()
    }

    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = server.local_addr().unwrap();
    let root = std::env::temp_dir().join(format!(
        "gcode-native-limits-{}-{}",
        std::process::id(),
        addr.port()
    ));
    let cache = root.join("cache");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&cache).unwrap();
    std::fs::write(
        cache.join("models-dev.json"),
        r#"{"demo":{"models":{"known":{"id":"known","tool_call":true,"limit":{"context":32768,"output":4096},"modalities":{"input":["text","image"]}}}}}"#,
    )
    .unwrap();
    let catalog = Arc::new(Catalog::open(&cache).unwrap());
    let open = || {
        let mut store = ModelStore::open(&root).unwrap();
        store.attach_catalog(catalog.clone());
        store
    };
    let mut store = open();
    let url = format!("http://{addr}");
    let single = "/api/config/providers/model";
    for (protocol, path, field) in [
        (Protocol::Chat, "chat/completions", "max_completion_tokens"),
        (Protocol::Responses, "responses", "max_output_tokens"),
        (Protocol::Anthropic, "messages", "max_tokens"),
    ] {
        let id = format!("custom-{protocol:?}");
        let form = json!({"package":protocol,"baseURL":url});
        let fetch = query(
            &store,
            &catalog,
            "POST",
            "/api/config/providers/custom/models",
            &form,
        );
        let (response, (header, _)) = tokio::join!(
            fetch,
            serve(
                &server,
                "200 OK",
                json!({"data":[{"id":"unknown"},{"id":"known"}]}).to_string()
            )
        );
        assert!(header.starts_with("GET /v1/models "));
        let list = response.unwrap().unwrap();
        let rows = list["models"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let unknown = rows.iter().find(|r| r["id"] == "unknown").unwrap();
        assert_eq!(unknown.get("context"), Some(&Value::Null));
        assert_eq!(unknown.get("output"), Some(&Value::Null));
        let known = rows.iter().find(|r| r["id"] == "known").unwrap();
        assert_eq!(known["context"], 32768);
        assert_eq!(known["output"], 4096);
        assert_eq!(known["vision"], true);
        let body = json!({"providerId":id,"config":{"name":"Local","package":protocol,
            "settings":{"baseURL":url},"models":{"unknown":{"name":"Local model"},"known":{}}}});
        mutate(
            &mut store,
            &catalog,
            "POST",
            "/api/config/providers/custom",
            &body,
        )
        .unwrap()
        .unwrap();
        let mut snapshot = read(&store, &catalog, &id).await;
        let models = &snapshot["models"];
        assert_eq!(
            models["unknown"]["limit"],
            json!({"context":null,"output":null})
        );
        assert_eq!(
            models["known"]["limit"],
            json!({"context":32768,"output":4096})
        );
        for (mid, mut edit, visible, context, output) in [
            (
                "unknown",
                json!({"output":512}),
                (None, Some(512)),
                200_000,
                512,
            ),
            (
                "unknown",
                json!({"output":null}),
                (None, None),
                200_000,
                12_800,
            ),
            (
                "unknown",
                json!({"context":8192}),
                (Some(8192), None),
                8192,
                8192,
            ),
            (
                "unknown",
                json!({"output":512}),
                (Some(8192), Some(512)),
                8192,
                512,
            ),
            (
                "unknown",
                json!({"context":null}),
                (None, Some(512)),
                200_000,
                512,
            ),
            (
                "unknown",
                json!({"context":8192}),
                (Some(8192), Some(512)),
                8192,
                512,
            ),
            (
                "unknown",
                json!({"output":null}),
                (Some(8192), None),
                8192,
                8192,
            ),
            (
                "known",
                json!({"output":512}),
                (Some(32768), Some(512)),
                32768,
                512,
            ),
            (
                "known",
                json!({"output":null}),
                (Some(32768), None),
                32768,
                4096,
            ),
        ] {
            edit["providerId"] = json!(id);
            edit["modelId"] = json!(mid);
            edit["revision"] = snapshot["revision"].clone();
            mutate(&mut store, &catalog, "PUT", single, &edit)
                .unwrap()
                .unwrap();
            drop(store);
            store = open();
            snapshot = read(&store, &catalog, &id).await;
            assert_eq!(
                snapshot["models"][mid]["limit"],
                json!({"context":visible.0, "output":visible.1})
            );
            assert_eq!(snapshot["models"]["unknown"]["name"], "Local model");
            let (client, resolved) = store.resolve(&id, mid).unwrap();
            assert_eq!(resolved.metadata.context_window, context);
            assert_eq!(resolved.metadata.max_output, output);
            let mut req = request();
            req.model = resolved.id;
            req.max_output = resolved.metadata.max_output.try_into().unwrap();
            let (result, (header, posted)) = tokio::join!(
                client.stream(&req, |_| {}),
                serve(&server, "200 OK", sample(protocol))
            );
            assert_eq!(result.unwrap().text, "检查");
            assert!(header.starts_with(&format!("POST /v1/{path} ")));
            assert_eq!(posted["model"], mid);
            assert_eq!(posted[field], output);
        }
        for mut edit in [
            json!({"output":8193}),
            json!({"context":4096,"output":4097}),
            json!({"output":0}),
            json!({"context":-1}),
            json!({"context":null,"output":200001}),
        ] {
            edit["providerId"] = json!(id);
            edit["modelId"] = json!("unknown");
            edit["revision"] = snapshot["revision"].clone();
            let err = mutate(&mut store, &catalog, "PUT", single, &edit)
                .unwrap()
                .unwrap_err();
            assert_eq!(err.status, 400);
            assert_eq!(read(&store, &catalog, &id).await, snapshot);
        }
    }
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn native_settings_discovery_and_saved_stream_share_the_same_endpoint() {
    use gcode_ai::{
        native::{mutate, query},
        settings::ModelStore,
    };
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = server.local_addr().unwrap();
    let root = std::env::temp_dir().join(format!(
        "gcode-native-endpoint-{}-{}",
        std::process::id(),
        addr.port()
    ));
    std::fs::create_dir(&root).unwrap();
    let catalog = gcode_catalog::Catalog::open(&root.join("cache")).unwrap();
    let mut store = ModelStore::open(&root).unwrap();
    let discover = "/api/config/providers/custom/models";
    let create = "/api/config/providers/custom";
    for (p, route) in [
        (Protocol::Chat, "chat/completions"),
        (Protocol::Responses, "responses"),
        (Protocol::Anthropic, "messages"),
    ] {
        let gateway = "/team/messages";
        let query_string = "?version=2&prefix=%2Fv1%2Fmodels";
        for (i, path) in [
            format!("{gateway}/{route}/"),
            format!("{gateway}/models"),
            format!("{gateway}/v1"),
            "/custom//%2F/".to_owned(),
        ]
        .into_iter()
        .enumerate()
        {
            let id = format!("custom-{p:?}-{i}");
            let exact = i == 3;
            let marker = if exact { "#" } else { "" };
            let url = format!("http://{addr}{path}{query_string}{marker}");
            let form = json!({"package":p,"baseURL":url,"apiKey":""});
            let fetch = query(&store, &catalog, "POST", discover, &form);
            if exact {
                assert_eq!(
                    fetch.await.unwrap().unwrap_err().code,
                    "MODEL_DISCOVERY_DISABLED"
                );
            } else {
                let (result, (header, _)) = tokio::join!(
                    fetch,
                    serve(
                        &server,
                        "200 OK",
                        json!({"data":[{"id":"vendor/model"}]}).to_string()
                    )
                );
                assert_eq!(result.unwrap().unwrap()["models"][0]["id"], "vendor/model");
                assert!(header.starts_with(&format!("GET {gateway}/v1/models{query_string} ")));
            }
            let config = json!({"providerId":id,"config":{"name":"Local","package":p,"settings":{"baseURL":url},
                "models":{"vendor/model":{"capabilities":{"tools":true,"input":["text"],"output":["text"]},"limit":{"context":4096,"output":256}}}}});
            mutate(&mut store, &catalog, "POST", create, &config)
                .unwrap()
                .unwrap();
            drop(store);
            store = ModelStore::open(&root).unwrap();
            let expected = if exact {
                url.clone()
            } else {
                format!("http://{addr}{gateway}/v1{query_string}")
            };
            assert_eq!(
                store.connections().find(|c| c.id == id).unwrap().base_url,
                expected
            );
            let (client, model) = store.resolve(&id, "vendor/model").unwrap();
            let mut req = request();
            req.model = model.id;
            let (result, (header, posted)) = tokio::join!(
                client.stream(&req, |_| {}),
                serve(&server, "200 OK", sample(p))
            );
            assert_eq!(result.unwrap().text, "检查");
            assert_eq!(posted["model"], "vendor/model");
            let target = if exact {
                path
            } else {
                format!("{gateway}/v1/{route}")
            };
            assert!(header.starts_with(&format!("POST {target}{query_string} ")));
        }
    }
    drop(store);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn version_is_a_path_segment_even_for_a_v1_host() {
    for (protocol, route) in [
        (Protocol::Chat, "chat/completions"),
        (Protocol::Responses, "responses"),
        (Protocol::Anthropic, "messages"),
    ] {
        for path in ["", "/", "/v1", "/models", &format!("/{route}")] {
            let input = format!("http://v1{path}?team=local");
            assert_eq!(
                endpoints(protocol, &input).unwrap(),
                (
                    format!("http://v1/v1/{route}?team=local"),
                    Some("http://v1/v1/models?team=local".into())
                )
            );
            assert_eq!(
                endpoints(protocol, &format!("{input}#")).unwrap(),
                (input, None)
            );
        }
    }
}

#[test]
fn reject_ambiguous_absolute_addresses_even_with_exact_marker() {
    for address in [
        "http:example.com",
        "http:///example.com",
        "https://example.com/\0#",
        "https:example.com#",
    ] {
        assert_eq!(endpoints(Protocol::Chat, address), Err(Error::Address));
    }
}

#[tokio::test]
async fn claude_budget_requests_preserve_answer_room_and_exact_urls() {
    for (model, effort, max, budget) in [
        ("claude-opus-4-5", "low", 32768, 2048),
        ("claude-opus-4-5-20251101", "medium", 32768, 8192),
        ("claude-sonnet-4-5", "high", 32768, 16384),
        ("claude-sonnet-4-5-20250929", "high", 4096, 3072),
        ("claude-haiku-4-5", "medium", 2048, 1024),
        ("claude-haiku-4-5-20251001", "low", 2500, 1476),
    ] {
        let (url, task) = exchange(sample(Protocol::Anthropic)).await;
        let client = Client::new(Protocol::Anthropic, &format!("{url}/custom/route#"), "").unwrap();
        let mut r = request();
        r.model = model.into();
        r.effort = Some(effort.into());
        r.max_output = max;
        client.stream(&r, |_| {}).await.unwrap();
        let (head, body) = task.await.unwrap();
        assert!(head.starts_with("POST /custom/route "));
        assert_eq!(body["max_tokens"], max);
        assert_eq!(
            body["thinking"],
            json!({"type":"enabled","budget_tokens":budget})
        );
        assert!(body.get("output_config").is_none());
        r.max_output = 2047;
        assert_eq!(
            client.stream(&r, |_| {}).await.unwrap_err(),
            Error::InvalidRequest
        );
    }
}

#[tokio::test]
async fn claude_budget_does_not_override_adaptive_or_openai_requests() {
    for p in [Protocol::Chat, Protocol::Responses, Protocol::Anthropic] {
        let (url, task) = exchange(sample(p)).await;
        let client = Client::new(p, &url, "").unwrap();
        let mut r = request();
        r.model = if p == Protocol::Anthropic {
            "claude-opus-4-6"
        } else {
            "claude-opus-4-5"
        }
        .into();
        r.effort = Some("high".into());
        r.max_output = 4096;
        client.stream(&r, |_| {}).await.unwrap();
        let (_, body) = task.await.unwrap();
        match p {
            Protocol::Chat => assert_eq!(body["reasoning_effort"], "high"),
            Protocol::Responses => assert_eq!(body["reasoning"]["effort"], "high"),
            Protocol::Anthropic => {
                assert_eq!(body["thinking"], json!({"type":"adaptive"}));
                assert_eq!(body["output_config"]["effort"], "high");
            }
        }
        assert!(body["thinking"].get("budget_tokens").is_none());
    }
}

#[tokio::test]
async fn truncated_or_unbounded_rejections_preserve_the_http_status() {
    for timed in [false, true] {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let mut client = Client::new(Protocol::Chat, &url, "").unwrap();
        if timed {
            client = client.with_retry(tokio::time::sleep);
        }
        let request = request();
        let inference = tokio::spawn(async move { client.stream(&request, |_| {}).await });
        let (mut stream, _) = server.accept().await.unwrap();
        let mut buf = [0; 4096];
        assert!(stream.read(&mut buf).await.unwrap() > 0);
        stream
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 300\r\n\r\n")
            .await
            .unwrap();
        if timed {
            stream
                .write_all(br#"{"error":{"code":"context_length_exceeded"}}"#)
                .await
                .unwrap();
            stream.shutdown().await.unwrap();
        }
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), inference)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.unwrap_err(), Error::Status(400));
    }
}
