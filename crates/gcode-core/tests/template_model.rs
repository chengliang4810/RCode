mod common;

use common::{receive, respond, Project};
use gcode_ai::settings::Credential;
use gcode_coding_agent::Event;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{io, net::TcpListener, sync::Arc, time::Duration};

#[tokio::test]
#[ignore = "requires an isolated local model with tool support"]
async fn live_local_delegation() -> Result<(), Box<dyn std::error::Error>> {
    use gcode_ai::{Message, Protocol};
    use gcode_core::Submission;
    use std::{collections::BTreeSet, env, fs};

    let url = url::Url::parse(&env::var("GCODE_TEST_URL")?)?;
    assert!(matches!(url.host_str(), Some("127.0.0.1" | "[::1]")));
    let (dir, app, _listener) = Project::open()?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.base_url = url.to_string();
    provider.protocol = match env::var("GCODE_TEST_PROTOCOL")?.as_str() {
        "openai-chat" | "openai-completions" => Protocol::Chat,
        "openai-responses" => Protocol::Responses,
        "anthropic-messages" => Protocol::Anthropic,
        _ => return Err("unknown protocol".into()),
    };
    let model = env::var("GCODE_TEST_MODEL")?;
    provider.models[0].id = model.clone();
    app.models()?
        .save(provider, Credential::Clear)
        .map_err(io::Error::other)?;
    let project = dir.0.join("Project");
    fs::create_dir(&project)?;
    fs::write(project.join("a.txt"), "apricot")?;
    fs::write(project.join("b.txt"), "walnut")?;
    let session = app.sessions.create(&project)?;
    let id = session.header().id.clone();
    let submission = Submission {
        session, connection:"connection".into(), model:model.clone(), effort:None,
        input:Message::User {
            text:"Use subagent once with two tasks: read a.txt and report its value, read b.txt and report its value. Children must use only read. Reply DONE with both values.".into(),
            images:vec![],
        },
        delivery:gcode_agent::Delivery::Steer,
    };
    let reply =
        tokio::time::timeout(Duration::from_secs(180), app.submit(submission, |_| {})).await??;
    let ledger = app
        .sessions
        .charges()?
        .into_iter()
        .find(|l| l.id == id)
        .unwrap();
    let children = ledger
        .charges
        .iter()
        .filter_map(|c| c.child.as_deref())
        .collect::<BTreeSet<_>>();
    assert_eq!(children.len(), 2);
    assert!(ledger
        .charges
        .iter()
        .all(|c| c.model == model && c.provider == "connection"));
    let mut paths = BTreeSet::new();
    for (sid, tool) in
        std::iter::once((id.as_str(), "subagent")).chain(children.iter().map(|sid| (*sid, "read")))
    {
        let session = app.sessions.snapshot(sid)?;
        let messages = gcode_sessions::history::history(&session)?;
        let calls = messages
            .iter()
            .filter_map(|m| match m {
                Message::Assistant(reply) => Some(&reply.calls),
                _ => None,
            })
            .flatten()
            .collect::<Vec<_>>();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, tool);
        if tool == "read" {
            let path = calls[0].arguments["path"].as_str().unwrap();
            paths.insert(project.join(path).canonicalize()?);
        }
        assert!(messages.iter().any(|m| matches!(
            m,
            Message::ToolResult {
                is_error: false,
                ..
            }
        )));
    }
    assert_eq!(
        paths,
        BTreeSet::from([
            project.join("a.txt").canonicalize()?,
            project.join("b.txt").canonicalize()?,
        ])
    );
    let reply = reply.to_ascii_lowercase();
    assert!(["done", "apricot", "walnut"]
        .iter()
        .all(|v| reply.contains(v)));
    Ok(())
}

fn delegation_fields(request: &Value) -> &Value {
    let tool = request["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["function"]["name"] == "subagent")
        .unwrap();
    &tool["function"]["parameters"]["properties"]["tasks"]["items"]["properties"]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn delegation_exposes_only_available_overrides() -> io::Result<()> {
    let (dir, app, endpoint) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let first = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"first","text":"one"}),
        &endpoint,
    )
    .await?;
    let fields = delegation_fields(&first);
    assert!(fields.get("prompt").is_some() && fields.get("effort").is_some());
    assert!(fields.get("model").is_none() && fields.get("provider").is_none());
    let mut connection = app.models()?.connections().next().unwrap().clone();
    let mut alternate = connection.models[0].clone();
    alternate.id = "alternate".into();
    connection.models.push(alternate);
    app.models()?
        .save(connection, Credential::Clear)
        .map_err(io::Error::other)?;
    let second = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"next","text":"two"}),
        &endpoint,
    )
    .await?;
    let fields = delegation_fields(&second);
    assert!(fields.get("model").is_some() && fields.get("provider").is_none());
    Ok(())
}

