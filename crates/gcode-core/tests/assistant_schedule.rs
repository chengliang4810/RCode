#![cfg(any(windows, target_os = "macos"))]
mod common;
use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{io, net::TcpListener, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::timeout};

fn offers_schedule(req: &Value) -> bool {
    req["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|tool| tool["function"]["name"] == "schedule_task")
}

async fn schedule(
    app: &Arc<Application>,
    listener: &TcpListener,
    assistant: &str,
    turn: &str,
    args: Value,
    changed: bool,
) -> io::Result<String> {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let ack = app
        .assistant(
            "POST",
            &format!("/api/gcode/assistants/{assistant}/messages"),
            &json!({"messageID":turn,"parts":[{"type":"text","text":turn}]}),
            move |_, event| {
                let _ = tx.send(event);
            },
        )
        .await
        .unwrap()?;
    assert_eq!(ack["admitted"], true);
    let socket = listener.try_clone()?;
    let call = format!("call_{turn}");
    let result = tokio::task::spawn_blocking(move || -> io::Result<String> {
        let (stream, req) = receive(&socket)?;
        assert!(offers_schedule(&req));
        let tool = req["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["function"]["name"] == "schedule_task")
            .unwrap();
        let fields = &tool["function"]["parameters"]["properties"]["schedule"]["properties"];
        assert!(fields["kind"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("interval")));
        assert_eq!(fields["seconds"]["minimum"], 60);
        assert_eq!(fields["seconds"]["maximum"], 366 * 86400);
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":call,"type":"function",
            "function":{"name":"schedule_task","arguments":args.to_string()}}]}),
        )?;
        let (stream, req) = receive(&socket)?;
        let last = req["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(last["role"], "tool");
        assert_eq!(last["tool_call_id"], call);
        respond(stream, json!({"content":"完成"}))?;
        Ok(last["content"].as_str().unwrap().to_owned())
    })
    .await??;
    timeout(Duration::from_secs(5), async {
        let mut changes = 0;
        while let Some(event) = rx.recv().await {
            match event {
                Event::ScheduledTasksChanged(project) => {
                    assert_eq!(project, "p");
                    changes += 1;
                }
                Event::Contact {
                    assistant: owner,
                    turn: finished,
                    started: false,
                } => {
                    assert_eq!(owner, assistant);
                    assert_eq!(finished, turn);
                    assert_eq!(changes, usize::from(changed));
                    while Arc::strong_count(app) > 1 {
                        tokio::task::yield_now().await;
                    }
                    return;
                }
                _ => {}
            }
        }
        panic!("assistant did not finish {turn}")
    })
    .await?;
    Ok(result)
}

#[tokio::test]
async fn assistant_schedules_persist_and_are_scoped_to_their_owner() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    app.settings("PATCH", &json!({"projects":[{"id":"p","path":dir.0}]}))?;
    let app = Arc::new(app);
    let mut ids = Vec::new();
    for name in ["甲", "乙"] {
        let bot = app
            .assistant(
                "POST",
                "/api/gcode/assistants",
                &json!({"name":name,"providerID":"connection","modelID":"vendor/model"}),
                |_, _| {},
            )
            .await
            .unwrap()?;
        ids.push(bot["id"].as_str().unwrap().to_owned());
    }
    assert_ne!(ids[0], ids[1]);
    let create = json!({"action":"create","projectID":"p","name":"例行检查","enabled":false,
        "schedule":{"kind":"daily","times":["09:00"],"timezone":"UTC"},"prompt":"检查变更"});
    let created: Value =
        serde_json::from_str(&schedule(&app, &listener, &ids[0], "create", create, true).await?)?;
    assert_eq!(created["projectID"], "p");
    let task = created["taskID"].as_str().unwrap();
    assert!(!task.is_empty());
    assert_eq!(created["task"]["id"], task);
    assert_eq!(created["task"]["execution"]["assistantID"], ids[0]);
    assert_eq!(created["task"]["enabled"], false);
    drop(app);
    let app = Arc::new(Application::open(&dir.0)?);
    let list = json!({"action":"list"});
    let visible: Value = serde_json::from_str(
        &schedule(&app, &listener, &ids[0], "list", list.clone(), false).await?,
    )?;
    assert_eq!(visible["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(visible["tasks"][0]["task"]["id"], task);
    assert_eq!(visible["tasks"][0]["projectID"], "p");
    assert_eq!(visible["tasks"][0]["taskID"], task);
    let update =
        json!({"action":"update","projectID":"p","taskID":task,"name":"复核","prompt":"复核变更"});
    let updated: Value = serde_json::from_str(
        &schedule(&app, &listener, &ids[0], "update", update.clone(), true).await?,
    )?;
    assert_eq!(updated["projectID"], "p");
    assert_eq!(updated["taskID"], task);
    assert_eq!(updated["task"]["name"], "复核");
    let hidden: Value =
        serde_json::from_str(&schedule(&app, &listener, &ids[1], "hidden", list, false).await?)?;
    assert_eq!(hidden["tasks"], json!([]));
    let mut forbidden = update;
    forbidden["name"] = json!("越权改名");
    let denied = schedule(&app, &listener, &ids[1], "denied", forbidden, false).await?;
    assert!(denied.contains("scheduled task not found"));
    assert!(!denied.contains("复核变更"));
    drop(app);
    let app = Application::open(&dir.0)?;
    let saved = app
        .schedule_route("GET", "/api/projects/p/scheduled-tasks", &Value::Null)
        .unwrap()?;
    assert_eq!(saved["tasks"].as_array().unwrap().len(), 1);
    let row = &saved["tasks"][0];
    assert_eq!(row["id"], task);
    assert_eq!(row["name"], "复核");
    assert_eq!(row["execution"]["assistantID"], ids[0]);
    assert_eq!(row["execution"]["prompt"], "复核变更");
    assert_eq!(row["schedule"]["times"], json!(["09:00"]));
    Ok(())
}

#[tokio::test]
async fn ordinary_coding_request_has_no_assistant_scheduler() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let app = Arc::new(app);
    let (tx, mut rx) = mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{id}/prompt"),
        &json!({"id":"msg_regular","text":"检查当前目录"}),
        move |_, e| {
            if let Event::Finished { error, cancelled } = e {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, req) = receive(&listener)?;
        assert!(!req["tools"].as_array().unwrap().is_empty());
        assert!(!offers_schedule(&req));
        respond(stream, json!({"content":"完成"}))
    })
    .await??;
    assert_eq!(
        timeout(Duration::from_secs(5), rx.recv()).await?,
        Some((None, false))
    );
    Ok(())
}

