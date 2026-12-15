mod common;

use common::{receive, respond, Project};
use gcode_ai::settings::Credential;
use gcode_coding_agent::Event;
use gcode_core::Application;
use gcode_sessions::Body;
use serde_json::{json, Value};
use std::{io, sync::Arc, time::Duration};

fn tool(name: &str, arguments: Value) -> Value {
    json!({"tool_calls":[{"index":0,"id":format!("{name}-1"),"type":"function","function":{
        "name":name,"arguments":arguments.to_string()
    }}]})
}

fn check(app: &Application, sessions: usize) -> io::Result<()> {
    let usage = app
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    let summary = &usage["summary"];
    assert_eq!(summary["sessions"], sessions);
    assert_eq!(summary["totalTokens"], 60);
    assert_eq!(summary["unpricedCalls"], 0);
    assert!((summary["costUsd"].as_f64().unwrap() - 0.00016).abs() < 1e-12);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleted_child_mirrors_fill_only_missing_requests_after_clone_and_partial_fork(
) -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut config = app.models()?.connections().next().unwrap().clone();
    config.models[0].metadata.pricing =
        Some(serde_json::from_value(json!({"input":2.0,"output":4.0}))?);
    app.models()?
        .save(config, Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let parent = app.sessions.create(&dir.0)?.header().id.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{parent}/prompt"),
        &json!({"id":"usage-test","text":"delegate"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    for delta in [
        tool(
            "subagent",
            json!({"tasks":[{"agent":"worker","prompt":"list directory"}]}),
        ),
        tool("ls", json!({"path":"."})),
        json!({"content":"done"}),
        json!({"content":"complete"}),
    ] {
        let (socket, _) = receive(&listener)?;
        respond(socket, delta)?;
    }
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    let ledger = app.sessions.charges()?;
    let child = ledger.iter().find(|row| row.id != parent).unwrap();
    let mirrors = ledger
        .iter()
        .find(|row| row.id == parent)
        .unwrap()
        .charges
        .iter()
        .filter(|c| c.child.as_ref() == Some(&child.id))
        .collect::<Vec<_>>();
    assert_eq!(child.charges.len(), 2);
    assert_eq!(mirrors.len(), 2);
    assert_ne!(child.charges[0].id, child.charges[1].id);
    for (mirror, original) in mirrors.iter().zip(&child.charges) {
        assert_eq!(mirror.id, original.id);
    }
    let session = app.sessions.resume(&child.id)?;
    let boundary = session
        .entries()
        .iter()
        .find(|entry| matches!(&entry.body,Body::Message{message} if message["role"]=="toolResult"))
        .unwrap();
    let copy = |op: &str, body: Value| {
        app.sessions
            .route("POST", &format!("/api/session/{}/{op}", child.id), &body)
            .unwrap()
    };
    let cloned = copy("clone", json!({}))?;
    let forked = copy("fork", json!({"entryID":boundary.id,"position":"at"}))?;
    let clone_id = cloned["id"].as_str().unwrap();
    let fork_id = forked["id"].as_str().unwrap();
    let copied = app.sessions.charges()?;
    assert_eq!(
        copied
            .iter()
            .find(|row| row.id == fork_id)
            .unwrap()
            .charges
            .len(),
        1
    );
    assert_eq!(
        copied
            .iter()
            .find(|row| row.id == clone_id)
            .unwrap()
            .charges
            .len(),
        2
    );
    check(&app, 2)?;
    drop(session);
    app.delete_session(&child.id, &dir.0, false, |_, _| {})?;
    drop(app);
    let app = Application::open(&dir.0)?;
    let stats = app
        .usage_request("GET", "/api/usage/analytics?range=all")
        .unwrap()?;
    assert_eq!(stats["summary"]["totalTokens"], 60);
    app.delete_session(clone_id, &dir.0, false, |_, _| {})?;
    drop(app);
    let app = Application::open(&dir.0)?;
    check(&app, 2)?;
    app.delete_session(fork_id, &dir.0, false, |_, _| {})?;
    drop(app);
    check(&Application::open(&dir.0)?, 1)
}