async fn turn(
    app: &Arc<Application>,
    session: &str,
    action: &str,
    payload: Value,
    endpoint: &TcpListener,
) -> io::Result<Value> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{session}/{action}"),
        &payload,
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, request) = receive(endpoint)?;
    respond(socket, json!({"content":"Done"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    Ok(request)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_build_requires_explicit_selection_and_can_reset_after_restart() -> io::Result<()> {
    let (dir, app, endpoint) = Project::open()?;
    app.role_request(
        "POST",
        "/api/config/agents/build",
        &json!({"scope":"user","native":{"system":"Custom XR72","steps":1}}),
    )
    .unwrap()?;
    let mut app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let path = format!("/api/session/{id}");
    for (step, expected) in [(0, false), (1, true), (2, true), (3, false), (4, false)] {
        if step == 2 || step == 4 {
            drop(app);
            app = Arc::new(Application::open(&dir.0)?);
        }
        if step == 1 || step == 3 {
            let name = if expected { "build" } else { "" };
            let route = format!("{path}/agent");
            let body = json!({"agent":name});
            assert!(app.prompt("POST", &route, &body, |_, _| {}).await.is_none());
            assert_eq!(
                app.sessions.route("POST", &route, &body).unwrap()?["agent"],
                name
            );
        }
        let selected = if expected { "build" } else { "" };
        assert_eq!(
            app.sessions.route("GET", &path, &Value::Null).unwrap()?["agent"],
            selected
        );
        let request = turn(
            &app,
            &id,
            "prompt",
            json!({"id":format!("role_{step}"),"text":"hello"}),
            &endpoint,
        )
        .await?;
        assert_eq!(
            request["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("Custom XR72"),
            expected
        );
        assert_eq!(request.get("tools").is_none(), expected);
        let index = app
            .sessions
            .route("GET", "/api/gcode/session-index", &Value::Null)
            .unwrap()?;
        assert_eq!(index["directories"][0]["sessions"][0]["agent"], selected);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleted_build_cannot_dispatch_from_history_or_an_explicit_request() -> io::Result<()> {
    let (dir, app, endpoint) = Project::open()?;
    let route = "/api/config/agents/build";
    app.role_request(
        "POST",
        route,
        &json!({"scope":"user","native":{"system":"XR77"}}),
    )
    .unwrap()?;
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    app.sessions.resume(&id)?.set_agent("build")?;
    app.role_request("DELETE", route, &json!({"scope":"user"}))
        .unwrap()?;
    drop(app);
    let app = Arc::new(Application::open(&dir.0)?);
    let path = format!("/api/session/{id}/prompt");
    for payload in [
        json!({"id":"history","text":"hello"}),
        json!({"id":"explicit","text":"hello","agent":"build"}),
    ] {
        let error = app
            .prompt("POST", &path, &payload, |_, _| {})
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(app.sessions.snapshot(&id)?.selected_agent(), "build");
    }
    endpoint.set_nonblocking(true)?;
    assert_eq!(
        endpoint.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    let request = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"reset","text":"hello","agent":""}),
        &endpoint,
    )
    .await?;
    assert!(!request["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("XR77"));
    assert_eq!(app.sessions.snapshot(&id)?.selected_agent(), "");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn role_prompt_and_model_persist_without_overwriting_session_model() -> io::Result<()> {
    let (dir, app, default) = Project::open()?;
    std::fs::write(dir.0.join("AGENTS.md"), "Project invariant XR18")?;
    let selected = TcpListener::bind("127.0.0.1:0")?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.id = "reviewer".into();
    provider.base_url = format!("http://{}", selected.local_addr()?);
    provider.models[0].metadata.reasoning_levels = vec!["high".into()];
    app.models()?
        .save(provider, Credential::Clear)
        .map_err(io::Error::other)?;
    app.role_request("POST", "/api/config/agents/review", &json!({
        "scope":"user","native":{"model":"reviewer/vendor/model#high","system":"Review invariant XR17","steps":1}
    })).unwrap()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    for path in [
        "/api/session".to_owned(),
        format!("/api/session/{id}/agent"),
    ] {
        let mut body = json!({"location":{"directory":dir.0},"agent":"missing"});
        let error = app
            .prompt("POST", &path, &body, |_, _| {})
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        body["agent"] = "review".into();
        assert!(app.prompt("POST", &path, &body, |_, _| {}).await.is_none());
    }
    let first = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"role-first","agent":"review","text":"start"}),
        &selected,
    )
    .await?;
    assert_eq!(first["reasoning_effort"], "high");
    assert!(first.get("tools").is_none());
    let system = first["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("<tools>\n(none)\n</tools>"));
    assert!(!system.contains("subagent"));
    assert!(!system.contains("Use edit"));
    let mut sections = system;
    for marker in [
        "Review invariant XR17",
        "Project invariant XR18",
        "<model>\nYou are powered by the model vendor/model (provider: reviewer).\n</model>",
        "<cwd>",
        "Answer directly without tool calls.",
    ] {
        sections = sections.split_once(marker).unwrap().1;
    }
    drop(app);
    let app = Arc::new(Application::open(&dir.0)?);
    assert_eq!(app.sessions.snapshot(&id)?.agent(), "review");
    let next = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"role-next","text":"continue"}),
        &selected,
    )
    .await?;
    assert_eq!(next["reasoning_effort"], "high");
    assert!(next.get("tools").is_none());
    assert_eq!(
        next["messages"][0]["content"]
            .to_string()
            .matches("XR17")
            .count(),
        1
    );
    let last = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"role-reset","agent":"","text":"reset"}),
        &default,
    )
    .await?;
    assert!(last.get("reasoning_effort").is_none());
    assert!(!last["tools"].as_array().unwrap().is_empty());
    assert!(!last["messages"][0]["content"].to_string().contains("XR17"));
    assert_eq!(app.sessions.snapshot(&id)?.agent(), "build");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn command_routes_scoped_model_and_effort_for_one_turn() -> io::Result<()> {
    let (dir, app, default) = Project::open()?;
    let selected = TcpListener::bind("127.0.0.1:0")?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.id = "reviewer".into();
    provider.base_url = format!("http://{}", selected.local_addr()?);
    provider.models[0].metadata.reasoning_levels = vec!["high".into()];
    app.models()?
        .save(provider, Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    app.skill_request(
        "POST", "/api/config/commands/review",
        &json!({"scope":"user","template":"Review $1","model":"reviewer/vendor/model#high","agent":"build"}),
    ).unwrap()?;
    let first = turn(
        &app,
        &id,
        "command",
        json!({"name":"review","text":"changes"}),
        &selected,
    )
    .await?;
    assert_eq!(first["model"], "vendor/model");
    assert_eq!(first["reasoning_effort"], "high");
    assert!(
        first["messages"].as_array().unwrap().last().unwrap()["content"]
            .to_string()
            .contains("Review changes")
    );
    let next = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"follow-up","text":"continue"}),
        &default,
    )
    .await?;
    assert_eq!(next["model"], "vendor/model");
    assert!(next.get("reasoning_effort").is_none());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_turn_uses_session_connection_and_command_never_replaces_saved_selection(
) -> io::Result<()> {
    queued_turn_with_delegation(true).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn child_and_queued_turn_use_their_own_tool_capabilities() -> io::Result<()> {
    queued_turn_with_delegation(false).await
}

async fn queued_turn_with_delegation(tools: bool) -> io::Result<()> {
    let (dir, app, default) = Project::open()?;
    let selected = TcpListener::bind("127.0.0.1:0")?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.models[0].tools = Some(tools);
    app.models()?
        .save(provider.clone(), Credential::Clear)
        .map_err(io::Error::other)?;
    provider.models[0].tools = Some(true);
    provider.id = "reviewer".into();
    provider.base_url = format!("http://{}", selected.local_addr()?);
    provider.models[0].metadata.reasoning_levels = vec!["high".into()];
    provider.models[0].metadata.max_output = 1024;
    app.models()?
        .save(provider, Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    app.skill_request(
        "POST",
        "/api/config/commands/review",
        &json!({"scope":"user","template":"Review $1","model":"reviewer/vendor/model#high"}),
    )
    .unwrap()?;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/command"),
        &json!({"name":"review","text":"this"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (first, request) = receive(&selected)?;
    for action in ["agent", "prompt"] {
        let error = app
            .prompt(
                "POST",
                &format!("/api/session/{id}/{action}"),
                &json!({"agent":"other","id":"switch","text":"switch","delivery":"queue"}),
                |_, _| {},
            )
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }
    assert_eq!(app.sessions.snapshot(&id)?.agent(), "build");
    assert!(delegation_fields(&request).get("provider").is_some());
    assert_eq!(request["reasoning_effort"], "high");
    let stored = app.sessions.snapshot(&id)?;
    assert!(stored.branch().iter().any(|entry| matches!(&entry.body,
        gcode_sessions::Body::ModelChange { provider, .. } if provider == "connection")));
    assert!(!stored.branch().iter().any(|entry| matches!(&entry.body,
        gcode_sessions::Body::ModelChange { provider, .. } if provider == "reviewer")));
    assert!(!stored.branch().iter().any(|entry| matches!(&entry.body,
        gcode_sessions::Body::ThinkingLevelChange { thinking_level } if thinking_level == "high")));
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"queued","text":"continue","delivery":"queue"}),
        |_, _| {},
    )
    .await
    .unwrap()?;
    let tasks = json!({"tasks":[
        {"prompt":"inherited-review"},
        {"prompt":"separate-review","provider":"connection","model":"vendor/model","effort":"off"}
    ]});
    respond(
        first,
        json!({"tool_calls":[{"index":0,"id":"batch","type":"function","function":{
            "name":"subagent","arguments":tasks.to_string()
        }}]}),
    )?;
    let (inherited, req) = receive(&selected)?;
    assert!(req.get("tools").is_some());
    let system = req["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("(provider: reviewer)."));
    assert!(!system.contains("- subagent:"));
    assert_eq!(req["reasoning_effort"], "high");
    assert!(req["messages"].to_string().contains("inherited-review"));
    let (separate, req) = receive(&default)?;
    assert_eq!(req.get("tools").is_some(), tools);
    assert_eq!(
        req["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("- read:"),
        tools
    );
    let system = req["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("(provider: connection)."));
    assert!(!system.contains("- subagent:"));
    assert!(req.get("reasoning_effort").is_none());
    assert!(req["messages"].to_string().contains("separate-review"));
    respond(inherited, json!({"content":"checked A"}))?;
    respond(separate, json!({"content":"checked B"}))?;
    let (finish, req) = receive(&selected)?;
    assert!(req["messages"].to_string().contains("checked A"));
    assert!(req["messages"].to_string().contains("checked B"));
    respond(finish, json!({"content":"Reviewed"}))?;
    let (second, next) = receive(&default)?;
    let system = next["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("(provider: connection)."));
    assert!(!system.contains("(provider: reviewer)."));
    assert_eq!(system.contains("- subagent:"), tools);
    assert_eq!(next.get("tools").is_some(), tools);
    if !tools {
        assert!(system.contains("<tools>\n(none)\n</tools>"));
        assert!(next["messages"]
            .to_string()
            .contains("Historical tool output"));
        assert!(next["messages"].to_string().contains("checked A"));
        assert!(next["messages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["role"] != "tool" && m.get("tool_calls").is_none()));
    }
    assert!(next.get("reasoning_effort").is_none());
    assert!(next["messages"].to_string().contains("Reviewed"));
    assert!(next["messages"].to_string().contains("continue"));
    respond(second, json!({"content":"Done"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    let ledger = app
        .sessions
        .charges()?
        .into_iter()
        .find(|item| item.id == id)
        .unwrap();
    let mut children = ledger
        .charges
        .iter()
        .filter(|charge| charge.child.is_some())
        .map(|charge| charge.provider.as_str())
        .collect::<Vec<_>>();
    children.sort_unstable();
    assert_eq!(children, ["connection", "reviewer"]);
    assert_eq!(
        ledger
            .charges
            .iter()
            .filter(|charge| charge.child.is_none())
            .map(|charge| charge.provider.as_str())
            .collect::<Vec<_>>(),
        ["reviewer", "reviewer", "connection"]
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disabled_tools_reject_unsolicited_batch_and_preserve_chat() -> io::Result<()> {
    let (dir, app, endpoint) = Project::open()?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.models[0].tools = Some(false);
    app.models()?
        .save(provider, Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"blocked","text":"first question"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, request) = receive(&endpoint)?;
    assert!(request.get("tools").is_none());
    let calls: Vec<_> = ["a.txt", "b.txt"]
        .iter()
        .enumerate()
        .map(|(index, path)| {
            json!({"index":index,"id":format!("write{index}"),"type":"function","function":{
                "name":"write","arguments":json!({"path":path,"content":"unexpected"}).to_string()
            }})
        })
        .collect();
    respond(socket, json!({"tool_calls":calls}))?;
    let (error, cancelled) = tokio::time::timeout(Duration::from_secs(8), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(!cancelled);
    assert!(error.unwrap().contains("tools unavailable"));
    for path in ["a.txt", "b.txt"] {
        assert!(!dir.0.join(path).exists());
    }
    let request = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"after","text":"second question"}),
        &endpoint,
    )
    .await?;
    assert!(request.get("tools").is_none());
    let messages = request["messages"].to_string();
    for text in [
        "first question",
        "second question",
        "Tool was not executed",
        "Historical tool output",
    ] {
        assert!(messages.contains(text));
    }
    let session = app.sessions.snapshot(&id)?;
    let history = gcode_sessions::history::history(&session)?;
    assert_eq!(
        history
            .iter()
            .filter(|m| matches!(m, gcode_ai::Message::ToolResult { is_error: true, .. }))
            .count(),
        2
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_command_selection_fails_before_model_dispatch() -> io::Result<()> {
    let (dir, app, endpoint) = Project::open()?;
    endpoint.set_nonblocking(true)?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    for (name, model, agent, expected) in [
        (
            "missing",
            "connection/vendor/missing",
            "build",
            "invalid command model",
        ),
        (
            "provider",
            "missing/vendor/model",
            "build",
            "invalid command model",
        ),
        (
            "effort",
            "connection/vendor/model#high",
            "build",
            "invalid command model",
        ),
        (
            "agent",
            "connection/vendor/model",
            "review",
            "unknown command agent",
        ),
    ] {
        app.skill_request(
            "POST",
            &format!("/api/config/commands/{name}"),
            &json!({"scope":"user","template":"Review","model":model,"agent":agent}),
        )
        .unwrap()?;
        let error = app
            .prompt(
                "POST",
                &format!("/api/session/{id}/command"),
                &json!({"name":name}),
                |_, _| {},
            )
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), expected);
        assert_eq!(
            endpoint.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn role_step_limit_preserves_results_and_resets_for_queued_turns() -> io::Result<()> {
    let (dir, app, endpoint) = Project::open()?;
    std::fs::write(dir.0.join("input.txt"), "actual file XR98")?;
    let app = Arc::new(app);
    app.role_request(
        "POST",
        "/api/config/agents/short",
        &json!({"scope":"user","native":{"steps":2}}),
    )
    .unwrap()?;
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let path = format!("/api/session/{id}/prompt");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &path,
        &json!({"id":"first","agent":"short","text":"inspect XR71"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, first) = receive(&endpoint)?;
    assert!(!first["tools"].as_array().unwrap().is_empty());
    for (key, delivery) in [("editXR72", "steer"), ("moreXR73", "queue")] {
        app.prompt(
            "POST",
            &path,
            &json!({"id":key,"text":key,"delivery":delivery}),
            |_, _| {},
        )
        .await
        .unwrap()?;
    }
    let mut pending = Some((socket, first));
    for step in 0..2 {
        let (socket, request) = match pending.take() {
            Some(request) => request,
            None => receive(&endpoint)?,
        };
        assert!(!request["tools"].as_array().unwrap().is_empty());
        if step == 1 {
            assert!(request["messages"].to_string().contains("moreXR73"));
        }
        respond(
            socket,
            json!({"tool_calls":[{"index":0,"id":format!("reading{step}"),"type":"function","function":{
                "name":"read","arguments":json!({"path":"input.txt"}).to_string()
            }}]}),
        )?;
        let (socket, last) = receive(&endpoint)?;
        assert!(last.get("tools").is_none());
        let messages = last["messages"].to_string();
        assert!(messages.contains("actual file XR98"));
        assert!(messages.contains("editXR72"));
        assert_eq!(messages.contains("moreXR73"), step == 1);
        if step == 0 {
            respond(socket, json!({"content":"reviewed"}))?;
        } else {
            respond(
                socket,
                json!({"tool_calls":[{"index":0,"id":"denied","type":"function","function":{
                    "name":"write","arguments":json!({"path":"output.txt","content":"unexpected"}).to_string()
                }}]}),
            )?;
        }
    }
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((Some("agent step limit reached".into()), false))
    );
    assert!(!dir.0.join("output.txt").exists());
    let next = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"next","agent":"","text":"continue"}),
        &endpoint,
    )
    .await?;
    let messages = next["messages"].to_string();
    assert!(messages.contains("inspect XR71"));
    assert!(messages.contains("Tool was not executed"));
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scheduled_continuation_respects_current_role_and_explicit_model() -> io::Result<()> {
    scheduled_role("checker", false).await
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scheduled_continuation_rejects_deleted_custom_build() -> io::Result<()> {
    scheduled_role("build", true).await
}

#[cfg(any(windows, target_os = "macos"))]
async fn scheduled_role(name: &str, remove: bool) -> io::Result<()> {
    let (dir, app, default) = Project::open()?;
    app.settings("PATCH", &json!({"projects":[{"id":"p","path":dir.0}]}))?;
    let selected = TcpListener::bind("127.0.0.1:0")?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.id = "reviewer".into();
    provider.base_url = format!("http://{}", selected.local_addr()?);
    provider.models[0].metadata.reasoning_levels = vec!["high".into()];
    app.models()?
        .save(provider, Credential::Clear)
        .map_err(io::Error::other)?;
    let route = format!("/api/config/agents/{name}");
    app.role_request("POST",&route,&json!({
        "scope":"user","native":{"model":"reviewer/vendor/model#high","system":"Scheduled XR41","steps":1}
    })).unwrap()?;
    let mut session = app.sessions.create(&dir.0)?;
    session.set_agent(name)?;
    let sid = session.header().id.clone();
    drop(session);
    let path = "/api/projects/p/scheduled-tasks";
    for i in 0..3 {
        let task = format!("task{i}");
        let mut execution = json!({"kind":"session","sessionId":sid,"prompt":"check"});
        if i == 1 {
            execution["providerID"] = "connection".into();
            execution["modelID"] = "vendor/model".into();
        }
        app.schedule_route(
            "PUT",
            path,
            &json!({"task":{
                "id":task,"name":"job","enabled":true,
                "schedule":{"kind":"interval","seconds":3600,"timezone":"UTC"},"execution":execution
            }}),
        )
        .unwrap()?;
        app.schedule_route("POST", &format!("{path}/{task}/run"), &Value::Null)
            .unwrap()?;
        let dispatch = tokio::time::timeout(Duration::from_secs(5), app.next_dispatch())
            .await
            .unwrap()?;
        if i == 2 {
            let (method, body) = if remove {
                ("DELETE", json!({"scope":"user"}))
            } else {
                ("PATCH", json!({"scope":"user","native":{"disabled":true}}))
            };
            app.role_request(method, &route, &body).unwrap()?;
            let err = app.dispatch(dispatch, |_| {}).await.unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
            for endpoint in [&default, &selected] {
                endpoint.set_nonblocking(true)?;
                assert_eq!(
                    endpoint.accept().unwrap_err().kind(),
                    io::ErrorKind::WouldBlock
                );
            }
            break;
        }
        let endpoint = if i == 0 {
            selected.try_clone()?
        } else {
            default.try_clone()?
        };
        let worker = tokio::task::spawn_blocking(move || -> io::Result<Value> {
            let (socket, request) = receive(&endpoint)?;
            respond(socket, json!({"content":"done"}))?;
            Ok(request)
        });
        app.dispatch(dispatch, |_| {}).await?;
        let request = worker.await??;
        assert!(request["messages"][0]["content"]
            .to_string()
            .contains("Scheduled XR41"));
        assert!(request.get("tools").is_none());
        assert_eq!(
            request["reasoning_effort"].as_str(),
            (i == 0).then_some("high")
        );
    }
    Ok(())
}
