mod common;
use common::{receive, respond, Project};
use gcode_ai::settings::Credential;
use gcode_coding_agent::Event;
use gcode_sessions::Body;
use serde_json::{json, Value};
use std::{io, sync::Arc, time::Duration};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn partial_responses_failure_matches_reopened_message_and_analytics() -> io::Result<()> {
    use std::io::Write;
    let (dir, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.protocol = gcode_ai::Protocol::Responses;
    config.models[0].metadata.pricing = Some(serde_json::from_value(
        json!({"input":1,"cache_read":0.5,"output":4,"reasoning":3}),
    )?);
    app.models()?
        .save(config, Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"usage-failure","text":"Inspect"}),
        move |_, event| {
            let _ = tx.send(event);
        },
    )
    .await
    .unwrap()?;
    let (mut socket, request) = receive(&listener)?;
    assert!(request["input"].is_array());
    let delta = json!({"type":"response.output_text.delta","delta":"Partial answer"});
    let failure = json!({"type":"response.failed","response":{"status":"failed","usage":{
        "input_tokens":31,"input_tokens_details":{"cached_tokens":8},
        "output_tokens":9,"output_tokens_details":{"reasoning_tokens":4}
    }}});
    let stream = format!(
        "event: response.output_text.delta\ndata: {delta}\n\nevent: response.failed\ndata: {failure}\n\n"
    );
    write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{stream}",stream.len())?;
    drop(socket);
    let mut attempts = Vec::new();
    let mut partial = String::new();
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            match rx.recv().await.unwrap() {
                Event::Inference(entry) => attempts.push(entry),
                Event::Stream(gcode_ai::Delta::Text(text)) => partial.push_str(&text),
                Event::Finished { error, cancelled } => {
                    assert!(error.is_some() && !cancelled);
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(partial, "Partial answer");
    assert_eq!(attempts.len(), 1);
    drop(app);

    let reopened = gcode_core::Application::open(&dir.0)?;
    let route = |suffix: &str| {
        reopened
            .sessions
            .route(
                "GET",
                &format!("/api/session/{id}/message{suffix}"),
                &Value::Null,
            )
            .unwrap()
    };
    let page = route("?type=assistant&limit=10")?;
    assert_eq!(page["data"].as_array().unwrap().len(), 1);
    let row = route(&format!("/{}", attempts[0]))?;
    assert_eq!(row, page["data"][0]);
    assert_eq!(row["finish"], "error");
    assert_eq!(row["parts"][0]["text"], partial);
    assert_eq!(row["providerID"], "connection");
    assert_eq!(row["modelID"], "vendor/model");
    let stats = reopened
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    let summary = &stats["summary"];
    let tokens = &row["info"]["tokens"];
    assert_eq!(row["tokens"], *tokens);
    for (value, key, expected) in [
        (&tokens["input"], "inputTokens", 23),
        (&tokens["cache"]["read"], "cacheReadTokens", 8),
        (&tokens["output"], "outputTokens", 5),
        (&tokens["reasoning"], "reasoningTokens", 4),
    ] {
        assert_eq!(*value, expected, "{key}");
        assert_eq!(summary[key], *value, "{key}");
    }
    assert_eq!(summary["totalTokens"], 40);
    assert_eq!(summary["unpricedCalls"], 0);
    assert_eq!(summary["missingUsageCalls"], 0);
    assert_eq!(row["cost"], 59.0 / 1_000_000.0);
    assert_eq!(row["info"]["cost"], row["cost"]);
    assert_eq!(summary["costUsd"], row["cost"]);
    let ledger = reopened
        .sessions
        .charges()?
        .into_iter()
        .find(|row| row.id == id)
        .unwrap();
    assert_eq!(ledger.charges.len(), 1);
    assert_eq!(ledger.charges[0].turn, "usage-failure");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn split_cache_usage_is_billed_once_after_reopen() -> io::Result<()> {
    use std::io::Write;
    let (dir, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.protocol = gcode_ai::Protocol::Anthropic;
    config.models[0].metadata.pricing = Some(serde_json::from_value(
        json!({"input":2,"output":8,"cache_read":0.5,"cache_write":3}),
    )?);
    app.models()?
        .save(config, Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"usage-cache","text":"Hello"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (mut socket, _) = receive(&listener)?;
    let stream = [
        json!({"type":"message_start","message":{"usage":{"input_tokens":17,"cache_read_input_tokens":4,"cache_creation":{"ephemeral_5m_input_tokens":6}}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"OK"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":5,"cache_creation":{"ephemeral_1h_input_tokens":4}}}),
        json!({"type":"message_stop"}),
    ].map(|event| format!("data: {event}\n\n")).join("");
    write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{stream}",stream.len())?;
    drop(socket);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    drop(app);
    let reopened = gcode_core::Application::open(&dir.0)?;
    let ledgers = reopened.sessions.charges()?;
    let ledger = ledgers.iter().find(|row| row.id == id).unwrap();
    assert_eq!(ledger.charges.len(), 1);
    let charge = &ledger.charges[0];
    assert_eq!(charge.usage.cache_write_1h, Some(4));
    assert_eq!(charge.usage.cache_write, Some(10));
    assert_eq!(charge.usd, Some(110.0 / 1_000_000.0));
    let stats = reopened
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    let summary = &stats["summary"];
    assert_eq!(summary["totalTokens"], 36);
    assert_eq!(summary["cacheWriteTokens"], 10);
    assert_eq!(summary["unpricedCalls"], 0);
    assert_eq!(summary["costUsd"], 110.0 / 1_000_000.0);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prices_real_calls_and_deduplicates_branch_history() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.models[0].metadata.pricing =
        Some(serde_json::from_value(json!({"input":2.0,"output":4.0}))?);
    app.models()?
        .save(config, Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"usage-1","text":"Hello"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, _) = receive(&listener)?;
    respond(socket, json!({"content":"Ok"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    let s = app.sessions.resume(&id)?;
    let mut clone = s.clone_branch()?;
    clone.append(Body::Custom{custom_type:"gcode.usage".into(),data:json!({"model":"new","usage":{"input":50,"output":30,"reasoning":10,"cache_read":20,"cache_write":10},"turn":"later","usd":null})})?;
    clone.archive(true)?;
    let get = |query: &str| {
        app.usage_request("GET", &format!("/api/usage/analytics?{query}"))
            .unwrap()
    };
    let snapshot = get("range=today&groupBy=provider&tzOffsetMinutes=-480")?;
    let summary = &snapshot["summary"];
    assert_eq!(summary["totalTokens"], 125);
    assert_eq!(summary["sessions"], 2);
    assert_eq!(summary["turns"], 2);
    assert_eq!(summary["unpricedCalls"], 1);
    assert_eq!(summary["missingUsageCalls"], 0);
    assert_eq!(summary["cacheHitRate"], json!(20.0 / 90.0));
    assert_eq!(summary["outputTokens"], 25);
    assert_eq!(summary["reasoningTokens"], 10);
    assert!((summary["costUsd"].as_f64().unwrap() - 0.00004).abs() < 1e-12);
    assert_eq!(
        snapshot["meta"]["startTs"].as_i64().unwrap() % 86400000,
        57600000
    );
    assert_eq!(snapshot["heatmap"].as_array().unwrap().len(), 365);
    assert_eq!(
        snapshot["buckets"].as_array().unwrap().last().unwrap()["breakdown"]["connection"]
            ["tokens"],
        125
    );
    assert_eq!(
        get("model=vendor%2Fmodel&range=7d&provider=connection")?["summary"]["totalTokens"],
        15
    );
    assert_eq!(
        get("project=no-such-project")?["meta"]["emptyReason"],
        "filtered_empty"
    );
    assert!(get("range=bad").is_err());
    drop(app);
    let reopened = gcode_core::Application::open(&dir.0)?;
    let all: Value = reopened
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    assert_eq!(all["summary"]["totalTokens"], 125);
    assert!(all["previousPeriod"].is_null());
    let mut parent = reopened.sessions.create(&dir.0)?;
    parent.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"childSessionId":id,"turn":"parent","model":"vendor/model","usage":{"input":10,"output":5},"usd":0.00004}),
    })?;
    let current = || {
        reopened
            .usage_request("GET", "/api/usage/analytics?range=all")
            .unwrap()
    };
    assert_eq!(current()?["summary"]["totalTokens"], 125);
    parent.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"model":"unknown","usage":{},"usd":null}),
    })?;
    let partial = current()?;
    assert_eq!(partial["summary"]["missingUsageCalls"], 1);
    assert_eq!(partial["summary"]["unpricedCalls"], 2);
    assert_eq!(partial["summary"]["totalTokens"], 125);
    assert_eq!(partial["summary"]["costUsd"], summary["costUsd"]);
    parent.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"model":"bad-detail","usage":{"input":2,"output":3,"reasoning":30},"usd":null}),
    })?;
    let inconsistent = current()?;
    assert_eq!(inconsistent["summary"]["totalTokens"], 130);
    assert_eq!(inconsistent["summary"]["reasoningTokens"], 10);
    assert_eq!(inconsistent["summary"]["missingUsageCalls"], 2);
    parent.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"model":"bad-cache","usage":{"input":2,"output":3,"cache_write":5,"cache_write_1h":8},"usd":null}),
    })?;
    let bad_cache = current()?;
    assert_eq!(bad_cache["summary"]["missingUsageCalls"], 3);
    assert_eq!(bad_cache["summary"]["totalTokens"], 140);
    assert_eq!(bad_cache["summary"]["costUsd"], summary["costUsd"]);
    parent.append(Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"usage":{"input":"invalid"}}),
    })?;
    assert!(current().is_err());
    assert!(reopened
        .sessions
        .list(None, false, "", 0, 100)?
        .errors
        .is_empty());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn desktop_prices_new_calls_from_current_catalog_without_repricing_history() -> io::Result<()>
{
    use gcode_core::native::Desktop;
    let (dir, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.models[0].metadata.pricing = Some(serde_json::from_value(
        json!({"input":2,"output":4,"cache_read":1}),
    )?);
    app.models()?
        .save(config, Credential::Clear)
        .map_err(io::Error::other)?;
    let cache = app.sessions.data_dir().join("cache");
    std::fs::create_dir_all(&cache)?;
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    drop(app);
    for (index, (price, input, output)) in [
        (json!({"input":5,"output":8}), 5, 8),
        (json!({"input":6,"output":-1}), 6, 4),
        (Value::Null, 2, 4),
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(
            cache.join("models-dev.json"),
            serde_json::to_vec(&json!({
                "vendor":{"models":{"model":{"id":"model","cost":price}}}
            }))?,
        )?;
        let desktop = Desktop::open(&dir.0)?;
        let providers = desktop
            .models("GET", "/api/provider", &Value::Null)
            .await
            .unwrap()
            .unwrap();
        let cost = &providers["data"][0]["models"]["vendor/model"]["cost"];
        assert_eq!(cost["input"].as_f64(), Some(input as f64));
        assert_eq!(cost["output"].as_f64(), Some(output as f64));
        assert_eq!(cost["cache_read"].as_f64(), Some(1.));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        desktop
            .app
            .prompt(
                "POST",
                &format!("/api/session/{id}/prompt"),
                &json!({"id":format!("priced-{index}"),"text":"calculate"}),
                move |_, evt| {
                    if let Event::Finished { error, cancelled } = evt {
                        let _ = tx.send((error, cancelled));
                    }
                },
            )
            .await
            .unwrap()?;
        let (socket, _) = receive(&listener)?;
        respond(socket, json!({"content":"done"}))?;
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(8), rx.recv())
                .await
                .unwrap(),
            Some((None, false))
        );
        let ledgers = desktop.app.sessions.charges()?;
        let charges = &ledgers.iter().find(|s| s.id == id).unwrap().charges;
        assert_eq!(charges.len(), index + 1);
        for (charge, expected) in charges.iter().zip([90., 80., 40.]) {
            assert!((charge.usd.unwrap() - expected / 1_000_000.).abs() < 1e-12);
        }
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assistant_charges_survive_provider_change_without_repricing() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.models[0].metadata.pricing =
        Some(serde_json::from_value(json!({"input":2,"output":4}))?);
    app.models()?
        .save(config.clone(), Credential::Clear)
        .map_err(io::Error::other)?;
    let bot = app
        .assistant(
            "POST",
            "/api/gcode/assistants",
            &json!({"name":"Test","providerID":"connection","modelID":"vendor/model"}),
            |_, _| {},
        )
        .await
        .unwrap()?;
    let route = format!(
        "/api/gcode/assistants/{}/messages",
        bot["id"].as_str().unwrap()
    );
    let second = std::net::TcpListener::bind("127.0.0.1:0")?;
    for (turn, source) in [("first", &listener), ("second", &second)] {
        if turn == "second" {
            config.base_url = format!("http://{}", source.local_addr()?);
            app.models()?
                .save(config.clone(), Credential::Clear)
                .map_err(io::Error::other)?;
        }
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        app.assistant(
            "POST",
            &route,
            &json!({"messageID":turn,"parts":[{"type":"text","text":"test"}]}),
            move |_, event| {
                if let Event::Contact {
                    started: false,
                    turn,
                    ..
                } = event
                {
                    let _ = tx.send(turn);
                }
            },
        )
        .await
        .unwrap()?;
        let (socket, _) = receive(source)?;
        respond(socket, json!({"content":"done"}))?;
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(8), rx.recv())
                .await
                .unwrap()
                .as_deref(),
            Some(turn)
        );
    }
    let check = |app: &gcode_core::Application| -> io::Result<()> {
        let stats = app
            .usage_request("GET", "/api/usage/analytics?range=all")
            .unwrap()?;
        let summary = &stats["summary"];
        assert_eq!(summary["sessions"], 1);
        assert_eq!(summary["turns"], 2);
        assert_eq!(summary["totalTokens"], 30);
        assert_eq!(summary["unpricedCalls"], 1);
        assert_eq!(summary["costUsd"], 40.0 / 1_000_000.0);
        Ok(())
    };
    check(&app)?;
    drop(app);
    check(&gcode_core::Application::open(&dir.0)?)
}