#[tokio::test]
async fn interval_schedule_roundtrips_and_pauses_without_resetting_its_cadence() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    app.settings("PATCH", &json!({"projects":[{"id":"p","path":dir.0}]}))?;
    let app = Arc::new(app);
    let bot = app
        .assistant(
            "POST",
            "/api/gcode/assistants",
            &json!({"name":"巡检","providerID":"connection","modelID":"vendor/model"}),
            |_, _| {},
        )
        .await
        .unwrap()?;
    let owner = bot["id"].as_str().unwrap();
    let create = json!({"action":"create","projectID":"p","name":"巡检","prompt":"检查","schedule":{"kind":"interval","seconds":60,"timezone":"UTC"}});
    let result: Value =
        serde_json::from_str(&schedule(&app, &listener, owner, "interval", create, true).await?)?;
    let task = &result["taskID"];
    assert_eq!(result["task"]["schedule"]["seconds"], 60);
    assert!(result["task"]["state"]["nextRunAt"].is_number());
    let mut update = json!({"action":"update","projectID":"p","taskID":task,"schedule":{"kind":"interval","seconds":366*86400,"timezone":"UTC"}});
    let changed: Value = serde_json::from_str(
        &schedule(&app, &listener, owner, "cadence", update.clone(), true).await?,
    )?;
    assert_eq!(changed["task"]["schedule"], update["schedule"]);
    for bad in [json!(59), json!(366 * 86400 + 1), json!(61.5), Value::Null] {
        update["schedule"]["seconds"] = bad;
        assert!(app.assistant_schedule(owner, &update).is_err());
    }
    let pause = json!({"action":"update","projectID":"p","taskID":task,"enabled":false});
    let paused: Value =
        serde_json::from_str(&schedule(&app, &listener, owner, "pause", pause, true).await?)?;
    assert_eq!(paused["task"]["enabled"], false);
    assert!(paused["task"]["state"]["nextRunAt"].is_null());
    drop(app);
    let reopened = Application::open(&dir.0)?;
    let saved = reopened.assistant_schedule(owner, &json!({"action":"list"}))?;
    let row = &saved["tasks"][0]["task"];
    assert_eq!(row["enabled"], false);
    assert_eq!(row["schedule"], changed["task"]["schedule"]);
    assert_eq!(row["execution"], result["task"]["execution"]);
    Ok(())
}

#[tokio::test]
async fn bot_background_task_returns_to_its_conversation_once() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    app.settings("PATCH", &json!({"projects":[{"id":"p","path":dir.0}]}))?;
    let app = Arc::new(app);
    let bot=app.assistant("POST","/api/gcode/assistants",&json!({"name":"巡检","providerID":"connection","modelID":"vendor/model","defaultPrompt":"核对验证证据"}),|_,_|{}).await.unwrap()?;
    let id = bot["id"].as_str().unwrap();
    let args = json!({"action":"start","name":"晚间复查","projectID":"p","prompt":"检查待办"});
    let receipt = app.assistant_schedule(id, &args)?;
    assert_eq!(receipt["status"], "queued");
    assert!(app.assistant_schedule(id, &args).is_err());
    let job = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
    assert_eq!(receipt["runID"], job.run.id);
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, req) = receive(&listener)?;
        assert!(req["messages"].to_string().contains("核对验证证据"));
        assert!(!offers_schedule(&req));
        respond(stream, json!({"content":"已核对 3 项，1 项待确认"}))
    });
    app.dispatch(job, |_| {}).await?;
    worker.await??;
    drop(app);
    let app = Arc::new(Application::open(&dir.0)?);
    for _ in 0..2 {
        let page = app
            .assistant(
                "GET",
                &format!("/api/gcode/assistants/{id}/contact/messages"),
                &Value::Null,
                |_, _| {},
            )
            .await
            .unwrap()?;
        assert_eq!(page["messages"].as_array().unwrap().len(), 1);
        let card = &page["messages"][0]["parts"][1];
        assert_eq!(card["cardType"], "session");
        assert_eq!(card["status"], "complete");
        assert!(card["sessionID"].is_string());
        assert_eq!(
            page["messages"][0]["text"],
            "**晚间复查**\n\n已核对 3 项，1 项待确认"
        );
    }
    // A removed project must fail before inference, and the Bot must report the failure.
    app.assistant_schedule(id, &args)?;
    let stale = timeout(Duration::from_secs(2), app.next_dispatch()).await??;
    app.settings("PATCH", &json!({"projects":[]}))?;
    assert!(app.dispatch(stale, |_| {}).await.is_err());
    let page = app
        .assistant(
            "GET",
            &format!("/api/gcode/assistants/{id}/contact/messages"),
            &Value::Null,
            |_, _| {},
        )
        .await
        .unwrap()?;
    let rows = page["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows[1]["text"].as_str().unwrap().contains("失败"));
    assert_eq!(app.contact_generation(id)?, 1);
    Ok(())
}
