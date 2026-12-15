mod common;
use common::{receive, respond, Project};
use gcode_ai::settings::Credential;
use gcode_core::Application;
use serde_json::json;
use std::{fs, io, sync::Arc};

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn independent_generation_keeps_main_request_running_and_accounts_once() -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.models[0].metadata.pricing =
        Some(serde_json::from_value(json!({"input":2.0,"output":4.0}))?);
    app.models()?
        .save(config, Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    fs::write(
        project.0.join(".gcode/settings.json"),
        json!({
            "responseStyleEnabled": true,
            "responseStylePreset": "custom",
            "responseStyleCustomInstructions": "obsolete instructions",
            "summaryProviderID": "obsolete",
            "summaryModelID": "obsolete"
        })
        .to_string(),
    )?;
    let session = app.sessions.create(&project.0)?;
    let id = session.header().id.clone();
    let file = session.path().to_path_buf();
    drop(session);
    let prompt_marker = format!("question-{}", gcode_sessions::new_message_id()?);
    let response_marker = format!("Done-{}", gcode_sessions::new_message_id()?);
    let original = format!("{prompt_marker} Original question");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"original","text":original}),
        move |_, ev| {
            if let gcode_coding_agent::Event::Finished { error, cancelled } = ev {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (main, request) = receive(&listener)?;
    assert!(request["messages"].to_string().contains(&original));
    assert!(!request["messages"]
        .to_string()
        .contains("obsolete instructions"));
    let before = fs::read(&file)?;
    let route = format!("/api/session/{id}/generate?directory=project");
    for (path, body) in [
        (
            route.as_str(),
            json!({"prompt":format!("{prompt_marker} Side question")}),
        ),
        (
            "/api/small-model/generate",
            json!({"purpose":"commit","prompt":format!("{prompt_marker} Summarize diff"),"system":"Commit","directory":project.0,"preferredProviderID":"connection","preferredModelID":"vendor/model"}),
        ),
    ] {
        let owner = app.clone();
        let prompt = body["prompt"].as_str().unwrap().to_owned();
        let is_session = path == route;
        let path = path.to_owned();
        let task =
            tokio::spawn(
                async move { owner.generate_request("POST", &path, &body).await.unwrap() },
            );
        let (socket, request) = receive(&listener)?;
        assert!(request.get("tools").is_none());
        assert!(!request["messages"]
            .to_string()
            .contains("obsolete instructions"));
        let messages = request["messages"].to_string();
        assert!(messages.contains(&prompt));
        assert_eq!(messages.contains(&original), is_session);
        assert!(app.models().is_ok());
        respond(socket, json!({"content":response_marker}))?;
        let reply = task.await.unwrap()?;
        assert_eq!(reply["text"], response_marker);
        assert!(app.running(&id)?.is_some());
        assert_eq!(fs::read(&file)?, before);
    }
    respond(
        main,
        json!({"content":format!("{response_marker} Original answer")}),
    )?;
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while Arc::strong_count(&app) != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    drop(app);
    let restarted = Application::open(&project.0)?;
    let analytics = restarted
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    let summary = &analytics["summary"];
    assert_eq!(summary["totalTokens"], 45);
    assert_eq!(summary["sessions"], 1);
    assert_eq!(summary["turns"], 3);
    assert!((summary["costUsd"].as_f64().unwrap() - 0.00012).abs() < 1e-12);
    let log = fs::read_to_string(project.0.join(".gcode/generation-usage.jsonl"))?;
    assert!(!log.contains(&prompt_marker) && !log.contains(&response_marker));
    assert!(restarted
        .generate_request("POST", &route, &json!({"prompt":"  "}))
        .await
        .unwrap()
        .is_err());
    let mut parent = restarted.sessions.create(&project.0)?;
    parent.append(gcode_sessions::Body::Custom {
        custom_type: "gcode.usage".into(),
        data: json!({"childSessionId":id,"turn":"delegate","model":"vendor/model",
            "usage":{"input":10,"output":5},"usd":0.00004}),
    })?;
    let linked = restarted
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    assert_eq!(linked["summary"], *summary);
    drop(parent);
    drop(restarted);
    fs::rename(file, project.0.join("detached-child.backup"))?;
    let reopened = Application::open(&project.0)?;
    let fallback = reopened
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    for metric in ["totalTokens", "costUsd", "turns"] {
        assert_eq!(fallback["summary"][metric], summary[metric], "{metric}");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generation_prefers_conversation_model_over_saved_defaults() -> io::Result<()> {
    let (_project, app, listener) = Project::open()?;
    let mut connection = app.models()?.connections().next().unwrap().clone();
    let mut selected = connection.models[0].clone();
    selected.id = "vendor/selected".into();
    connection.models.push(selected);
    app.models()?
        .save(connection, Credential::Clear)
        .map_err(io::Error::other)?;
    app.settings("PUT", &json!({"defaultModel":"connection/vendor/selected"}))?;
    let route = "/api/small-model/generate";
    let task = tokio::spawn(async move {
        app.generate_request(
            "POST",
            route,
            &json!({"prompt":"Summarize","preferredProviderID":"connection","preferredModelID":"vendor/model"}),
        )
        .await
        .unwrap()
    });
    let (socket, request) = common::receive_json(&listener)?;
    assert_eq!(request["model"], "vendor/model");
    respond(socket, json!({"content":"OK"}))?;
    assert_eq!(task.await.unwrap()?["text"], "OK");
    Ok(())
}

fn sse(mut socket: std::net::TcpStream, frames: &[serde_json::Value]) -> io::Result<()> {
    use std::io::Write;
    write!(
        socket,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )?;
    for frame in frames {
        write!(socket, "data: {frame}\n\n")?;
    }
    Ok(())
}

fn generate(
    app: &Arc<Application>,
    route: &str,
) -> tokio::task::JoinHandle<io::Result<serde_json::Value>> {
    let app = app.clone();
    let route = route.to_owned();
    tokio::spawn(async move {
        app.generate_request("POST", &route, &json!({"prompt":"private prompt"}))
            .await
            .unwrap()
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retry_charges_each_http_success_once_in_the_same_turn() -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.models[0].metadata.pricing = Some(serde_json::from_value(
        json!({"input":2.0,"output":4.0,"cache_read":1.0}),
    )?);
    app.models()?
        .save(config, Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let task = generate(&app, "/api/small-model/generate");
    sse(
        receive(&listener)?.0,
        &[
            json!({"choices":[],"usage":{"prompt_tokens":20,"completion_tokens":3,"prompt_tokens_details":{"cached_tokens":5}}}),
        ],
    )?;
    respond(receive(&listener)?.0, json!({"content":"result"}))?;
    assert_eq!(task.await.unwrap()?["text"], "result");
    drop(app);
    let restarted = Application::open(&project.0)?;
    let report = restarted
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    let summary = &report["summary"];
    assert_eq!(summary["turns"], 1);
    assert_eq!(summary["inputTokens"], 25);
    assert_eq!(summary["outputTokens"], 8);
    assert_eq!(summary["cacheReadTokens"], 5);
    assert_eq!(summary["missingUsageCalls"], 0);
    assert_eq!(summary["unpricedCalls"], 0);
    assert!((summary["costUsd"].as_f64().unwrap() - 0.000087).abs() < 1e-12);
    let log = fs::read_to_string(project.0.join(".gcode/generation-usage.jsonl"))?;
    assert_eq!(log.lines().count(), 2);
    assert!(!log.contains("private prompt"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_generation_keeps_reported_cache_and_distinguishes_unmetered_responses(
) -> io::Result<()> {
    use std::io::Write;
    let (project, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.protocol = gcode_ai::Protocol::Anthropic;
    app.models()?
        .save(config, Credential::Clear)
        .map_err(io::Error::other)?;
    let session = app.sessions.create(&project.0)?;
    let route = format!("/api/session/{}/generate", session.header().id);
    drop(session);
    let app = Arc::new(app);
    let rejected = generate(&app, &route);
    write!(
        receive(&listener)?.0,
        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )?;
    assert!(rejected.await.unwrap().is_err());
    assert!(!project.0.join(".gcode/generation-usage.jsonl").exists());
    let partial = generate(&app, &route);
    sse(
        receive(&listener)?.0,
        &[
            json!({"type":"message_start","message":{"usage":{"input_tokens":11,"output_tokens":1,"cache_read_input_tokens":9,"cache_creation_input_tokens":3}}}),
            json!({"type":"error","error":{"message":"interrupted"}}),
        ],
    )?;
    assert!(partial.await.unwrap().is_err());
    let unmetered = generate(&app, &route);
    sse(receive(&listener)?.0, &[json!({"type":"error"})])?;
    assert!(unmetered.await.unwrap().is_err());
    drop(app);
    let report = Application::open(&project.0)?
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    let summary = &report["summary"];
    assert_eq!(summary["turns"], 2);
    assert_eq!(summary["sessions"], 1);
    assert_eq!(summary["inputTokens"], 11);
    assert_eq!(summary["outputTokens"], 0);
    assert_eq!(summary["cacheReadTokens"], 9);
    assert_eq!(summary["cacheWriteTokens"], 3);
    assert_eq!(summary["totalTokens"], 23);
    assert_eq!(summary["missingUsageCalls"], 2);
    assert_eq!(summary["unpricedCalls"], 2);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_retry_saves_only_the_previous_accepted_request() -> io::Result<()> {
    let (project, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let task = generate(&app, "/api/small-model/generate");
    sse(
        receive(&listener)?.0,
        &[json!({"choices":[],"usage":{"prompt_tokens":13,"completion_tokens":2}})],
    )?;
    let (pending, _) = receive(&listener)?;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    drop(pending);
    drop(app);
    let report = Application::open(&project.0)?
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    let summary = &report["summary"];
    assert_eq!(summary["turns"], 1);
    assert_eq!(summary["totalTokens"], 15);
    assert_eq!(summary["missingUsageCalls"], 0);
    assert_eq!(summary["unpricedCalls"], 1);
    Ok(())
}
