mod common;
use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{io, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::timeout};

async fn get(app: &Arc<Application>, id: &str) -> io::Result<Value> {
    let result = app
        .prompt(
            "POST",
            "/api/rpc/gcode.goal/get?location%5Bdirectory%5D=workspace",
            &json!({"input":{"sessionID":id}}),
            |_, _| {},
        )
        .await
        .unwrap()?;
    Ok(result["output"].clone())
}
async fn command(
    app: &Arc<Application>,
    id: &str,
    text: &str,
) -> io::Result<mpsc::UnboundedReceiver<Event>> {
    command_body(app, id, json!({"name":"goal","text":text})).await
}
async fn command_body(
    app: &Arc<Application>,
    id: &str,
    body: Value,
) -> io::Result<mpsc::UnboundedReceiver<Event>> {
    let (tx, rx) = mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/command?directory=workspace"),
        &body,
        move |_, event| {
            let _ = tx.send(event);
        },
    )
    .await
    .unwrap()?;
    Ok(rx)
}
async fn wait(mut rx: mpsc::UnboundedReceiver<Event>, cancel: bool) -> io::Result<Value> {
    timeout(Duration::from_secs(8), async {
        let mut last = Value::Null;
        while let Some(event) = rx.recv().await {
            match event {
                Event::Goal(goal) => last = goal,
                Event::Finished { error, cancelled } => {
                    assert_eq!(cancelled, cancel);
                    assert_eq!(error, None);
                    return last;
                }
                _ => {}
            }
        }
        panic!("goal stopped without terminal event")
    })
    .await
    .map_err(io::Error::other)
}

#[tokio::test]
async fn text_only_goal_pauses_without_requesting_an_update_tool() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.models[0].tools = Some(false);
    app.models()?
        .save(provider, gcode_ai::settings::Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, request) = receive(&listener)?;
        assert!(request.get("tools").is_none());
        let system = request["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("Active user goal: verify XR67"));
        assert!(!system.contains("Use goal with action update"));
        respond(stream, json!({"content":"No inspection possible."}))
    });
    let paused = wait(command(&app, &id, "verify XR67").await?, false).await?;
    worker.await??;
    assert_eq!(paused["status"], "paused");
    assert_eq!(paused["reason"], "tools_unavailable");
    assert_eq!(paused, get(&app, &id).await?);
    Ok(())
}

#[tokio::test]
async fn child_role_cannot_limit_goal() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    app.role_request(
        "POST",
        "/api/config/agents/research",
        &json!({"scope":"user","native":{"steps":1}}),
    )
    .unwrap()?;
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, request) = receive(&listener)?;
        assert!(request["tools"].as_array().unwrap().iter().any(|t| t["function"]["name"] == "goal"));
        let prompt = request["messages"][0]["content"].as_str().unwrap();
        assert!(prompt.contains("Active user goal: verify XR99"));
        assert!(!prompt.contains("final step allowed"));
        let args = json!({"action":"update","status":"complete","reason":"verified"});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"goal1","type":"function","function":{"name":"goal","arguments":args.to_string()}}]}),
        )?;
        let (stream, review) = receive(&listener)?;
        assert_review(&review, "verify XR99");
        respond(stream, json!({"content":r#"{"passed":true,"reason":"verified"}"#}))?;
        let (stream, request) = receive(&listener)?;
        assert!(!request["tools"].as_array().unwrap().iter().any(|t| t["function"]["name"] == "goal"));
        respond(stream, json!({"content":"Verified"}))
    });
    let completed = wait(command(&app, &id, "verify XR99").await?, false).await?;
    worker.await??;
    assert_eq!(completed["status"], "complete");
    assert_eq!(completed["reason"], "verified");
    assert_eq!(completed, get(&app, &id).await?);
    Ok(())
}

