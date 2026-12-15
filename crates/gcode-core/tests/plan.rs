mod common;
use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use gcode_progress::PlanMode;
use serde_json::{json, Value};
use std::{io, sync::Arc, time::Duration};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plan_survives_reopen_and_requires_explicit_confirmation() -> io::Result<()> {
    reopened_plan(false, "Plan:\n1. 检查文件").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn confirm_short_steps_preserves_numbering_across_reopen() -> io::Result<()> {
    reopened_plan(false, "Plan:\n1. Build\n2. Test\n3. QA\n4. /src/main.rs").await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn child_role_cannot_limit_plan_or_confirmed_turn() -> io::Result<()> {
    reopened_plan(true, "Plan:\n1. 检查文件").await
}

async fn reopened_plan(configure_child: bool, plan: &str) -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    if configure_child {
        app.role_request(
            "POST",
            "/api/config/agents/research",
            &json!({"scope":"user","native":{"steps":1}}),
        )
        .unwrap()?;
    }
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    drop(app);
    for (text, allowed) in [("检查项目", false), ("confirm", true)] {
        let app = Arc::new(gcode_core::Application::open(&dir.0)?);
        let recv = start_turn(&app, &id, json!({"name":"plan","text":text})).await?;
        let (socket, body) = receive(&listener)?;
        let prompt = body["messages"][0]["content"].as_str().unwrap();
        let tools = body["tools"].as_array().unwrap();
        for name in ["write", "edit"] {
            assert_eq!(tools.iter().any(|t| t["function"]["name"] == name), allowed);
            assert_eq!(prompt.contains(&format!("- {name}:")), allowed);
        }
        assert!(tools.iter().any(|t| t["function"]["name"] == "bash"));
        assert!(!prompt.contains("final step allowed"));
        assert!(prompt.contains(if allowed { "[DONE:n]" } else { "Plan:" }));
        let reply = if allowed {
            let steps = plan.strip_prefix("Plan:\n").unwrap();
            assert!(prompt.contains(steps));
            (1..=steps.lines().count())
                .map(|n| format!("[DONE:{n}]"))
                .collect::<String>()
        } else {
            plan.to_owned()
        };
        respond(socket, json!({"content":reply}))?;
        finish_turn(recv).await?;
    }
    let app = gcode_core::Application::open(&dir.0)?;
    let session = app.sessions.resume(&id)?;
    let progress = gcode_coding_agent::Run::restore_progress(&session)?;
    assert_eq!(progress.steps().len(), plan.lines().count() - 1);
    assert!(progress.steps().iter().all(|step| step.completed));
    Ok(())
}

type Completion = tokio::sync::mpsc::UnboundedReceiver<(Option<String>, bool)>;

async fn start_turn(
    app: &Arc<gcode_core::Application>,
    id: &str,
    mut payload: Value,
) -> io::Result<Completion> {
    payload["id"] = json!(gcode_sessions::new_message_id()?);
    let endpoint = if payload.get("name").is_some() {
        "command"
    } else {
        "prompt"
    };
    let (send, recv) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/{endpoint}"),
        &payload,
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = send.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    Ok(recv)
}

async fn finish_turn(mut recv: Completion) -> io::Result<()> {
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), recv.recv()).await?,
        Some((None, false))
    );
    Ok(())
}

