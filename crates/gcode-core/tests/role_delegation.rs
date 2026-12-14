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
async fn primary_and_child_roles_are_enforced_on_real_model_requests() -> io::Result<()> {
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
        (
            "leader",
            json!({"mode":"primary","system":"parent-only-instructions"}),
        ),
        (
            "inspector",
            json!({"mode":"subagent","system":"inspect-child","description":"Inspect project","model":"reviewer/vendor/model#high","steps":1}),
        ),
        ("both", json!({"mode":"all","system":"both-instructions"})),
        (
            "private-role",
            json!({"mode":"subagent","hidden":true,"system":"private-instructions","model":"reviewer/vendor/model#high"}),
        ),
        ("retired", json!({"mode":"subagent","disabled":true})),
    ] {
        app.role_request(
            "POST",
            &format!("/api/config/agents/{name}"),
            &json!({"scope":"user","native":config}),
        )
        .unwrap()?;
    }
    for fields in [json!({"disabled":true}), json!({"mode":"subagent"})] {
        assert!(app
            .role_request(
                "PATCH",
                "/api/config/agents/build",
                &json!({"scope":"user","native":fields})
            )
            .unwrap()
            .is_err());
    }
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    for action in ["agent", "prompt"] {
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
        &json!({"id":"start","agent":"leader","text":"delegate"}),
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
    assert!(req["messages"]
        .to_string()
        .contains("parent-only-instructions"));
    respond(
        stream,
        delegate(
            "bad1",
            json!([{"prompt":"skip","agent":"both"},{"prompt":"bad","agent":"leader"}]),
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
    assert!(req["messages"].to_string().contains("private-instructions"));
    assert!(req.get("reasoning_effort").is_none());
    assert!(!req["tools"].to_string().contains("subagent"));
    respond(stream, json!({"content":"checked"}))?;
    let (stream, _) = receive(&parent)?;
    respond(
        stream,
        delegate("ok3", json!([{"prompt":"both","agent":"both"}])),
    )?;
    let (stream, req) = receive(&parent)?;
    assert!(req["messages"].to_string().contains("both-instructions"));
    respond(stream, json!({"content":"both checked"}))?;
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
        &json!({"id":"last","agent":"both","text":"use both"}),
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
    assert!(system.contains("both-instructions") && !system.contains("parent-only-instructions"));
    respond(stream, json!({"content":"done"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    assert_eq!(app.sessions.snapshot(&id)?.agent(), "both");
    Ok(())
}