#[tokio::test]
async fn goal_continues_then_completes_with_evidence_and_reopens() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    assert_eq!(get(&app, &id).await?, Value::Null);
    app.skill_request(
        "PUT",
        "/api/config/commands/goal/instructions",
        &json!({"text":"先运行验证再报告"}),
    )
    .unwrap()?;
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, req) = receive(&listener)?;
        assert!(req["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["function"]["name"] == "goal"));
        let prompt = req["messages"][0]["content"].as_str().unwrap();
        assert!(prompt.contains("先运行验证再报告"));
        assert!(!prompt.contains(gcode_coding_agent::GOAL_INSTRUCTIONS));
        assert!(prompt.contains("Active user goal: 检查文件"));
        assert!(prompt.contains("Use goal with action update"));
        let advertised: Vec<_> = prompt
            .split_once("<tools>\n")
            .unwrap()
            .1
            .split_once("</tools>")
            .unwrap()
            .0
            .lines()
            .filter_map(|line| line.strip_prefix("- ")?.split_once(':').map(|t| t.0))
            .collect();
        let declared: Vec<_> = req["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(advertised, declared);
        assert_eq!(declared.last(), Some(&"goal"));
        respond(stream, json!({"content":"检查中"}))?;
        let (stream, req) = receive(&listener)?;
        assert!(req["messages"].to_string().contains("检查中"));
        assert!(req["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("先运行验证再报告"));
        let args = json!({"action":"update","status":"complete","reason":"验证通过"});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"goal1","type":"function","function":{"name":"goal","arguments":args.to_string()}}]}),
        )?;
        let (stream, req) = receive(&listener)?;
        assert_review(&req, "检查文件");
        respond(
            stream,
            json!({"content":r#"{"passed":true,"reason":"已验证"}"#}),
        )?;
        let (stream, req) = receive(&listener)?;
        assert_eq!(
            req["messages"].as_array().unwrap().last().unwrap()["tool_call_id"],
            "goal1"
        );
        assert!(req["tools"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["function"]["name"] != "goal"));
        assert!(!req["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Use goal with action update"));
        respond(stream, json!({"content":"完成"}))
    });
    let body = json!({"id":"msg_objective","name":"goal","text":"检查文件"});
    let goal = wait(command_body(&app, &id, body.clone()).await?, false).await?;
    worker.await??;
    assert_eq!(goal["status"], "complete");
    assert_eq!(goal["rounds"], 2);
    assert_eq!(goal["reason"], "验证通过");
    drop(app);
    let app = Arc::new(Application::open(&dir.0)?);
    assert_eq!(get(&app, &id).await?, goal);
    let mut duplicate = command_body(&app, &id, body).await?;
    assert!(duplicate.recv().await.is_none());
    assert_eq!(get(&app, &id).await?, goal);
    command(&app, &id, "clear").await?;
    assert_eq!(get(&app, &id).await?, Value::Null);
    Ok(())
}
#[tokio::test]
async fn goal_pause_resume_retains_identity_then_stalls() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    assert!(command(&app, &id, &"🐈".repeat(2001)).await.is_err());
    let rx = command(&app, &id, "验证").await?;
    let socket = listener.try_clone()?;
    let (_stream, _) = tokio::task::spawn_blocking(move || receive(&socket)).await??;
    let active = get(&app, &id).await?;
    assert_eq!(active["status"], "active");
    command(&app, &id, "pause").await?;
    let paused = wait(rx, true).await?;
    assert_eq!(paused["status"], "paused");
    assert_eq!(paused, get(&app, &id).await?);
    edit_objective(&app, &id, &paused, "检查新的交付条件").await?;
    let edited = get(&app, &id).await?;
    assert_eq!(edited["status"], "paused");
    assert_eq!(edited["id"], paused["id"]);
    assert_eq!(edited["objective"], "检查新的交付条件");
    assert!(edit_objective(&app, &id, &paused, "stale").await.is_err());
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        for _ in 0..4 {
            let (stream, request) = receive(&listener)?;
            assert!(request["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("检查新的交付条件"));
            respond(stream, json!({"content":"正在处理"}))?;
        }
        Ok(())
    });
    let blocked = wait(command(&app, &id, "resume").await?, false).await?;
    assert_eq!(blocked["id"], active["id"]);
    assert_eq!(blocked["reason"], "no_progress");
    assert_eq!(blocked["status"], "paused");
    worker.await??;
    let source = app.sessions.snapshot(&id)?;
    let reply = source
        .branch()
        .into_iter()
        .rev()
        .find(|e| {
            matches!(
                &e.body, gcode_sessions::Body::Message { message } if message["role"] == "assistant"
            )
        })
        .unwrap();
    let fork = source.fork_at(&reply.id)?;
    assert_eq!(get(&app, &fork.header().id).await?, blocked);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interrupted_goal_cannot_cancel_a_regular_prompt_after_restart() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut session = app.sessions.create(&dir.0)?;
    let id = session.header().id.clone();
    let orphan = gcode_coding_agent::goal::Goal::new("未完成")?;
    gcode_coding_agent::goal::save(&mut session, Some(&orphan), &mut |_| {})?;
    drop(session);
    drop(app);
    let app = Arc::new(Application::open(&dir.0)?);
    let interrupted = get(&app, &id).await?;
    assert_eq!(interrupted["status"], "paused");
    let (tx, rx) = mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"regular","text":"普通请求"}),
        move |_, event| {
            let _ = tx.send(event);
        },
    )
    .await
    .unwrap()?;
    let (socket, req) = receive(&listener)?;
    assert!(req["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["function"]["name"] == "goal"
            && t["function"]["parameters"]["properties"]["action"]["enum"] == json!(["get"])));
    assert_eq!(get(&app, &id).await?, interrupted);
    command(&app, &id, "pause").await?;
    respond(socket, json!({"content":"完成"}))?;
    wait(rx, false).await?;
    assert_eq!(get(&app, &id).await?, interrupted);
    Ok(())
}

