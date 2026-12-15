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
async fn primary_commands_and_prompts_reject_agent_fields_before_dispatch() -> io::Result<()> {
    let (dir, app, endpoint) = Project::open()?;
    endpoint.set_nonblocking(true)?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    for action in ["prompt", "command"] {
        for name in [json!("worker"), json!(""), Value::Null] {
            let body = json!({"id":"bad","agent":name,"name":"plan","text":"no"});
            let error = app
                .prompt(
                    "POST",
                    &format!("/api/session/{id}/{action}"),
                    &body,
                    |_, _| {},
                )
                .await
                .unwrap()
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }
    assert_eq!(
        endpoint.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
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
        "POST",
        "/api/config/commands/review",
        &json!({"scope":"user","template":"Review $1","model":"reviewer/vendor/model#high"}),
    )
    .unwrap()?;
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
    let saved = app.sessions.snapshot(&id)?;
    assert_eq!(
        gcode_sessions::projection::messages(&saved)?[0]["parts"][0]["text"],
        "[command:review] changes"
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
async fn image_steering_after_final_text_keeps_the_command_model_until_follow_up() -> io::Result<()>
{
    const DATA: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    let (dir, app, text) = Project::open()?;
    let vision = TcpListener::bind("127.0.0.1:0")?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    assert_eq!(provider.models[0].metadata.input_types, ["text"]);
    provider.id = "vision".into();
    provider.base_url = format!("http://{}", vision.local_addr()?);
    provider.models[0].metadata.input_types.push("image".into());
    app.models()?
        .save(provider, Credential::Clear)
        .map_err(io::Error::other)?;
    app.skill_request(
        "POST",
        "/api/config/commands/review",
        &json!({"scope":"user","template":"Review $1","model":"vision/vendor/model"}),
    )
    .unwrap()?;
    let app = Arc::new(app);
    let sid = app.sessions.create(&dir.0)?.header().id.clone();
    let route = format!("/api/session/{sid}");
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("{route}/command"),
        &json!({"id":"initial","name":"review","text":"example"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (first, request) = receive(&vision)?;
    assert!(request["messages"].to_string().contains("Review example"));
    assert!(!request.to_string().contains(DATA));
    let uri = format!("data:image/png;base64,{DATA}");
    for body in [
        json!({"id":"later","text":"text-follow-up","delivery":"queue"}),
        json!({"id":"picture","text":"image-correction","delivery":"steer","files":[{"uri":uri}]}),
    ] {
        let receipt = app
            .prompt("POST", &format!("{route}/prompt"), &body, |_, _| {})
            .await
            .unwrap()?;
        assert_eq!(receipt["delivery"], body["delivery"]);
    }
    respond(first, json!({"content":"first-final-answer"}))?;
    let (correction, request) = receive(&vision)?;
    let messages = request["messages"].as_array().unwrap();
    assert_eq!(
        messages[messages.len() - 2]["content"],
        "first-final-answer"
    );
    let parts = &messages.last().unwrap()["content"];
    assert_eq!(parts[0]["text"], "image-correction");
    assert_eq!(parts[1]["image_url"]["url"], uri);
    assert_eq!(request.to_string().matches(DATA).count(), 1);
    assert!(!request.to_string().contains("text-follow-up"));
    respond(correction, json!({"content":"image-observed"}))?;
    let (follow_up, request) = receive(&text)?;
    let messages = request["messages"].as_array().unwrap();
    assert_eq!(
        messages.last().unwrap()["content"][0]["text"],
        "text-follow-up"
    );
    let history = request["messages"].to_string();
    assert!(history.contains("image-observed") && history.contains("image-correction"));
    assert!(history.contains("(image omitted: model does not support images)"));
    assert!(!history.contains(DATA) && !history.contains("image_url"));
    let error = app
        .prompt(
            "POST",
            &format!("{route}/prompt"),
            &json!({"id":"late-picture","text":"too late","delivery":"steer","files":[{"uri":uri}]}),
            |_, _| {},
        )
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    respond(follow_up, json!({"content":"text-complete"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    let reopened = app.sessions.resume(&sid)?;
    let rows = gcode_sessions::projection::messages(&reopened)?;
    assert_eq!(rows.len(), 6);
    for (index, id) in [(0, "initial"), (2, "picture"), (4, "later")] {
        assert_eq!(rows[index]["info"]["id"], id);
        assert_eq!(reopened.code_turn(id)?, id);
    }
    let history = gcode_sessions::history::history(&reopened)?;
    let images = history
        .iter()
        .flat_map(|message| match message {
            gcode_ai::Message::User { images, .. } => images.as_slice(),
            _ => &[],
        })
        .collect::<Vec<_>>();
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].data, DATA);
    drop(reopened);
    let ledger = app
        .sessions
        .charges()?
        .into_iter()
        .find(|row| row.id == sid)
        .unwrap();
    assert_eq!(
        ledger
            .charges
            .iter()
            .map(|item| (item.turn.as_str(), item.provider.as_str()))
            .collect::<Vec<_>>(),
        [
            ("initial", "vision"),
            ("picture", "vision"),
            ("later", "connection")
        ]
    );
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
    for action in ["command", "prompt"] {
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
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
    assert_eq!(app.sessions.snapshot(&id)?.agent(), "");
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
    assert!(!system.contains("<model>") && !system.contains("(provider: "));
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
    assert!(!system.contains("<model>") && !system.contains("(provider: "));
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
    assert!(!system.contains("<model>") && !system.contains("(provider: "));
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
    for (name, model) in [
        ("missing", "connection/vendor/missing"),
        ("provider", "missing/vendor/model"),
        ("effort", "connection/vendor/model#high"),
    ] {
        app.skill_request(
            "POST",
            &format!("/api/config/commands/{name}"),
            &json!({"scope":"user","template":"Review","model":model}),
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
        assert_eq!(error.to_string(), "invalid command model");
        assert_eq!(
            endpoint.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn child_step_limit_does_not_restrict_steered_or_queued_turns() -> io::Result<()> {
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
        &json!({"id":"first","text":"inspect XR71"}),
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
        assert!(!last["tools"].as_array().unwrap().is_empty());
        let messages = last["messages"].to_string();
        assert!(messages.contains("actual file XR98"));
        assert!(messages.contains("editXR72"));
        assert_eq!(messages.contains("moreXR73"), step == 1);
        respond(socket, json!({"content":"reviewed"}))?;
    }
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap(),
        Some((None, false))
    );
    let next = turn(
        &app,
        &id,
        "prompt",
        json!({"id":"next","text":"continue"}),
        &endpoint,
    )
    .await?;
    let messages = next["messages"].to_string();
    assert!(messages.contains("inspect XR71"));
    assert!(messages.contains("reviewed"));
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scheduled_continuation_independent_of_cleared_child_model() -> io::Result<()> {
    scheduled_role("checker", false).await
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn scheduled_continuation_independent_of_deleted_child() -> io::Result<()> {
    scheduled_role("inspector", true).await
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
        "scope":"user","native":{"model":"reviewer/vendor/model#high","prompt":"Scheduled XR41","steps":1}
    })).unwrap()?;
    let sid = app.sessions.create(&dir.0)?.header().id.clone();
    let path = "/api/projects/p/scheduled-tasks";
    let invalid = json!({"task":{
        "id":"bad","name":"bad","enabled":true,
        "schedule":{"kind":"interval","seconds":3600,"timezone":"UTC"},
        "execution":{"kind":"session","sessionId":sid,"prompt":"check","agent":name}
    }});
    assert_eq!(
        app.schedule_route("PUT", path, &invalid)
            .unwrap()
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidInput
    );
    for i in 0..3 {
        let task = format!("task{i}");
        let mut execution = json!({"kind":"session","sessionId":sid,"prompt":"check"});
        if i == 1 {
            execution["providerID"] = "reviewer".into();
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
                ("PATCH", json!({"scope":"user","native":{"model":null}}))
            };
            app.role_request(method, &route, &body).unwrap()?;
        }
        let endpoint = if i == 1 {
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
        assert!(!request["messages"][0]["content"]
            .to_string()
            .contains("Scheduled XR41"));
        assert!(!request["tools"].as_array().unwrap().is_empty());
        assert!(request.get("reasoning_effort").is_none());
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn skill_expansions_survive_queue_restart_and_copies_without_replacing_user_input(
) -> io::Result<()> {
    use gcode_sessions::{
        history::history,
        projection::{messages, session_info},
        Body,
    };
    let (dir, app, server) = Project::open()?;
    let app = Arc::new(app);
    let sid = app.sessions.create(&dir.0)?.header().id.clone();
    let path = format!("/api/session/{sid}");
    let post = format!("{path}/prompt");
    let skill = "/api/config/skills/review";
    let secret = "internal-instructions-751";
    app.skill_request(
        "POST",
        skill,
        &json!({"scope":"user","description":"Review code","instructions":secret}),
    )
    .unwrap()?;
    let raw = "[skill:review] inspect the queue";
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &post,
        &json!({"id":"first","text":raw,"skills":[{"id":"review"}]}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, first) = receive(&server)?;
    let model_input = first["messages"].as_array().unwrap().last().unwrap()["content"].clone();
    assert!(model_input.to_string().contains(secret));
    let queued = "/skill:review next";
    let receipt = app
        .prompt(
            "POST",
            &post,
            &json!({"id":"second","text":queued,"delivery":"queue"}),
            |_, _| {},
        )
        .await
        .unwrap()?;
    assert_eq!(receipt["payload"]["text"], queued);
    assert!(!receipt.to_string().contains(secret));
    respond(socket, json!({"content":"First answer"}))?;
    let (socket, second) = receive(&server)?;
    assert!(
        second["messages"].as_array().unwrap().last().unwrap()["content"]
            .to_string()
            .contains(secret)
    );
    respond(socket, json!({"content":"Second answer"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv())
            .await
            .unwrap()
            .unwrap(),
        (None, false)
    );
    app.skill_request("DELETE", skill, &json!({"scope":"user"}))
        .unwrap()?;
    drop(app);

    let app = Arc::new(Application::open(&dir.0)?);
    let repo = &app.sessions;
    let visible = repo.snapshot(&sid)?;
    let rows = messages(&visible)?;
    assert_eq!(rows[0]["parts"][0]["text"], raw);
    assert_eq!(rows[2]["parts"][0]["text"], queued);
    assert_eq!(session_info(&visible)?["title"], raw);
    assert_eq!(repo.list(None, false, "", 0, 10)?.items[0].name, raw);
    assert!(!json!(rows).to_string().contains("gcodeModelText"));
    assert!(!json!(rows).to_string().contains(secret));
    let Body::Message { message } = &visible
        .entries()
        .iter()
        .find(|e| e.id == "first")
        .unwrap()
        .body
    else {
        panic!()
    };
    assert_eq!(message["gcodeSkills"], json!(["review"]));
    assert_eq!(message["content"][0]["text"], raw);
    assert!(message["gcodeModelText"].as_str().unwrap().contains(secret));
    let call = |action: &str, body: Value| {
        repo.route("POST", &format!("{path}/{action}"), &body)
            .unwrap()
    };
    let fork = call("fork", json!({"entryID":"second"}))?;
    assert_eq!(fork["selectedText"], queued);
    let clone = call("clone", json!({}))?;
    for info in [&fork, &clone] {
        let copy = repo.snapshot(info["id"].as_str().unwrap())?;
        assert_eq!(messages(&copy)?[0]["parts"][0]["text"], raw);
        assert!(
            matches!(&history(&copy)?[0],gcode_ai::Message::User{text,..} if text.contains(secret))
        );
    }
    let next = turn(
        &app,
        &sid,
        "prompt",
        json!({"id":"literal","text":"<skill>literal</skill>"}),
        &server,
    )
    .await?;
    assert_eq!(
        next["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "user" && m["content"].to_string().contains(secret))
            .count(),
        2
    );
    assert_eq!(
        messages(&repo.snapshot(&sid)?)?[4]["parts"][0]["text"],
        "<skill>literal</skill>"
    );
    let draft = call("branch", json!({"entryID":"first"}))?;
    assert_eq!(draft["editorText"], raw);
    Ok(())
}