#[test]
fn model_groups_keep_provider_identity_after_reopen() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let mut session = app.sessions.create(&dir.0)?;
    for (provider, input) in [("first", 30), ("second", 70)] {
        session.append(Body::Custom {
            custom_type: "gcode.usage".into(),
            data: json!({"turn":provider,"provider":provider,"model":"shared/v1",
                "usage":{"input":input,"output":1},"usd":input as f64 / 100.0}),
        })?;
    }
    drop(session);
    drop(app);
    let app = gcode_core::Application::open(&dir.0)?;
    let read = |filter: &str| {
        app.usage_request(
            "GET",
            &format!("/api/usage/analytics?range=all&groupBy=model&model=shared%2Fv1{filter}"),
        )
        .unwrap()
    };
    let all = read("")?;
    assert_eq!(all["models"].as_array().unwrap().len(), 2);
    assert_eq!(all["series"].as_array().unwrap().len(), 2);
    assert_eq!(all["summary"]["totalTokens"], 102);
    let breakdown = &all["buckets"].as_array().unwrap().last().unwrap()["breakdown"];
    for (provider, tokens) in [("first", 31), ("second", 71)] {
        let key = format!("{provider}:shared/v1");
        assert_eq!(breakdown[&key]["tokens"], tokens);
        let filtered = read(&format!("&provider={provider}"))?;
        assert_eq!(filtered["summary"]["totalTokens"], tokens);
        assert_eq!(filtered["series"].as_array().unwrap().len(), 1);
        assert_eq!(filtered["series"][0]["key"], key);
        assert!(filtered["series"][0]["label"]
            .as_str()
            .unwrap()
            .contains(provider));
    }
    Ok(())
}