async fn edit_objective(
    app: &Arc<Application>,
    sid: &str,
    current: &Value,
    objective: &str,
) -> io::Result<()> {
    command_body(app, sid, json!({"name":"goal","text":"","edit":{
        "id":current["id"],"boot":current["boot"],"previous":current["objective"],"objective":objective
    }})).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_creates_goal_and_live_edit_invalidates_old_completion() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let (tx, rx) = mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"msg_create_goal","text":"Create a goal to check A"}),
        move |_, event| {
            let _ = tx.send(event);
        },
    )
    .await
    .unwrap()?;
    let (socket, request) = receive(&listener)?;
    let has = |req: &Value, name: &str| {
        req["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["function"]["name"] == name)
    };
    assert!(has(&request, "goal"));
    assert!(!has(&request, "update_goal"));
    let tool = |id: &str, name: &str, args: Value| json!({"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}}]});
    respond(
        socket,
        tool(
            "create1",
            "goal",
            json!({"action":"create","objective":"check A"}),
        ),
    )?;
    let (socket, request) = receive(&listener)?;
    assert!(has(&request, "goal"));
    assert!(!has(&request, "create_goal"));
    let original = get(&app, &id).await?;
    assert_eq!(original["status"], "active");
    assert_eq!(original["objective"], "check A");
    assert!(edit_objective(&app, &id, &original, "   ").await.is_err());
    edit_objective(&app, &id, &original, "check B").await?;
    assert_eq!(get(&app, &id).await?["objective"], "check B");
    respond(
        socket,
        tool(
            "old",
            "goal",
            json!({"action":"update","status":"complete","reason":"verified A"}),
        ),
    )?;
    let (socket, request) = receive(&listener)?;
    assert!(request["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("Active user goal: check B"));
    assert_eq!(get(&app, &id).await?["status"], "active");
    respond(
        socket,
        tool(
            "new",
            "goal",
            json!({"action":"update","status":"complete","reason":"verified B"}),
        ),
    )?;
    let (socket, request) = receive(&listener)?;
    assert_review(&request, "check B");
    respond(
        socket,
        json!({"content":r#"{"passed":true,"reason":"verified B"}"#}),
    )?;
    let (socket, request) = receive(&listener)?;
    assert!(!has(&request, "goal"));
    respond(socket, json!({"content":"verified B"}))?;
    let done = wait(rx, false).await?;
    assert_eq!(done["id"], original["id"]);
    assert_eq!(done["reason"], "verified B");
    assert_eq!(done["objective"], "check B");
    assert!(edit_objective(&app, &id, &done, "check C").await.is_err());
    Ok(())
}

fn assert_review(req: &Value, objective: &str) {
    assert!(req["tools"].as_array().is_none_or(Vec::is_empty));
    assert!(req["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("Independently verify"));
    assert!(
        req["messages"].as_array().unwrap().last().unwrap()["content"]
            .to_string()
            .contains(objective)
    );
}

fn goal_call(id: &str, args: Value) -> Value {
    json!({"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":"goal","arguments":args.to_string()}}]})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn get_and_pause_skip_review_and_rejection_returns_feedback() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let rx = command(&app, &id, "check export").await?;
    let (socket, _) = receive(&listener)?;
    respond(socket, goal_call("read", json!({"action":"get"})))?;
    let (socket, req) = receive(&listener)?;
    let read = req["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(read["tool_call_id"], "read");
    assert!(read.to_string().contains("check export"));
    respond(
        socket,
        goal_call(
            "finish",
            json!({"action":"update","status":"complete","reason":"done"}),
        ),
    )?;
    let (socket, req) = receive(&listener)?;
    assert_review(&req, "check export");
    respond(
        socket,
        json!({"content":r#"{"passed":false,"reason":"Missing export test"}"#}),
    )?;
    let (socket, req) = receive(&listener)?;
    assert!(req["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string()
        .contains("Missing export test"));
    assert_eq!(get(&app, &id).await?["status"], "active");
    respond(
        socket,
        goal_call(
            "pause",
            json!({"action":"update","status":"paused","reason":"needs input"}),
        ),
    )?;
    let (socket, req) = receive(&listener)?;
    assert_eq!(
        req["messages"].as_array().unwrap().last().unwrap()["tool_call_id"],
        "pause"
    );
    respond(socket, json!({"content":"paused"}))?;
    assert_eq!(wait(rx, false).await?["status"], "paused");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn edit_during_verification_supersedes_review_and_bad_json_pauses() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let rx = command(&app, &id, "check A").await?;
    for (i, text) in ["check A", "check B"].iter().enumerate() {
        let (socket, req) = receive(&listener)?;
        assert!(req["messages"][0]["content"].to_string().contains(text));
        respond(
            socket,
            goal_call(
                &format!("complete{i}"),
                json!({"action":"update","status":"complete","reason":"tested"}),
            ),
        )?;
        let (socket, req) = receive(&listener)?;
        assert_review(&req, text);
        if i == 0 {
            edit_objective(&app, &id, &get(&app, &id).await?, "check B").await?;
            let _ = respond(
                socket,
                json!({"content":r#"{"passed":true,"reason":"A only"}"#}),
            );
        } else {
            respond(socket, json!({"content":"not a verdict"}))?;
        }
    }
    let (socket, _) = receive(&listener)?;
    respond(socket, json!({"content":"verification unavailable"}))?;
    let state = wait(rx, false).await?;
    assert_eq!(state["objective"], "check B");
    assert_eq!(state["status"], "paused");
    assert_eq!(state["reason"], "verification_failed");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn user_input_during_review_precedes_old_approval() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let rx = command(&app, &id, "verify export").await?;
    let (socket, _) = receive(&listener)?;
    respond(
        socket,
        goal_call(
            "complete",
            json!({"action":"update","status":"complete","reason":"tested"}),
        ),
    )?;
    let (socket, review) = receive(&listener)?;
    assert_review(&review, "verify export");
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"msg_correction","text":"also check CSV","delivery":"steer"}),
        |_, _| {},
    )
    .await
    .unwrap()?;
    respond(
        socket,
        json!({"content":r#"{"passed":true,"reason":"old"}"#}),
    )?;
    let (socket, req) = receive(&listener)?;
    assert!(req["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string()
        .contains("also check CSV"));
    assert_eq!(get(&app, &id).await?["status"], "active");
    respond(
        socket,
        goal_call(
            "pause",
            json!({"action":"update","status":"paused","reason":"CSV sample missing"}),
        ),
    )?;
    let (socket, _) = receive(&listener)?;
    respond(socket, json!({"content":"paused"}))?;
    assert_eq!(wait(rx, false).await?["status"], "paused");
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exploration_rejects_goal_delivery_and_preserves_a_paused_goal() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let plan = json!({"name":"plan","text":"inspect project"});
    let ongoing = command(&app, &id, "verify feature").await?;
    let (socket, _) = receive(&listener)?;
    let active = get(&app, &id).await?;
    assert_eq!(active["status"], "active");
    let busy = command_body(&app, &id, plan.clone()).await.unwrap_err();
    assert_eq!(busy.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(get(&app, &id).await?["id"], active["id"]);
    command(&app, &id, "pause").await?;
    let paused = wait(ongoing, true).await?;
    drop(socket);
    assert_eq!(paused["status"], "paused");

    let exploring = command_body(&app, &id, plan).await?;
    for delivery in ["steer", "queue"] {
        for text in ["new goal", "resume"] {
            let body = json!({"name":"goal","text":text,"delivery":delivery});
            let error = command_body(&app, &id, body).await.unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        }
    }
    let (socket, request) = receive(&listener)?;
    let system = request["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("[PLAN MODE ACTIVE]"));
    assert!(!system.contains("Active user goal:"));
    assert!(request["tools"].as_array().unwrap().iter().all(|tool| {
        !matches!(
            tool["function"]["name"].as_str(),
            Some("write" | "edit" | "goal")
        )
    }));
    respond(socket, json!({"content":"Plan:\n1. Inspect project"}))?;
    wait(exploring, false).await?;
    assert_eq!(get(&app, &id).await?, paused);
    drop(app);

    let app = Arc::new(Application::open(&dir.0)?);
    for text in ["new goal", "resume"] {
        let error = command(&app, &id, text).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }
    command(&app, &id, "pause").await?;
    assert_eq!(get(&app, &id).await?, paused);
    command(&app, &id, "clear").await?;
    assert!(get(&app, &id).await?.is_null());
    for text in ["new goal", "resume"] {
        let error = command(&app, &id, text).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }
    let executing = command_body(&app, &id, json!({"name":"plan","text":"confirm"})).await?;
    let (socket, request) = receive(&listener)?;
    assert!(request["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("[EXECUTING PLAN"));
    respond(socket, json!({"content":"[DONE:1] All steps complete"}))?;
    wait(executing, false).await?;
    let next = command(&app, &id, "new goal").await?;
    let (socket, request) = receive(&listener)?;
    assert!(request["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("Active user goal: new goal"));
    command(&app, &id, "pause").await?;
    wait(next, true).await?;
    drop(socket);
    Ok(())
}
