#![cfg(any(windows, target_os = "macos"))]

#[allow(dead_code)]
mod common;

use common::Project;
use gcode_ai::{settings::Credential, Message};
use gcode_coding_agent::Event;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{env, io, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::timeout};

async fn send(app: &Arc<Application>, bot: &Value, action: &str, text: &str) -> io::Result<()> {
    let id = bot["id"].as_str().unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let ack = app
        .assistant(
            "POST",
            &format!("/api/gcode/assistants/{id}/messages"),
            &json!({"messageID":action,"parts":[{"type":"text","text":text}]}),
            move |_, event| {
                if let Event::Contact {
                    started: false,
                    turn,
                    ..
                } = event
                {
                    let _ = tx.send(turn);
                }
            },
        )
        .await
        .unwrap()?;
    assert_eq!(ack["admitted"], true);
    assert_eq!(
        timeout(Duration::from_secs(240), rx.recv())
            .await
            .map_err(io::Error::other)?
            .as_deref(),
        Some(action)
    );
    Ok(())
}

#[tokio::test]
#[ignore = "requires a loopback OpenAI Chat server with tool calling"]
async fn live_assistant_schedule_task() -> Result<(), Box<dyn std::error::Error>> {
    let url = url::Url::parse(&env::var("GCODE_TEST_URL")?)?;
    assert!(matches!(url.host_str(), Some("127.0.0.1" | "[::1]")));
    let model = env::var("GCODE_TEST_MODEL")?;
    let (dir, app, _listener) = Project::open()?;
    let app = Arc::new(app);
    let mut provider = app.models()?.connections().next().unwrap().clone();
    provider.base_url = url.to_string();
    provider.models[0].id = model.clone();
    app.models()?
        .save(provider, Credential::Clear)
        .map_err(io::Error::other)?;
    let project = dir.0.join("Project");
    std::fs::create_dir(&project)?;
    app.settings("PATCH",&json!({"projects":[{"id":"demo","path":project,"defaultModel":format!("connection/{model}")}]}))?;
    let bot = app
        .assistant(
            "POST",
            "/api/gcode/assistants",
            &json!({"name":"日程助理","providerID":"connection","modelID":model}),
            |_, _| {},
        )
        .await
        .unwrap()?;
    let repo = gcode_sessions::Repository::open(&dir.0.join(".gcode"))?.namespace("assistants")?;
    let mut task_id = String::new();
    let turns = [
        ("create",r#"请调用 schedule_task 创建并启用一个定时任务，projectID 为 demo，名称为 DailyCheck，prompt 为 Check build，schedule 使用 {"kind":"daily","times":["12:00"],"timezone":"UTC"}。成功后简短回复。"#),
        ("list","请调用 schedule_task 的 list 查询现有定时任务，回复任务名称和 ID。"),
        ("update","请调用 schedule_task 的 update 暂停刚才查询到的 DailyCheck 任务，设置 enabled 为 false，保留其他内容。"),
    ];
    for (action, text) in turns {
        send(&app, &bot, action, text).await?;
        let session = repo.snapshot(bot["sessionID"].as_str().unwrap())?;
        let history = gcode_sessions::history::history(&session)?;
        let start = history
            .iter()
            .rposition(|m| matches!(m, Message::User { .. }))
            .unwrap();
        let turn = &history[start..];
        let call = turn
            .iter()
            .filter_map(|m| match m {
                Message::Assistant(reply) => Some(&reply.calls),
                _ => None,
            })
            .flatten()
            .find(|c| c.name == "schedule_task" && c.arguments["action"] == action)
            .unwrap_or_else(|| panic!("missing {action}: {turn:?}"));
        let content = turn
            .iter()
            .find_map(|message| match message {
                Message::ToolResult {
                    id,
                    content,
                    is_error: false,
                    ..
                } if id == &call.id => Some(content),
                _ => None,
            })
            .unwrap_or_else(|| panic!("failed {action}: {turn:?}"));
        let result: Value = serde_json::from_str(content)?;
        let page = app
            .schedule_route("GET", "/api/gcode/scheduled-tasks", &Value::Null)
            .unwrap()?;
        let rows = page["tasks"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["projectId"], "demo");
        let task = &rows[0]["task"];
        let reported = if action == "list" {
            &result["tasks"][0]
        } else {
            &result
        };
        assert_eq!(reported["projectID"], "demo");
        assert_eq!(reported["taskID"], task["id"]);
        assert_eq!(reported["task"]["id"], task["id"]);
        assert_eq!(task["execution"]["assistantID"], bot["id"]);
        assert_eq!(task["name"], "DailyCheck");
        assert_eq!(task["enabled"], action != "update");
        assert_eq!(task["schedule"]["kind"], "daily");
        assert_eq!(task["schedule"]["times"], json!(["12:00"]));
        if action == "create" {
            task_id = task["id"].as_str().unwrap().to_owned();
        }
        assert!(!task_id.is_empty());
        assert_eq!(task["id"], task_id);
        eprintln!("schedule_task {action} verified");
    }
    Ok(())
}