async fn plan_turn(
    app: &Arc<gcode_core::Application>,
    id: &str,
    listener: &std::net::TcpListener,
    payload: Value,
    allow_changes: bool,
) -> io::Result<(String, String)> {
    let recv = start_turn(app, id, payload).await?;
    let (socket, body) = receive(listener)?;
    let user = body["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(user["role"], "user");
    let tools = body["tools"].as_array().unwrap();
    for name in ["write", "edit"] {
        assert_eq!(
            tools.iter().any(|t| t["function"]["name"] == name),
            allow_changes
        );
    }
    assert!(tools.iter().any(|t| t["function"]["name"] == "bash"));
    if allow_changes {
        let args = json!({"path":"approved.txt","content":"approved"});
        respond(
            socket,
            json!({"tool_calls":[{"index":0,"id":"approved_write","type":"function","function":{"name":"write","arguments":args.to_string()}}]}),
        )?;
        let (socket, request) = receive(listener)?;
        let result = request["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(result["tool_call_id"], "approved_write");
        respond(socket, json!({"content":"[DONE:1]"}))?;
    } else {
        respond(socket, json!({"content":"Plan:\n1. 写入确认文件"}))?;
    }
    finish_turn(recv).await?;
    Ok((
        user["content"].to_string(),
        body["messages"][0]["content"].as_str().unwrap().to_owned(),
    ))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn intermediate_draft_cannot_be_confirmed_after_reopen() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    std::fs::write(dir.0.join("notes.txt"), "inspect-only")?;
    let recv = start_turn(&app, &id, json!({"text":"/plan 检查项目"})).await?;
    let (socket, _) = receive(&listener)?;
    respond(
        socket,
        json!({"content":"Plan:\n1. 暂定的实施步骤","tool_calls":[{
            "index":0,"id":"inspect","type":"function",
            "function":{"name":"read","arguments":json!({"path":"notes.txt"}).to_string()}
        }]}),
    )?;
    let (socket, request) = receive(&listener)?;
    let result = request["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(result["tool_call_id"], "inspect");
    assert!(result["content"].to_string().contains("inspect-only"));
    respond(socket, json!({"content":"还需要用户提供更多信息。"}))?;
    finish_turn(recv).await?;
    drop(app);

    let app = Arc::new(gcode_core::Application::open(&dir.0)?);
    let saved = gcode_coding_agent::Run::restore_progress(&app.sessions.snapshot(&id)?)?;
    assert_eq!(saved.mode(), PlanMode::Explore);
    assert!(saved.steps().is_empty());
    let error = start_turn(&app, &id, json!({"text":"/plan confirm"}))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    assert!(error.to_string().contains("No proposed plan"));
    listener.set_nonblocking(true)?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_final_completion_exits_plan_across_reopen() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let recv = start_turn(&app, &id, json!({"text":"/plan 检查项目"})).await?;
    let (socket, _) = receive(&listener)?;
    respond(
        socket,
        json!({"content":"Plan:\n1. 检查项目文件\n2. 写入验证结果"}),
    )?;
    finish_turn(recv).await?;

    let recv = start_turn(&app, &id, json!({"text":"/plan confirm"})).await?;
    let (socket, _) = receive(&listener)?;
    respond(
        socket,
        json!({"content":"[DONE:1]\nAll steps complete","tool_calls":[{
            "index":0,"id":"save_result","type":"function",
            "function":{"name":"write","arguments":json!({"path":"result.txt","content":"verified"}).to_string()}
        }]}),
    )?;
    let (socket, request) = receive(&listener)?;
    let system = request["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("[EXECUTING PLAN"));
    assert!(system.contains("2. 写入验证结果"));
    assert!(!system.contains("1. 检查项目文件"));
    assert_eq!(
        std::fs::read_to_string(dir.0.join("result.txt"))?,
        "verified"
    );
    respond(socket, json!({"content":"All steps complete"}))?;
    finish_turn(recv).await?;
    drop(app);

    let app = Arc::new(gcode_core::Application::open(&dir.0)?);
    let saved = gcode_coding_agent::Run::restore_progress(&app.sessions.snapshot(&id)?)?;
    assert_eq!(saved.mode(), PlanMode::Normal);
    assert_eq!(saved.steps().len(), 2);
    assert!(saved.steps().iter().all(|step| step.completed));
    let recv = start_turn(&app, &id, json!({"text":"普通追问"})).await?;
    let (socket, request) = receive(&listener)?;
    let system = request["messages"][0]["content"].as_str().unwrap();
    for marker in [
        "[PLAN MODE ACTIVE]",
        "[EXECUTING PLAN",
        "[DONE:n]",
        "2. 写入验证结果",
    ] {
        assert!(!system.contains(marker), "{marker}");
    }
    respond(socket, json!({"content":"收到。"}))?;
    finish_turn(recv).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_plan_is_local_and_keeps_internal_todos() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut session = app.sessions.create(&dir.0)?;
    let id = session.header().id.clone();
    let mut progress = gcode_coding_agent::Run::restore_progress(&session)?;
    progress
        .todo(&json!({"action":"add","text":"检查文档"}))
        .map_err(io::Error::other)?;
    session.append(gcode_sessions::Body::Custom {
        custom_type: "gcode.progress".into(),
        data: serde_json::to_value(&progress)?,
    })?;
    drop(session);
    let app = Arc::new(app);
    plan_turn(
        &app,
        &id,
        &listener,
        json!({"text":"/plan 检查项目"}),
        false,
    )
    .await?;
    let before = app.sessions.snapshot(&id)?.entries().len();
    let path = format!("/api/session/{id}/prompt");
    let cancel = json!({"id":"cancel-original","text":"/plan 取消"});
    for _ in 0..2 {
        app.prompt("POST", &path, &cancel, |_, _| {})
            .await
            .unwrap()?;
    }
    listener.set_nonblocking(true)?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    drop(app);
    let app = Arc::new(gcode_core::Application::open(&dir.0)?);
    let saved = app.sessions.snapshot(&id)?;
    assert_eq!(saved.entries().len(), before + 1);
    assert_eq!(gcode_coding_agent::Run::restore_progress(&saved)?, progress);
    assert!(!dir.0.join("approved.txt").exists());
    plan_turn(&app, &id, &listener, json!({"text":"/plan 新计划"}), false).await?;
    app.prompt("POST", &path, &cancel, |_, _| {})
        .await
        .unwrap()?;
    assert!(
        !gcode_coding_agent::Run::restore_progress(&app.sessions.snapshot(&id)?)?
            .allows_tool("write")
    );
    let command = format!("/api/session/{id}/command");
    app.prompt(
        "POST",
        &command,
        &json!({"name":"plan","text":"cancel"}),
        |_, _| {},
    )
    .await
    .unwrap()?;
    assert_eq!(
        gcode_coding_agent::Run::restore_progress(&app.sessions.snapshot(&id)?)?,
        progress
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn selecting_plan_reply_preserves_its_steps_and_only_its_own_usage() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    plan_turn(
        &app,
        &id,
        &listener,
        json!({"text":"/plan 检查项目"}),
        false,
    )
    .await?;
    let source = app.sessions.snapshot(&id)?;
    let reply = source
        .branch()
        .into_iter()
        .find(|e| {
            matches!(
                &e.body, gcode_sessions::Body::Message { message } if message["role"] == "assistant"
            )
        })
        .unwrap()
        .id
        .clone();
    let route = |action: &str, body| {
        app.sessions
            .route("POST", &format!("/api/session/{id}/{action}"), &body)
            .unwrap()
    };
    plan_turn(&app, &id, &listener, json!({"text":"继续检查"}), false).await?;
    let copy = route("fork", json!({"entryID":reply,"position":"at"}))?;
    let copied_id = copy["id"].as_str().unwrap();
    route("branch", json!({"entryID":reply}))?;
    for sid in [copied_id, &id] {
        let session = app.sessions.snapshot(sid)?;
        let progress = gcode_coding_agent::Run::restore_progress(&session)?;
        assert_eq!(progress.steps().len(), 1);
        assert!(!progress.allows_tool("write"));
        assert_eq!(session.branch().iter().filter(|e| matches!(
            &e.body, gcode_sessions::Body::Custom { custom_type, .. } if custom_type == "gcode.usage"
        )).count(), 1);
    }
    assert!(!dir.0.join("approved.txt").exists());
    plan_turn(
        &app,
        copied_id,
        &listener,
        json!({"text":"/plan confirm"}),
        true,
    )
    .await?;
    assert_eq!(
        std::fs::read_to_string(dir.0.join("approved.txt"))?,
        "approved"
    );
    assert!(
        !gcode_coding_agent::Run::restore_progress(&app.sessions.snapshot(&id)?)?
            .allows_tool("edit")
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn explicit_plan_and_confirmation_survive_structured_skill_expansion() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    app.skill_request("POST","/api/config/skills/review",&json!({"scope":"user","description":"Code review","instructions":"Review the current files."})).unwrap()?;
    let route = "/api/config/commands/plan/instructions";
    let default = app.skill_request("GET", route, &Value::Null).unwrap()?;
    assert_eq!(default["overridden"], false);
    for bad in [json!("   "), json!(123), json!("x".repeat(20_001))] {
        assert!(app
            .skill_request("PUT", route, &json!({"text":bad}))
            .unwrap()
            .is_err());
    }
    let saved = app
        .skill_request("PUT", route, &json!({"text":"先列出待验证的假设"}))
        .unwrap()?;
    assert_eq!(saved["overridden"], true);
    assert_eq!(
        app.skill_request("GET", route, &Value::Null).unwrap()?,
        saved
    );
    let with_skill = |text: &str| json!({"text":text,"skills":[{"id":"review"}]});
    let (request, system) =
        plan_turn(&app, &id, &listener, with_skill("/plan 检查项目"), false).await?;
    assert!(request.contains("Review the current files."));
    assert!(request.contains("检查项目"));
    assert!(!request.contains("先列出待验证的假设"));
    assert!(system.contains("先列出待验证的假设"));
    assert!(system.contains("Plan:"));
    assert!(!system.contains(gcode_progress::PLAN_INSTRUCTIONS));
    assert_eq!(
        app.skill_request("DELETE", route, &Value::Null).unwrap()?,
        default
    );
    let (request, system) =
        plan_turn(&app, &id, &listener, with_skill("/plan confirm"), true).await?;
    assert!(request.contains("Review the current files."));
    assert!(!system.contains("先列出待验证的假设"));
    assert!(system.contains("[DONE:n]"));
    assert_eq!(
        std::fs::read_to_string(dir.0.join("approved.txt"))?,
        "approved"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn expanded_template_cannot_confirm_plan_on_behalf_of_user() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    app.skill_request(
        "POST",
        "/api/config/commands/review",
        &json!({"scope":"user","template":"/plan confirm"}),
    )
    .unwrap()?;
    plan_turn(
        &app,
        &id,
        &listener,
        json!({"text":"/plan 检查项目"}),
        false,
    )
    .await?;
    let (expanded, _) = plan_turn(
        &app,
        &id,
        &listener,
        json!({"name":"review","text":""}),
        false,
    )
    .await?;
    assert!(expanded.contains("/plan confirm"));
    let path = dir.0.join("approved.txt");
    assert!(!path.try_exists()?);
    plan_turn(&app, &id, &listener, json!({"text":"/plan confirm"}), true).await?;
    assert_eq!(std::fs::read_to_string(path)?, "approved");
    Ok(())
}
