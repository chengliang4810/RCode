mod common;

use common::{receive, respond, Project};
use gcode_ai::settings::Credential;
use gcode_coding_agent::Event;
use serde_json::{json, Value};
use std::{io, net::TcpListener, sync::Arc, time::Duration};

fn delegate(id: &str, tasks: Value) -> Value {
    json!({"tool_calls":[{"index":0,"id":id,"type":"function","function":{
        "name":"subagent","arguments":json!({"tasks":tasks}).to_string()
    }}]})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_delegated_tasks_apply_roles_on_real_model_requests() -> io::Result<()> {
    let (dir, app, parent) = Project::open()?;
    let child = TcpListener::bind("127.0.0.1:0")?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.id = "reviewer".into();
    provider.base_url = format!("http://{}", child.local_addr()?);
    provider.models[0].metadata.reasoning_levels = vec!["high".into()];
    app.models()?
        .save(provider, Credential::Clear)
        .map_err(io::Error::other)?;
    for (name, config) in [
        ("leader", json!({"prompt":"parent-only-instructions"})),
        (
            "inspector",
            json!({"prompt":"inspect-child","description":"Inspect project","model":"reviewer/vendor/model#high","steps":1}),
        ),
        (
            "both",
            json!({"prompt":"both-instructions","model":"reviewer/vendor/model#high"}),
        ),
    ] {
        app.role_request(
            "POST",
            &format!("/api/config/agents/{name}"),
            &json!({"scope":"user","native":config}),
        )
        .unwrap()?;
    }
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    for action in ["command", "prompt"] {
        assert!(app
            .prompt(
                "POST",
                &format!("/api/session/{id}/{action}"),
                &json!({"id":"bad","agent":"inspector","text":"test"}),
                |_, _| {}
            )
            .await
            .unwrap()
            .is_err());
    }
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"start","text":"delegate"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (stream, req) = receive(&parent)?;
    let tools = req["tools"].to_string();
    assert!(
        tools.contains("inspector") && tools.contains("Inspect project") && tools.contains("both")
    );
    assert!(!tools.contains("private-role") && !tools.contains("retired"));
    assert!(!req["messages"]
        .to_string()
        .contains("parent-only-instructions"));
    assert!(tools.contains("leader"));
    respond(
        stream,
        delegate(
            "bad1",
            json!([{"prompt":"skip","agent":"both"},{"prompt":"bad","agent":"unknown"}]),
        ),
    )?;
    let (stream, req) = receive(&parent)?;
    assert!(req["messages"].to_string().contains("No tasks started"));
    respond(
        stream,
        delegate("bad2", json!([{"prompt":"bad","agent":"retired"}])),
    )?;
    let (stream, req) = receive(&parent)?;
    assert!(req["messages"]
        .to_string()
        .contains("Unavailable subagent retired"));
    respond(
        stream,
        delegate("ok1", json!([{"prompt":"inspect","agent":"inspector"}])),
    )?;
    let (stream, req) = receive(&child)?;
    assert_eq!(req["reasoning_effort"], "high");
    assert!(req["messages"].to_string().contains("inspect-child"));
    assert!(!req["messages"]
        .to_string()
        .contains("parent-only-instructions"));
    assert!(req["messages"].to_string().contains("final step allowed"));
    respond(stream, json!({"content":"inspected"}))?;
    let (stream, req) = receive(&parent)?;
    assert!(req["messages"].to_string().contains("inspected"));
    respond(
        stream,
        delegate(
            "ok2",
            json!([{"prompt":"private","agent":"private-role","model":"vendor/model","provider":"connection","effort":"off"}]),
        ),
    )?;
    let (stream, req) = receive(&parent)?;
    assert!(req["messages"]
        .to_string()
        .contains("Unavailable subagent private-role"));
    assert!(!req["messages"].to_string().contains("private-instructions"));
    respond(
        stream,
        delegate(
            "override",
            json!([{"prompt":"override","agent":"both","model":"vendor/model","provider":"connection","effort":"off"}]),
        ),
    )?;
    let (stream, req) = receive(&parent)?;
    assert!(req["messages"].to_string().contains("both-instructions"));
    assert!(req.get("reasoning_effort").is_none());
    assert!(!req["tools"].to_string().contains("subagent"));
    respond(stream, json!({"content":"checked"}))?;
    let (stream, _) = receive(&parent)?;
    respond(
        stream,
        delegate("ok3", json!([{"prompt":"both","agent":"both"}])),
    )?;
    let (stream, req) = receive(&child)?;
    assert!(req["messages"].to_string().contains("both-instructions"));
    assert_eq!(req["reasoning_effort"], "high");
    respond(stream, json!({"content":"both checked"}))?;
    let (stream, _) = receive(&parent)?;
    respond(
        stream,
        delegate("leader", json!([{"prompt":"lead","agent":"leader"}])),
    )?;
    let (stream, req) = receive(&parent)?;
    assert!(req["messages"]
        .to_string()
        .contains("parent-only-instructions"));
    respond(stream, json!({"content":"checked"}))?;
    let (stream, _) = receive(&parent)?;
    respond(stream, json!({"content":"complete"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"last","text":"continue"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (stream, req) = receive(&parent)?;
    let system = req["messages"][0]["content"].as_str().unwrap();
    assert!(!system.contains("both-instructions") && !system.contains("parent-only-instructions"));
    respond(stream, json!({"content":"done"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    assert_eq!(app.sessions.snapshot(&id)?.agent(), "");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn builtin_tools_are_enforced_at_dispatch_and_worker_cannot_recurse() -> io::Result<()> {
    let (dir, app, endpoint) = Project::open()?;
    app.role_request(
        "POST",
        "/api/config/agents/planner",
        &json!({"scope":"user","native":{"model":"connection/vendor/model"}}),
    )
    .unwrap()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (children, mut started) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"start","text":"delegate"}),
        move |_, event| match event {
            Event::Child {
                state: gcode_agent::delegation::State::Running,
                session_id: Some(child),
                ..
            } => {
                let _ = children.send(child);
            }
            Event::Finished { error, cancelled } => {
                let _ = tx.send((error, cancelled));
            }
            _ => {}
        },
    )
    .await
    .unwrap()?;
    let file = dir.0.join("result.txt");
    for role in ["planner", "scout", "reviewer", "worker"] {
        let (stream, parent) = receive(&endpoint)?;
        assert!(parent["tools"].to_string().contains(role));
        respond(
            stream,
            delegate(role, json!([{"prompt":"check","agent":role}])),
        )?;
        let (stream, child) = receive(&endpoint)?;
        let mut names: Vec<_> = child["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap())
            .collect();
        names.sort_unstable();
        match role {
            "planner" => assert_eq!(names, ["find", "grep", "ls", "read"]),
            "worker" => {
                for name in ["bash", "edit", "read", "write"] {
                    assert!(names.contains(&name));
                }
                assert!(!names.contains(&"subagent"));
            }
            _ => assert_eq!(names, ["bash", "find", "grep", "ls", "read"]),
        }
        let system = child["messages"][0]["content"].as_str().unwrap();
        assert_eq!(system.contains("- write:"), role == "worker");
        assert_eq!(system.contains("- bash:"), role != "planner");
        let args = json!({"path":"result.txt","content":role});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"write1","type":"function","function":{
                "name":"write","arguments":args.to_string()
            }}]}),
        )?;
        let (stream, child) = receive(&endpoint)?;
        let result = child["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(result["tool_call_id"], "write1");
        if role == "worker" {
            assert_eq!(std::fs::read_to_string(&file)?, "worker");
            respond(
                stream,
                delegate("recursive", json!([{"prompt":"nested","agent":"worker"}])),
            )?;
            let (stream, child) = receive(&endpoint)?;
            assert!(child["messages"]
                .to_string()
                .contains("Recursive delegation is disabled"));
            respond(stream, json!({"content":"done"}))?;
        } else {
            assert!(result.to_string().contains("Tool was not executed"));
            assert!(!file.exists());
            respond(stream, json!({"content":"done"}))?;
        }
    }
    let (stream, _) = receive(&endpoint)?;
    respond(stream, json!({"content":"complete"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    for role in ["planner", "scout", "reviewer", "worker"] {
        let child = started.try_recv().unwrap();
        assert_eq!(app.sessions.snapshot(&child)?.agent(), role);
    }
    assert!(started.try_recv().is_err());
    assert_eq!(app.sessions.snapshot(&id)?.agent(), "");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn child_effort_follows_the_resolved_provider_and_rejects_invalid_batches() -> io::Result<()>
{
    let (dir, app, parent) = Project::open()?;
    let child = TcpListener::bind("127.0.0.1:0")?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.models[0].metadata.reasoning_levels = vec!["minimal".into(), "high".into()];
    app.models()?
        .save(config.clone(), Credential::Clear)
        .map_err(io::Error::other)?;
    config.id = "reviewer".into();
    config.base_url = format!("http://{}", child.local_addr()?);
    config.models[0].metadata.reasoning_levels = vec!["high".into()];
    let mut compatible = config.models[0].clone();
    compatible.id = "compatible".into();
    compatible.metadata.reasoning_levels.push("minimal".into());
    let mut unknown = compatible.clone();
    unknown.id = "unknown".into();
    unknown.metadata.reasoning_levels.clear();
    config.models.push(compatible);
    config.models.push(unknown);
    app.models()?
        .save(config.clone(), Credential::Clear)
        .map_err(io::Error::other)?;
    config.id = "budget".into();
    config.protocol = gcode_ai::Protocol::Anthropic;
    config.models.truncate(1);
    config.models[0].id = "claude-sonnet-4-5".into();
    config.models[0].metadata.context_window = 1024;
    app.models()?
        .save(config, Credential::Clear)
        .map_err(io::Error::other)?;
    app.role_request(
        "POST", "/api/config/agents/review",
        &json!({"scope":"user","native":{"model":"reviewer/vendor/model#high","prompt":"review-role"}}),
    ).unwrap()?;
    let mut session = app.sessions.create(&dir.0)?;
    session.append(gcode_sessions::Body::ModelChange {
        provider: "connection".into(),
        model_id: "vendor/model".into(),
    })?;
    session.append(gcode_sessions::Body::ThinkingLevelChange {
        thinking_level: "minimal".into(),
    })?;
    let id = session.header().id.clone();
    drop(session);
    let app = Arc::new(app);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"start","text":"delegate"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (stream, req) = receive(&parent)?;
    assert_eq!(req["reasoning_effort"], "minimal");
    respond(
        stream,
        delegate(
            "bad",
            json!([
                {"prompt":"first"},
                {"prompt":"invalid","provider":"reviewer","effort":"minimal"}
            ]),
        ),
    )?;
    let (stream, req) = receive(&parent)?;
    let messages = req["messages"].to_string();
    assert!(
        messages.contains("Unsupported reasoning effort minimal")
            && messages.contains("No tasks started")
    );
    assert_eq!(app.sessions.list(None, false, "", 0, 100)?.total, 1);
    respond(
        stream,
        delegate(
            "budget",
            json!([
                {"prompt":"invalid","model":"claude-sonnet-4-5","effort":"high"}
            ]),
        ),
    )?;
    let (stream, req) = receive(&parent)?;
    assert!(req["messages"]
        .to_string()
        .contains("Unsupported reasoning effort high for subagent model budget/claude-sonnet-4-5"));
    assert_eq!(app.sessions.list(None, false, "", 0, 100)?.total, 1);
    let mut next = stream;
    for (name, task, endpoint, model, effort) in [
        (
            "unknown-default",
            json!({"prompt":"inspect","model":"unknown"}),
            &child,
            "unknown",
            None,
        ),
        (
            "unknown-explicit",
            json!({"prompt":"inspect","model":"unknown","effort":"high"}),
            &child,
            "unknown",
            Some("high"),
        ),
        (
            "incompatible",
            json!({"prompt":"inspect","provider":"reviewer"}),
            &child,
            "vendor/model",
            None,
        ),
        (
            "compatible",
            json!({"prompt":"inspect","model":"compatible"}),
            &child,
            "compatible",
            Some("minimal"),
        ),
        (
            "role",
            json!({"prompt":"inspect","agent":"review","provider":"reviewer","model":"vendor/model"}),
            &child,
            "vendor/model",
            Some("high"),
        ),
        (
            "override",
            json!({"prompt":"inspect","agent":"review","provider":"connection"}),
            &parent,
            "vendor/model",
            Some("minimal"),
        ),
        (
            "disabled",
            json!({"prompt":"inspect","agent":"review","effort":"off"}),
            &child,
            "vendor/model",
            None,
        ),
    ] {
        respond(next, delegate(name, json!([task])))?;
        let (stream, req) = common::receive_json(endpoint)?;
        assert_eq!(req["model"], model);
        assert_eq!(
            req.get("reasoning_effort").and_then(Value::as_str),
            effort,
            "{name}"
        );
        assert!(!req["tools"].to_string().contains("subagent"));
        respond(stream, json!({"content":"reviewed"}))?;
        let (stream, req) = receive(&parent)?;
        assert_eq!(req["reasoning_effort"], "minimal");
        next = stream;
    }
    respond(next, json!({"content":"done"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    Ok(())
}
