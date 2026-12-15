mod common;
use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use gcode_sessions::projection::messages;
use serde_json::{json, Value};
use std::{io, sync::Arc, time::Duration};

fn last(request: &Value) -> &str {
    let content = &request["messages"].as_array().unwrap().last().unwrap()["content"];
    content
        .as_str()
        .or_else(|| content[0]["text"].as_str())
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selected_roles_survive_command_skill_queue_and_reopen() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let sid = app.sessions.create(&dir.0)?.header().id.clone();
    let route = format!("/api/session/{sid}");
    app.role_request(
        "POST",
        "/api/config/agents/critic",
        &json!({"scope":"user","native":{"prompt":"PRIVATE_CHILD_INSTRUCTIONS"}}),
    )
    .unwrap()?;
    for (path, body) in [
        (
            "skills/inspect",
            json!({"scope":"user","description":"inspect","instructions":"Read carefully."}),
        ),
        (
            "commands/review",
            json!({"scope":"user","template":"Review $1"}),
        ),
    ] {
        app.skill_request("POST", &format!("/api/config/{path}"), &body)
            .unwrap()?;
    }
    let (send, mut recv) = tokio::sync::mpsc::unbounded_channel();
    let command = json!({
        "id":"first","name":"review","text":"@critic","skills":[{"id":"inspect"}],
        "agents":[{"name":"critic"},{"name":"scout"},{"name":"critic"}]
    });
    app.prompt(
        "POST",
        &format!("{route}/command"),
        &command,
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = send.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, request) = receive(&listener)?;
    let user = last(&request);
    assert_eq!(user.matches(r#"["critic","scout"]"#).count(), 1);
    assert!(user.contains("Read carefully.") && user.contains("Review @critic"));
    assert!(!user.contains("PRIVATE_CHILD_INSTRUCTIONS"));
    let queued = json!({
        "id":"next","text":"@worker check","agents":[{"name":"worker"}],"delivery":"queue"
    });
    app.prompt("POST", &format!("{route}/prompt"), &queued, |_, _| {})
        .await
        .unwrap()?;
    respond(socket, json!({"content":"first done"}))?;
    let (socket, request) = receive(&listener)?;
    let user = last(&request);
    assert!(user.contains(r#"["worker"]"#) && user.ends_with("@worker check"));
    respond(socket, json!({"content":"next done"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), recv.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    let session = app.sessions.resume(&sid)?;
    let rows = messages(&session)?;
    let names = |row: &Value| {
        row["parts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|part| part["type"] == "agent")
            .map(|part| part["name"].clone())
            .collect::<Vec<_>>()
    };
    let users: Vec<_> = rows
        .iter()
        .filter(|row| row["info"]["role"] == "user")
        .collect();
    assert_eq!(users.len(), 2);
    assert_eq!(names(users[0]), vec![json!("critic"), json!("scout")]);
    assert_eq!(names(users[1]), vec![json!("worker")]);
    assert_eq!(users[1]["parts"][0]["text"], "@worker check");
    assert!(!serde_json::to_string(&rows)?.contains("Referenced subagent names"));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleted_references_fail_before_prompt_or_goal_but_plain_text_is_unchanged(
) -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let sid = app.sessions.create(&dir.0)?.header().id.clone();
    let path = "/api/config/agents/removed";
    app.role_request(
        "POST",
        path,
        &json!({"scope":"user","native":{"prompt":"test"}}),
    )
    .unwrap()?;
    app.role_request("DELETE", path, &json!({"scope":"user"}))
        .unwrap()?;
    let before = app.sessions.snapshot(&sid)?.entries().len();
    for (action, body) in [
        (
            "prompt",
            json!({"id":"gone","text":"@removed","agents":[{"name":"removed"}]}),
        ),
        (
            "command",
            json!({"name":"goal","text":"@removed check","agents":[{"name":"removed"}]}),
        ),
        (
            "prompt",
            json!({"id":"bad","text":"@worker","agents":[{"name":" worker"}]}),
        ),
    ] {
        let err = app
            .prompt(
                "POST",
                &format!("/api/session/{sid}/{action}"),
                &body,
                |_, _| {},
            )
            .await
            .unwrap()
            .unwrap_err();
        assert!(matches!(
            err.kind(),
            io::ErrorKind::InvalidInput | io::ErrorKind::NotFound
        ));
        assert_eq!(app.sessions.snapshot(&sid)?.entries().len(), before);
    }
    let (send, mut recv) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{sid}/prompt"),
        &json!({"id":"ordinary","text":"@removed and @scout"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = send.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, request) = receive(&listener)?;
    assert_eq!(last(&request), "@removed and @scout");
    respond(socket, json!({"content":"done"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), recv.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    let rows = messages(&app.sessions.resume(&sid)?)?;
    assert_eq!(rows[0]["parts"].as_array().unwrap().len(), 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn goal_keeps_the_role_reference_without_starting_a_child() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.models[0].tools = Some(false);
    app.models()?
        .save(provider, gcode_ai::settings::Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let sid = app.sessions.create(&dir.0)?.header().id.clone();
    let (send, mut recv) = tokio::sync::mpsc::unbounded_channel();
    let body = json!({"name":"goal","text":"@planner inspect","agents":[{"name":"planner"}]});
    app.prompt(
        "POST",
        &format!("/api/session/{sid}/command"),
        &body,
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = send.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, request) = receive(&listener)?;
    assert!(last(&request).contains(r#"["planner"]"#));
    assert!(request.get("tools").is_none());
    respond(socket, json!({"content":"No inspection possible."}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), recv.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    let rows = messages(&app.sessions.resume(&sid)?)?;
    let user = rows.iter().find(|r| r["info"]["role"] == "user").unwrap();
    assert_eq!(user["parts"][0]["text"], "@planner inspect");
    assert_eq!(user["parts"][1]["name"], "planner");
    Ok(())
}
