mod common;
use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{io, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::timeout};

struct Client {
    app: Arc<Application>,
    id: String,
    events: mpsc::UnboundedSender<Event>,
}
impl Client {
    async fn call(&self, method: &str, action: &str, body: Value) -> io::Result<Value> {
        let path = if action == "active" {
            "/api/session/active".to_owned()
        } else {
            format!("/api/session/{}/{action}?directory=workspace", self.id)
        };
        let events = self.events.clone();
        self.app
            .prompt(method, &path, &body, move |_, event| {
                let _ = events.send(event);
            })
            .await
            .unwrap()
    }
}
async fn finished(
    rx: &mut mpsc::UnboundedReceiver<Event>,
    cancel: bool,
) -> io::Result<Vec<String>> {
    timeout(Duration::from_secs(8), async {
        let mut ids = Vec::new();
        loop {
            match rx.recv().await.unwrap() {
                Event::Finished { error, cancelled } => {
                    assert_eq!(cancel, cancelled);
                    assert_eq!(error, None);
                    return ids;
                }
                Event::Delivered(id) => ids.push(id),
                _ => {}
            }
        }
    })
    .await
    .map_err(io::Error::other)
}

#[tokio::test]
async fn ponytail_mode_survives_restart_and_applies_once_to_children_and_continuations(
) -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let root = dir.0.join(".gcode");
    let skill = root.join("ponytail/skills/ponytail");
    std::fs::create_dir_all(&skill)?;
    let guidance = if let Some(upstream) = std::env::var_os("GCODE_CONTEXT_UPSTREAM") {
        let source = std::path::PathBuf::from(upstream)
            .join(gcode_context::hooks::PONYTAIL_COMMIT)
            .join("skills/ponytail/SKILL.md");
        std::fs::copy(&source, skill.join("SKILL.md"))?;
        gcode_context::read_definition(&source)?.1
    } else {
        std::fs::write(skill.join("SKILL.md"), "Ponytail integration guidance")?;
        "Ponytail integration guidance".to_string()
    };
    std::fs::write(
        root.join("hooks.json"),
        r#"{"ponytail":{"enabled":true},"hooks":[{"name":"resume","events":["resume"],"command":"echo resumed-hook-context","timeout":"20s"}]}"#,
    )?;
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let (events, mut rx) = mpsc::unbounded_channel();
    let mut client = Client {
        app: Arc::new(app),
        id,
        events,
    };
    assert_eq!(
        client.call("GET", "ponytail", Value::Null).await?,
        json!({"mode":""})
    );
    assert!(client
        .call("PUT", "ponytail", json!({"mode":"wrong"}))
        .await
        .is_err());
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        for (index, mode) in [
            "", "full", "full", "full", "full", "lite", "ultra", "", "", "",
        ]
        .into_iter()
        .enumerate()
        {
            let (stream, req) = receive(&listener)?;
            let system = req["messages"][0]["content"].as_str().unwrap();
            let count = usize::from(!mode.is_empty());
            assert_eq!(
                system.matches("<ponytail mode=").count(),
                count,
                "request {index}"
            );
            assert_eq!(system.matches(guidance.trim()).count(), count);
            assert_eq!(
                system.contains("resumed-hook-context"),
                matches!(index, 1 | 4..=8)
            );
            if count != 0 {
                assert!(system.contains(&format!("<ponytail mode=\"{mode}\">")));
            }
            if index == 1 {
                let tasks = json!({"tasks":[{"prompt":"child prompt"}]});
                respond(
                    stream,
                    json!({"tool_calls":[{"index":0,"id":"delegate","type":"function",
                    "function":{"name":"subagent","arguments":tasks.to_string()}}]}),
                )?;
            } else {
                if index == 2 {
                    assert_eq!(req["messages"][1]["content"][0]["text"], "child prompt");
                }
                respond(stream, json!({"content":"done"}))?;
            }
        }
        Ok(())
    });
    for (turn, mode) in ["", "full", "full", "lite", "ultra", "", "", "full"]
        .into_iter()
        .enumerate()
    {
        if turn == 7 {
            std::fs::write(root.join("hooks.json"), r#"{"ponytail":{"enabled":false}}"#)?;
        }
        if turn == 2 || turn == 6 {
            drop(client.app);
            client.app = Arc::new(Application::open(&dir.0)?);
        } else if turn > 0 {
            assert_eq!(
                client.call("PUT", "ponytail", json!({"mode":mode})).await?,
                json!({"mode":mode})
            );
        }
        assert_eq!(
            client.call("GET", "ponytail", Value::Null).await?,
            json!({"mode":mode})
        );
        client
            .call(
                "POST",
                "prompt",
                json!({"id":format!("msg_pony_{turn}"),"text":"review"}),
            )
            .await?;
        finished(&mut rx, false).await?;
    }
    worker.await??;
    Ok(())
}

#[tokio::test]
async fn agent_written_memories_survive_restart_without_crossing_project_boundaries(
) -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let project = dir.0.join("项目甲");
    let other = dir.0.join("项目乙");
    std::fs::create_dir(&project)?;
    std::fs::create_dir(&other)?;
    std::fs::write(dir.0.join(".gcode/AGENTS.md"), "GLOBAL_RULE")?;
    std::fs::write(project.join("AGENTS.md"), "PROJECT_RULE")?;
    std::fs::write(other.join("AGENTS.md"), "IGNORED_RULE")?;
    std::fs::write(other.join("AGENTS.override.md"), "OTHER_RULE")?;
    app.role_request(
        "POST",
        "/api/config/agents/with-rules",
        &json!({"scope":"user","native":{"loadProjectAgents":true}}),
    )
    .unwrap()?;
    app.role_request(
        "POST",
        "/api/config/agents/without-rules",
        &json!({"scope":"user","native":{"loadProjectAgents":false}}),
    )
    .unwrap()?;
    let alternate = other.clone();
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, req) = receive(&listener)?;
        let system = req["messages"][0]["content"].as_str().unwrap();
        let calls = [
            ("Global index: ", "语言偏好中文"),
            ("Project index: ", "项目甲使用离线构建"),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (label, content))| {
            let path = system
                .lines()
                .find_map(|line| line.strip_prefix(label))
                .unwrap();
            assert!(std::path::Path::new(path).is_absolute());
            let args = json!({"path":path,"content":content});
            json!({"index":index,"id":format!("memory{index}"),"type":"function","function":{
                "name":"write","arguments":args.to_string()
            }})
        })
        .collect::<Vec<_>>();
        respond(stream, json!({"tool_calls":calls}))?;
        let (stream, req) = receive(&listener)?;
        let refreshed = req["messages"][0]["content"].as_str().unwrap();
        assert!(refreshed.contains("项目甲使用离线构建"));
        assert!(!refreshed.contains("index does not exist yet"));
        assert_eq!(
            req["messages"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|msg| msg["role"] == "tool")
                .count(),
            2
        );
        assert!(refreshed.contains("GLOBAL_RULE") && refreshed.contains("PROJECT_RULE"));
        let path = refreshed
            .lines()
            .find_map(|line| line.strip_prefix("Project index: "))
            .unwrap();
        let edit = json!({"path":path,"edits":[{"oldText":"项目甲使用离线构建","newText":"项目甲使用离线构建并校验"}]});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"revise","type":"function",
            "function":{"name":"edit","arguments":edit.to_string()}}]}),
        )?;
        let (stream, revised) = receive(&listener)?;
        assert!(revised["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("项目甲使用离线构建并校验"));
        assert!(!revised["tools"].to_string().contains("load_project_agents"));
        assert!(!revised["tools"].to_string().contains("loadProjectAgents"));
        let tasks = json!({"tasks":[
            {"prompt":"default"},
            {"prompt":"local","agent":"with-rules"},
            {"prompt":"other","directory":alternate,"agent":"with-rules"},
            {"prompt":"other-off","directory":alternate,"agent":"without-rules"}
        ]});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"review","type":"function",
            "function":{"name":"subagent","arguments":tasks.to_string()}}]}),
        )?;
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..4 {
            let (child, request) = receive(&listener)?;
            assert_eq!(request["messages"].as_array().unwrap().len(), 2);
            let task = request["messages"][1]["content"][0]["text"]
                .as_str()
                .unwrap();
            assert!(seen.insert(task.to_owned()));
            let system = request["messages"][0]["content"].as_str().unwrap();
            assert!(system.contains("GLOBAL_RULE"));
            assert_eq!(system.contains("PROJECT_RULE"), task == "local");
            assert_eq!(system.contains("OTHER_RULE"), task == "other");
            for forbidden in [
                "IGNORED_RULE",
                "<memory>",
                "语言偏好中文",
                "项目甲使用离线构建",
            ] {
                assert!(!system.contains(forbidden));
            }
            respond(child, json!({"content":"已核对"}))?;
        }
        let (stream, parent) = receive(&listener)?;
        let updated = parent["messages"][0]["content"].as_str().unwrap();
        assert!(updated.contains("项目甲使用离线构建并校验"));
        assert_eq!(updated.matches("<memory>").count(), 1);
        respond(stream, json!({"content":"保存完成"}))?;
        for same in [true, false] {
            let (stream, req) = receive(&listener)?;
            let system = req["messages"][0]["content"].as_str().unwrap();
            assert!(system.contains("语言偏好中文"));
            assert_eq!(system.contains("项目甲使用离线构建"), same);
            assert_eq!(system.contains("项目甲使用离线构建并校验"), same);
            assert!(!req["messages"].to_string().contains("保存完成"));
            respond(stream, json!({"content":"完成"}))?;
        }
        Ok(())
    });
    let mut app = Arc::new(app);
    for (i, cwd) in [&project, &project, &other].into_iter().enumerate() {
        if i == 1 {
            drop(app);
            app = Arc::new(Application::open(&dir.0)?);
        }
        let (events, mut rx) = mpsc::unbounded_channel();
        let id = app.sessions.create(cwd)?.header().id.clone();
        let client = Client {
            app: app.clone(),
            id,
            events,
        };
        client
            .call(
                "POST",
                "prompt",
                json!({"id":format!("msg_{i}"),"text":"检查长期记忆"}),
            )
            .await?;
        finished(&mut rx, false).await?;
    }
    worker.await??;
    let files = app.log_locations()?;
    assert_eq!(files.len(), 1);
    let content = std::fs::read_to_string(&files[0])?;
    assert_eq!(content.matches("Started").count(), 2);
    assert_eq!(content.matches("ManualCompleted").count(), 3);
    assert!(!content.contains("长期记忆"));
    assert!(!content.contains("项目甲"));
    Ok(())
}

#[tokio::test]
async fn native_prompts_use_stable_ids_and_prioritize_steering() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let client = Client {
        app: Arc::new(app),
        id,
        events,
    };
    let mut queued = json!({"id":"msg_b","text":"msg_b","delivery":"queue",
                            "requireRunning":true,"expectedRunID":"expired"});
    let refused = client
        .call("POST", "prompt", queued.clone())
        .await
        .unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::WouldBlock);
    assert!(client
        .app
        .sessions
        .snapshot(&client.id)?
        .entries()
        .iter()
        .all(|entry| entry.id != "msg_b"));
    let first = json!({"id":"msg_a","text":"第一轮"});
    let admitted = client.call("POST", "prompt", first.clone()).await?;
    assert_eq!(admitted["delivery"], "steer");
    assert_eq!(admitted["sessionID"], client.id);
    assert_eq!(
        client.call("GET", "active", Value::Null).await?[&client.id]["type"],
        "running"
    );
    let run = client.call("GET", "active", Value::Null).await?[&client.id]["runID"].clone();
    queued["expectedRunID"] = run.clone();
    let accepted = client.call("POST", "prompt", queued.clone()).await?;
    assert_eq!(accepted["delivery"], "queue");
    assert!(accepted["payload"].get("requireRunning").is_none());
    assert!(accepted["payload"].get("expectedRunID").is_none());
    assert_eq!(client.call("POST", "prompt", queued).await?, accepted);
    for id in ["msg_c", "msg_d", "msg_b"] {
        client
            .call(
                "POST",
                "prompt",
                json!({"id":id,"text":id,"delivery":"queue"}),
            )
            .await?;
    }
    client
        .call("PATCH", "inbox/msg_c", json!({"delivery":"steer"}))
        .await?;
    client.call("DELETE", "inbox/msg_d", Value::Null).await?;
    let inbox = client.call("GET", "inbox", Value::Null).await?;
    assert_eq!(inbox.as_array().unwrap().len(), 2);
    assert_eq!(inbox[1]["payload"]["text"], "msg_c");
    let retry = client
        .call(
            "POST",
            "prompt",
            json!({"id":"msg_c","text":"msg_c","delivery":"queue"}),
        )
        .await?;
    assert_eq!(retry, inbox[1]);
    let tail = json!({"id":"msg_e","text":"msg_e","delivery":"queue"});
    client.call("POST", "prompt", tail).await?;
    let order = json!({"expectedIDs":["msg_b","msg_e"],"activeID":"msg_e","overID":"msg_b"});
    client.call("PATCH", "inbox", order.clone()).await?;
    let current = client.call("GET", "inbox", Value::Null).await?;
    assert_eq!(current[0]["id"], "msg_e");
    assert_eq!(current[1], inbox[1]);
    assert_eq!(current[2], inbox[0]);
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        for expected in ["第一轮", "msg_c", "msg_e", "msg_b"] {
            let (stream, req) = receive(&listener)?;
            assert!(
                req["messages"].as_array().unwrap().last().unwrap()["content"]
                    .to_string()
                    .contains(expected)
            );
            respond(stream, json!({"content":"结束"}))?;
        }
        Ok(())
    });
    assert_eq!(
        finished(&mut rx, false).await?,
        ["msg_a", "msg_c", "msg_e", "msg_b"]
    );
    assert_eq!(
        client
            .call("PATCH", "inbox", order)
            .await
            .unwrap_err()
            .kind(),
        io::ErrorKind::WouldBlock
    );
    server.await??;
    assert_eq!(client.call("GET", "active", Value::Null).await?, json!({}));
    let entries = client.app.sessions.snapshot(&client.id)?.entries().len();
    for name in ["goal", "custom"] {
        let refused = client
            .call(
                "POST",
                "command",
                json!({"id":format!("late_{name}"),"name":name,"text":"verify",
                       "delivery":"queue","requireRunning":true,"expectedRunID":run}),
            )
            .await
            .unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(client.call("GET", "active", Value::Null).await?, json!({}));
        assert_eq!(
            client.app.sessions.snapshot(&client.id)?.entries().len(),
            entries
        );
    }
    assert_eq!(client.call("POST", "prompt", first).await?, admitted);
    let session = client.app.sessions.resume(&client.id)?;
    assert_eq!(
        session.entries().iter().filter(|e| e.id == "msg_a").count(),
        1
    );
    Ok(())
}

#[tokio::test]
async fn explicit_queue_cannot_cross_runs_or_duplicate_a_delivery() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let client = Client {
        id: app.sessions.create(&dir.0)?.header().id.clone(),
        app: Arc::new(app),
        events,
    };
    let start = |id: &str| json!({"id":id,"text":id,"delivery":"queue"});
    client.call("POST", "prompt", start("a")).await?;
    let old = client.call("GET", "active", Value::Null).await?[&client.id]["runID"].clone();
    let socket = listener.try_clone()?;
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, _) = receive(&socket)?;
        respond(stream, json!({"content":"done"}))?;
        Ok(())
    });
    assert_eq!(finished(&mut rx, false).await?, ["a"]);
    server.await??;
    client.call("POST", "prompt", start("b")).await?;
    let current = client.call("GET", "active", Value::Null).await?[&client.id]["runID"].clone();
    assert_ne!(old, current);
    let mut pending = start("pending");
    pending["requireRunning"] = json!(true);
    for invalid in [None, Some(json!(" ")), Some(json!(1))] {
        if let Some(value) = invalid {
            pending["expectedRunID"] = value;
        }
        let error = client
            .call("POST", "prompt", pending.clone())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
    pending["expectedRunID"] = old;
    for name in [None, Some("goal"), Some("custom")] {
        let mut stale = pending.clone();
        let action = if let Some(name) = name {
            stale["name"] = json!(name);
            "command"
        } else {
            "prompt"
        };
        let error = client.call("POST", action, stale).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }
    assert_eq!(client.call("GET", "inbox", Value::Null).await?, json!([]));
    pending["expectedRunID"] = current;
    for _ in 0..2 {
        client.call("POST", "prompt", pending.clone()).await?;
    }
    assert_eq!(
        client
            .call("GET", "inbox", Value::Null)
            .await?
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        for _ in 0..2 {
            let (stream, _) = receive(&listener)?;
            respond(stream, json!({"content":"done"}))?;
        }
        Ok(())
    });
    assert_eq!(finished(&mut rx, false).await?, ["b", "pending"]);
    server.await??;
    Ok(())
}

#[tokio::test]
async fn steering_shares_code_turn_across_pages_and_reopen_without_merging_conversation(
) -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let client = Client {
        app: Arc::new(app),
        id: id.clone(),
        events,
    };
    for (key, delivery) in [
        ("root_z", "steer"),
        ("queued_b", "queue"),
        ("edit_k", "steer"),
        ("edit_a", "steer"),
    ] {
        client
            .call(
                "POST",
                "prompt",
                json!({"id":key,"text":key,"delivery":delivery}),
            )
            .await?;
    }
    tokio::task::spawn_blocking(move || -> io::Result<()> {
        for (step, (key, file)) in [
            ("root_z", Some("first.txt")),
            ("edit_k", Some("second.txt")),
            ("edit_a", Some("third.txt")),
            ("", None),
            ("queued_b", Some("queued.txt")),
            ("", None),
        ].into_iter().enumerate() {
            let (stream, request) = receive(&listener)?;
            if !key.is_empty() {
                let last = request["messages"].as_array().unwrap().last().unwrap();
                assert_eq!(last["role"], "user");
                assert!(last["content"].to_string().contains(key));
            }
            if let Some(path) = file {
                let args = json!({"path":path,"content":key});
                respond(stream, json!({"tool_calls":[{"index":0,"id":format!("write{step}"),"type":"function","function":{"name":"write","arguments":args.to_string()}}]}))?;
            } else {
                respond(stream, json!({"content":"finished"}))?;
            }
        }
        Ok(())
    }).await??;
    assert_eq!(
        finished(&mut rx, false).await?,
        ["root_z", "edit_k", "edit_a", "queued_b"]
    );
    {
        let mut session = client.app.sessions.resume(&id)?;
        session.append(gcode_sessions::Body::Custom {
            custom_type: "test.page".into(),
            data: Value::String("x".repeat(270_000)),
        })?;
    }
    drop(client);
    let app = Application::open(&dir.0)?;
    let get = |action: &str| {
        app.sessions
            .route("GET", &format!("/api/session/{id}/{action}"), &Value::Null)
            .unwrap()
    };
    let page = get("message?type=assistant&limit=3")?;
    assert_eq!(page["data"][0]["turnID"], "queued_b");
    assert_eq!(page["data"][0]["snapshot"]["files"], json!(["queued.txt"]));
    let last = &page["data"][2];
    assert_eq!(last["parentID"], "edit_a");
    assert_eq!(last["turnID"], "root_z");
    assert_eq!(last["info"]["turnID"], "root_z");
    assert_eq!(last["snapshot"]["start"], "root_z-before");
    assert_eq!(last["snapshot"]["files"].as_array().unwrap().len(), 3);
    assert_eq!(
        get(&format!("message/{}", last["id"].as_str().unwrap()))?,
        *last
    );
    assert_eq!(get("diff?from=edit_a")?, get("diff?from=root_z")?);
    assert_eq!(get("diff?from=edit_k")?.as_array().unwrap().len(), 3);
    let (undone, receipts) = std::sync::mpsc::channel();
    let undo = |message: &str| {
        app.undo_changes_with_events(
            &dir.0,
            "POST",
            &format!("/api/session/{id}/changes/undo"),
            &json!({"messageID":message}),
            |directory, event| undone.send((directory.to_owned(), event)).unwrap(),
        )
        .unwrap()
    };
    let latest = {
        let mut session = app.sessions.resume(&id)?;
        let latest = session.leaf().unwrap().id.clone();
        let fork = session.fork_at(last["id"].as_str().unwrap())?;
        assert_eq!(fork.code_turn("edit_a")?, "root_z");
        assert!(fork.code_turn("queued_b").is_err());
        assert!(gcode_sessions::projection::messages(&fork)?
            .iter()
            .all(|row| row.get("snapshot").is_none()));
        let draft = session.revert_to("edit_a")?;
        assert_eq!(draft["content"][0]["text"], "edit_a");
        assert!(session.code_turn("edit_a").is_err());
        assert_eq!(session.code_turn("edit_k")?, "root_z");
        let bad =
            session.append_message(json!({"role":"user","content":[],"gcodeTurnId":"queued_b"}))?;
        assert!(session.code_turn(&bad).is_err());
        latest
    };
    assert!(undo("queued_b").is_err());
    assert!(undo("edit_a").is_err());
    for file in ["first.txt", "second.txt", "third.txt", "queued.txt"] {
        assert!(dir.0.join(file).is_file());
    }
    {
        let mut session = app.sessions.resume(&id)?;
        session.switch_to(Some(&latest))?;
        let bad =
            session.append_message(json!({"role":"user","content":[],"gcodeTurnId":"root_z"}))?;
        assert!(session.code_turn(&bad).is_err());
        session.switch_to(Some(&latest))?;
    }
    assert!(receipts.try_recv().is_err());
    let receipt = undo("edit_a")?;
    assert_eq!(receipt["messageID"], "edit_a");
    assert_eq!(receipt["turnID"], "root_z");
    let (directory, event) = receipts.try_recv().unwrap();
    assert_eq!(std::path::Path::new(&directory), dir.0);
    assert_eq!(
        event,
        json!({"type":"session.changes.undone","properties":{
            "sessionID":id,"messageID":"edit_a","turnID":"root_z"
        }})
    );
    for message in ["edit_a", "edit_k", "root_z"] {
        assert_eq!(get(&format!("diff?from={message}"))?, json!([]));
    }
    assert_eq!(get("diff?from=queued_b")?.as_array().unwrap().len(), 1);
    assert_eq!(receipt["paths"].as_array().unwrap().len(), 3);
    assert!(undo("root_z").is_err());
    assert!(receipts.try_recv().is_err());
    for file in ["first.txt", "second.txt", "third.txt"] {
        assert!(!dir.0.join(file).exists());
    }
    assert_eq!(
        std::fs::read_to_string(dir.0.join("queued.txt"))?,
        "queued_b"
    );
    undo("queued_b")?;
    assert_eq!(
        receipts.try_recv().unwrap().1["properties"]["turnID"],
        "queued_b"
    );
    assert!(receipts.try_recv().is_err());
    assert!(!dir.0.join("queued.txt").exists());
    assert_eq!(app.sessions.snapshot(&id)?.leaf().unwrap().id, latest);
    Ok(())
}

#[tokio::test]
async fn interrupted_session_releases_writer_and_retains_unsent_inputs() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let client = Client {
        app: Arc::new(app),
        id,
        events,
    };
    client
        .call("POST", "prompt", json!({"id":"a","text":"第一轮"}))
        .await?;
    let (_socket, _) = tokio::task::spawn_blocking(move || receive(&listener)).await??;
    client
        .call(
            "POST",
            "prompt",
            json!({"id":"b","delivery":"queue","text":"追问"}),
        )
        .await?;
    let active = client.call("GET", "active", Value::Null).await?;
    assert_eq!(
        client
            .call(
                "POST",
                "interrupt",
                json!({"runID":active[&client.id]["runID"]})
            )
            .await?["interrupted"],
        true
    );
    assert_eq!(finished(&mut rx, true).await?, ["a"]);
    assert_eq!(
        client.call("GET", "inbox", Value::Null).await?[0]["id"],
        "b"
    );
    client.call("DELETE", "inbox/b", Value::Null).await?;
    assert_eq!(client.call("GET", "inbox", Value::Null).await?, json!([]));
    assert!(client
        .app
        .sessions
        .resume(&client.id)?
        .entries()
        .iter()
        .all(|e| e.id != "b"));
    Ok(())
}
#[tokio::test]
async fn inline_prompt_validates_image_bytes_and_uses_detected_mime() -> io::Result<()> {
    const DATA: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    let (dir, app, listener) = Project::open()?;
    {
        let mut store = app.models()?;
        let mut connection = store.connections().next().unwrap().clone();
        connection.models[0]
            .metadata
            .input_types
            .push("image".into());
        store
            .save(connection, gcode_ai::settings::Credential::Keep)
            .map_err(io::Error::other)?;
    }
    let (events, mut rx) = mpsc::unbounded_channel();
    let client = Client {
        id: app.sessions.create(&dir.0)?.header().id.clone(),
        app: Arc::new(app),
        events,
    };
    let prompt = |data: &str| json!({"id":"msg_image","files":[{"uri":format!("data:image/jpeg;base64,{data}")}]});
    for broken in ["!!!!", "YWJj", "iVBORw0KGgo="] {
        assert!(client.call("POST", "prompt", prompt(broken)).await.is_err());
    }
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (socket, request) = receive(&listener)?;
        let parts = &request["messages"].as_array().unwrap().last().unwrap()["content"];
        let part = parts
            .as_array()
            .unwrap()
            .iter()
            .find(|part| part["type"] == "image_url")
            .unwrap();
        assert_eq!(
            part["image_url"]["url"],
            format!("data:image/png;base64,{DATA}")
        );
        respond(socket, json!({"content":"red"}))
    });
    client.call("POST", "prompt", prompt(DATA)).await?;
    assert_eq!(finished(&mut rx, false).await?, ["msg_image"]);
    server.await??;
    Ok(())
}

#[tokio::test]
async fn local_prompt_attachment_is_read_before_admission() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let client = Client {
        app: Arc::new(app),
        id,
        events,
    };
    let path = dir.0.join("文件 A.txt");
    let uri = url::Url::from_file_path(&path).unwrap();
    let prompt = json!({"id":"msg_file","text":"查看附件","files":[{"uri":uri.as_str()}]});
    assert!(client.call("POST", "prompt", prompt.clone()).await.is_err());
    std::fs::write(&path, "附件正文")?;
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, req) = receive(&listener)?;
        assert!(
            req["messages"].as_array().unwrap().last().unwrap()["content"]
                .to_string()
                .contains("附件正文")
        );
        respond(stream, json!({"content":"处理完成"}))
    });
    client.call("POST", "prompt", prompt).await?;
    assert_eq!(finished(&mut rx, false).await?, ["msg_file"]);
    server.await??;
    Ok(())
}

#[tokio::test]
async fn interrupt_only_the_selected_child_session() -> io::Result<()> {
    use gcode_context::{MemoryScope, MemoryStore};
    let (dir, app, listener) = Project::open()?;
    let workspace = dir.0.join("secondary");
    std::fs::create_dir(&workspace)?;
    let primary = MemoryStore::open(&dir.0, &dir.0)?;
    primary.save(MemoryScope::Global, None, "shared-preference")?;
    primary.save(MemoryScope::Project, None, "primary-decision")?;
    MemoryStore::open(&dir.0, &workspace)?.save(
        MemoryScope::Project,
        None,
        "secondary-decision",
    )?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let parent = Client {
        app: Arc::new(app),
        id,
        events,
    };
    parent
        .call(
            "POST",
            "prompt",
            json!({"id":"msg_delegate","text":"delegate"}),
        )
        .await?;
    let (ready, started) = tokio::sync::oneshot::channel();
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, initial) = receive(&listener)?;
        let system = initial["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("primary-decision"));
        assert!(!system.contains("secondary-decision"));
        let args = json!({"tasks":[{"prompt":"review","directory":"secondary"}]});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"job","type":"function","function":{"name":"subagent","arguments":args.to_string()}}]}),
        )?;
        let (_pending, request) = receive(&listener)?;
        let system = request["messages"][0]["content"].as_str().unwrap();
        assert!(!system.contains("<memory>"));
        assert!(!system.contains("shared-preference"));
        assert!(!system.contains("secondary-decision"));
        assert!(!system.contains("primary-decision"));
        ready.send(()).unwrap();
        let (stream, req) = receive(&listener)?;
        let system = req["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("primary-decision"));
        assert!(!system.contains("secondary-decision"));
        assert!(req["messages"].to_string().contains("stopped"));
        respond(stream, json!({"content":"continued"}))
    });
    started.await.map_err(io::Error::other)?;
    let sid = timeout(Duration::from_secs(5), async {
        loop {
            if let Event::Child {
                session_id: Some(id),
                ..
            } = rx.recv().await.unwrap()
            {
                break id;
            }
        }
    })
    .await
    .map_err(io::Error::other)?;
    let child = Client {
        app: parent.app.clone(),
        id: sid,
        events: parent.events.clone(),
    };
    let active = parent.call("GET", "active", Value::Null).await?;
    assert_eq!(active[&child.id]["type"], "running");
    let info = parent
        .app
        .sessions
        .route("GET", &format!("/api/session/{}", child.id), &Value::Null)
        .unwrap()?;
    assert_eq!(info["parentID"], parent.id);
    assert_eq!(info["directory"], json!(workspace));
    assert_eq!(active[&parent.id]["type"], "running");
    let result = timeout(
        Duration::from_secs(5),
        child.call(
            "POST",
            "interrupt",
            json!({"runID":active[&child.id]["runID"]}),
        ),
    )
    .await
    .map_err(io::Error::other)??;
    assert_eq!(result["interrupted"], true);
    assert_eq!(
        child
            .call(
                "POST",
                "interrupt",
                json!({"runID":active[&child.id]["runID"]})
            )
            .await?["interrupted"],
        false
    );
    server.await??;
    finished(&mut rx, false).await?;
    assert_eq!(parent.call("GET", "active", Value::Null).await?, json!({}));
    Ok(())
}

#[tokio::test]
async fn delegated_write_keeps_child_model_and_history_with_parent_only_undo() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let parent = Client {
        app: Arc::new(app),
        id,
        events,
    };
    let path = dir.0.join("delegated.txt");
    std::fs::write(&path, "original")?;
    parent
        .call(
            "POST",
            "prompt",
            json!({"id":"msg_parent","text":"delegate"}),
        )
        .await?;
    let server = tokio::task::spawn_blocking(move || -> io::Result<()> {
        for (name, args) in [
            ("subagent", json!({"tasks":[{"prompt":"write"}]})),
            (
                "write",
                json!({"path":"delegated.txt","content":"modified"}),
            ),
        ] {
            let (stream, _) = receive(&listener)?;
            respond(
                stream,
                json!({"tool_calls":[{"index":0,"id":name,"type":"function","function":{"name":name,"arguments":args.to_string()}}]}),
            )?;
        }
        for _ in 0..2 {
            let (stream, _) = receive(&listener)?;
            respond(stream, json!({"content":"done"}))?;
        }
        Ok(())
    });
    server.await??;
    let sid = loop {
        if let Event::Child {
            session_id: Some(id),
            ..
        } = rx.recv().await.unwrap()
        {
            break id;
        }
    };
    finished(&mut rx, false).await?;
    assert_eq!(std::fs::read_to_string(&path)?, "modified");
    let snapshot = parent.app.sessions.snapshot(&sid)?;
    let branch = snapshot.branch();
    assert!(branch.iter().any(|e| matches!(&e.body, gcode_sessions::Body::ModelChange {provider,model_id} if provider=="connection" && model_id=="vendor/model")));
    let turn = branch.iter().find(|entry| matches!(&entry.body,gcode_sessions::Body::Message{message} if message["role"]=="user")).unwrap().id.clone();
    let count = branch.len();
    drop(snapshot);
    let child_error = parent
        .app
        .undo_changes(
            &dir.0,
            "POST",
            &format!("/api/session/{sid}/changes/undo"),
            &json!({"messageID":turn}),
        )
        .unwrap()
        .unwrap_err();
    assert_eq!(child_error.kind(), io::ErrorKind::NotFound);
    assert_eq!(std::fs::read_to_string(&path)?, "modified");
    let diff = parent
        .app
        .sessions
        .route(
            "GET",
            &format!("/api/session/{}/diff?from=msg_parent", parent.id),
            &json!({}),
        )
        .unwrap()?;
    assert_eq!(diff[0]["file"], "delegated.txt");
    assert_eq!(diff[0]["before"], "original");
    assert_eq!(diff[0]["after"], "modified");
    parent
        .app
        .undo_changes(
            &dir.0,
            "POST",
            &format!("/api/session/{}/changes/undo", parent.id),
            &json!({"messageID":"msg_parent"}),
        )
        .unwrap()?;
    assert_eq!(std::fs::read_to_string(&path)?, "original");
    assert_eq!(parent.app.sessions.snapshot(&sid)?.branch().len(), count);
    Ok(())
}

#[tokio::test]
async fn runtime_events_follow_storage_and_leave_unrelated_logs_intact() -> io::Result<()> {
    use std::fs;
    let (dir, app, listener) = Project::open()?;
    let old = app.log_locations()?.remove(0);
    let original = fs::read(&old)?;
    let next = dir.0.join("next");
    app.sessions.set_data_dir(&next)?;
    let submission = |connection: &str| -> io::Result<_> {
        Ok(gcode_core::Submission {
            session: app.sessions.create(&dir.0)?,
            connection: connection.into(),
            model: "vendor/model".into(),
            effort: None,
            delivery: gcode_agent::Delivery::Steer,
            input: gcode_ai::Message::User {
                text: "日志隐私".into(),
                images: vec![],
            },
        })
    };
    assert!(app.submit(submission("unknown")?, |_| {}).await.is_err());
    let paths = app.log_locations()?;
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[1], old);
    assert!(paths[0].starts_with(&next));
    let text = fs::read_to_string(&paths[0])?;
    assert!(text.contains("ManualFailed"));
    assert!(!text.contains("日志隐私"));
    fs::write(&paths[0], "unrelated")?;

    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, _) = receive(&listener)?;
        respond(stream, json!({"content":"完成"}))
    });
    app.submit(submission("connection")?, |_| {}).await?;
    worker.await??;
    assert_eq!(fs::read_to_string(&paths[0])?, "unrelated");
    assert_eq!(fs::read(old)?, original);
    Ok(())
}

#[tokio::test]
async fn delayed_interrupt_does_not_stop_a_new_run_in_the_same_session() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let client = Client {
        app: Arc::new(app),
        id,
        events,
    };
    let mut prior = Value::Null;
    for id in ["first", "second"] {
        client
            .call("POST", "prompt", json!({"id":id,"text":id}))
            .await?;
        let socket = listener.try_clone()?;
        let (_stream, _) = tokio::task::spawn_blocking(move || receive(&socket)).await??;
        let active = client.call("GET", "active", Value::Null).await?;
        let run_id = active[&client.id]["runID"].as_str().unwrap();
        assert_eq!(
            client
                .app
                .storage_settings("PUT", &json!({"dataDirectory":dir.0.join("busy")}))
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
        assert!(!dir.0.join("busy").exists());
        let stop = json!({"runID":run_id});
        assert_ne!(stop, prior);
        if !prior.is_null() {
            assert_eq!(
                client.call("POST", "interrupt", prior).await?["interrupted"],
                false
            );
            assert_eq!(client.call("GET", "active", Value::Null).await?, active);
        }
        assert!(client.call("POST", "interrupt", json!({})).await.is_err());
        assert_eq!(
            client.call("POST", "interrupt", stop.clone()).await?["interrupted"],
            true
        );
        assert_eq!(finished(&mut rx, true).await?, [id]);
        prior = stop;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interrupted_and_failed_streams_keep_visible_text_only() -> io::Result<()> {
    use std::io::Write;
    for cancel in [true, false] {
        let (dir, app, listener) = Project::open()?;
        let (events, mut rx) = mpsc::unbounded_channel();
        let id = app.sessions.create(&dir.0)?.header().id.clone();
        let client = Client {
            app: Arc::new(app),
            id,
            events,
        };
        client
            .call("POST", "prompt", json!({"id":"first","text":"inspect"}))
            .await?;
        let (mut stream, _) = receive(&listener)?;
        let delta = json!({"choices":[{"index":0,"delta":{"content":"visible XR71","tool_calls":[{"index":0,"id":"not-ready","type":"function","function":{"name":"write","arguments":"{"}}]}}]});
        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {delta}\n\n")?;
        stream.flush()?;
        timeout(Duration::from_secs(8), async {
            while let Some(event) = rx.recv().await {
                if matches!(event, Event::Stream(gcode_ai::Delta::Text(_))) {
                    return;
                }
            }
            panic!("no text received")
        })
        .await
        .unwrap();
        if cancel {
            let active = client.call("GET", "active", Value::Null).await?;
            client
                .call(
                    "POST",
                    "interrupt",
                    json!({"runID":active[&client.id]["runID"]}),
                )
                .await?;
        }
        drop(stream);
        timeout(Duration::from_secs(8), async {
            while let Some(event) = rx.recv().await {
                if let Event::Finished { cancelled, error } = event {
                    assert_eq!(cancelled, cancel);
                    assert_eq!(error.is_some(), !cancel);
                    return;
                }
            }
            panic!("no terminal event");
        })
        .await
        .unwrap();
        let session = client.app.sessions.snapshot(&client.id)?;
        let partial = session
            .entries()
            .iter()
            .find_map(|entry| match &entry.body {
                gcode_sessions::Body::Message { message } if message["role"] == "assistant" => {
                    Some(message)
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(
            partial["stopReason"],
            if cancel { "aborted" } else { "error" }
        );
        assert_eq!(
            partial["content"],
            json!([{"type":"text","text":"visible XR71"}])
        );
        assert_eq!(gcode_sessions::history::history(&session)?.len(), 2);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn completed_tools_are_durable_while_another_is_running() -> io::Result<()> {
    use gcode_ai::Message;
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let client = Client {
        app: Arc::new(app),
        id,
        events,
    };
    client
        .call("POST", "prompt", json!({"id":"batch","text":"run"}))
        .await?;
    let (socket, _) = receive(&listener)?;
    let command = if cfg!(windows) {
        "Write-Output 'pending'; Start-Sleep -Seconds 30"
    } else {
        "echo pending; sleep 30"
    };
    let calls = [
        ("slow", "bash", json!({"command":command})),
        (
            "fast",
            "write",
            json!({"path":"probe.txt","content":"saved XR59"}),
        ),
    ];
    let calls=calls.into_iter().enumerate().map(|(index,(id,name,args))|json!({"index":index,"id":id,"type":"function","function":{"name":name,"arguments":args.to_string()}})).collect::<Vec<_>>();
    respond(socket, json!({"tool_calls":calls}))?;
    timeout(Duration::from_secs(12), async {
        let (mut wrote, mut running) = (false, false);
        while !(wrote && running) {
            match rx.recv().await.unwrap() {
                Event::ToolFinished(Message::ToolResult { id, is_error, .. }) => {
                    assert_eq!(id, "fast");
                    assert!(!is_error);
                    wrote = true;
                }
                Event::ToolProgress { id, output }
                    if id == "slow" && output.contains("pending") =>
                {
                    running = true
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    let snapshot = client.app.sessions.snapshot(&client.id)?;
    let rows = gcode_sessions::projection::messages(&snapshot)?;
    let reply = rows.last().unwrap();
    assert_eq!(reply["parts"][0]["state"]["status"], "running");
    assert_eq!(reply["parts"][1]["state"]["status"], "completed");
    assert!(reply["finish"].is_null());
    let saved = timeout(
        Duration::from_secs(3),
        client.call("PATCH", "title", json!({"title": "running shell"})),
    )
    .await
    .unwrap()?;
    assert_eq!(saved["title"], "running shell");
    assert!(snapshot.entries().iter().any(|entry| matches!(&entry.body,gcode_sessions::Body::Message{message} if message["toolCallId"]=="fast" && message["isError"]==false)));
    drop(snapshot);
    let active = client.call("GET", "active", Value::Null).await?;
    client
        .call(
            "POST",
            "interrupt",
            json!({"runID":active[&client.id]["runID"]}),
        )
        .await?;
    finished(&mut rx, true).await?;
    let session = client.app.sessions.snapshot(&client.id)?;
    let history = gcode_sessions::history::history(&session)?;
    assert_eq!(history.len(), 4);
    assert!(
        matches!(&history[2],Message::ToolResult{id,is_error:true,content,..} if id=="slow" && content.contains("cancelled"))
    );
    assert!(matches!(&history[3],Message::ToolResult{id,is_error:false,..} if id=="fast"));
    assert_eq!(
        std::fs::read_to_string(dir.0.join("probe.txt"))?,
        "saved XR59"
    );
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn interrupted_queue_is_recoverable_once_without_replaying_into_a_new_turn() -> io::Result<()>
{
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let client = Client {
        id: app.sessions.create(&dir.0)?.header().id.clone(),
        app: Arc::new(app),
        events,
    };
    let path = dir.0.join("pending.txt");
    std::fs::write(&path, "PRIVATE_ATTACHMENT_XR55")?;
    let file = json!({"uri":url::Url::from_file_path(&path).unwrap().as_str(),"mime":"text/plain","name":"pending.txt"});
    client
        .call("POST", "prompt", json!({"id":"first","text":"start"}))
        .await?;
    let (blocked, _) = receive(&listener)?;
    let queued = json!({"id":"pending_b","text":"QUEUED_XR75","files":[file],"delivery":"queue"});
    let steer = json!({"id":"pending_c","text":"STEER_XR77","delivery":"steer"});
    for payload in [&queued, &steer, &queued] {
        let receipt = client.call("POST", "prompt", payload.clone()).await?;
        assert_eq!(receipt["delivery"], payload["delivery"]);
    }
    client
        .call("POST", "compact", json!({"delivery":"queue"}))
        .await?;
    let active = client.call("GET", "active", Value::Null).await?;
    let run = &active[&client.id]["runID"];
    let stop = json!({"runID":run,"recoveryID":"owner"});
    let result = client.call("POST", "interrupt", stop.clone()).await?;
    drop(blocked);
    assert_eq!(finished(&mut rx, true).await?, ["first"]);
    let items = &result["stoppedInbox"];
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert_eq!(items[0]["id"], "pending_b");
    assert_eq!(items[0]["payload"]["files"][0], file);
    assert_eq!(items[1]["id"], "pending_c");
    assert_eq!(items[1]["stoppedRunID"], *run);
    assert_eq!(items[1]["suspended"], true);
    assert_eq!(client.call("GET", "inbox", Value::Null).await?, *items);
    assert!(client
        .call(
            "POST",
            "interrupt",
            json!({"runID":run,"recoveryID":"other"})
        )
        .await?
        .get("token")
        .is_none());
    assert!(client
        .call("DELETE", "inbox/pending_b", Value::Null)
        .await
        .is_err());
    assert!(client
        .call("POST", "ack-stopped-inbox", json!({"token":"wrong"}))
        .await
        .is_err());
    assert!(client.call("POST", "prompt", queued.clone()).await.is_err());
    client
        .call("POST", "prompt", json!({"id":"second","text":"next"}))
        .await?;
    let (second, request) = receive(&listener)?;
    for secret in ["QUEUED_XR75", "STEER_XR77", "PRIVATE_ATTACHMENT_XR55"] {
        assert!(!request["messages"].to_string().contains(secret));
    }
    assert_eq!(
        client.call("POST", "interrupt", stop.clone()).await?,
        result
    );
    assert_eq!(client.call("GET", "inbox", Value::Null).await?, *items);
    assert!(client.call("POST", "prompt", steer).await.is_err());
    let ack = json!({"token":result["token"]});
    for _ in 0..2 {
        assert_eq!(
            client
                .call("POST", "ack-stopped-inbox", ack.clone())
                .await?,
            json!({"ok":true})
        );
    }
    assert_eq!(
        client.call("POST", "interrupt", stop).await?["stoppedInbox"],
        json!([])
    );
    assert_eq!(client.call("GET", "inbox", Value::Null).await?, json!([]));
    respond(second, json!({"content":"done"}))?;
    assert_eq!(finished(&mut rx, false).await?, ["second"]);
    assert!(client.call("POST", "prompt", queued).await.is_err());
    let mut edited = items[0]["payload"].clone();
    edited["id"] = "edited".into();
    edited["text"] = "revised".into();
    client.call("POST", "prompt", edited).await?;
    let (third, request) = receive(&listener)?;
    assert!(request["messages"]
        .to_string()
        .contains("PRIVATE_ATTACHMENT_XR55"));
    respond(third, json!({"content":"done"}))?;
    assert_eq!(finished(&mut rx, false).await?, ["edited"]);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reorder_keeps_goal_and_steering_and_rejects_stale_requests() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let (events, mut rx) = mpsc::unbounded_channel();
    let client = Client {
        id: app.sessions.create(&dir.0)?.header().id.clone(),
        app: Arc::new(app),
        events,
    };
    client
        .call("POST", "prompt", json!({"id":"first","text":"start"}))
        .await?;
    let (blocked, _) = receive(&listener)?;
    let goal = client
        .call(
            "POST",
            "command",
            json!({"id":"task","name":"goal","text":"objective","delivery":"queue"}),
        )
        .await?;
    assert!(goal.is_null());
    let goal = client.call("GET", "inbox", Value::Null).await?[0].clone();
    assert_eq!(goal["id"], "task");
    assert_eq!(goal["payload"]["draftText"], "/goal objective");
    let steer = client
        .call(
            "POST",
            "prompt",
            json!({"id":"now","text":"now","delivery":"steer"}),
        )
        .await?;
    let last = client
        .call(
            "POST",
            "prompt",
            json!({"id":"last","text":"last","delivery":"queue","metadata":{"custom":1}}),
        )
        .await?;
    let order = json!({"expectedIDs":["task","last"],"activeID":"task","overID":"last"});
    assert_eq!(client.call("PATCH", "inbox", order.clone()).await?, true);
    for stale in [
        order.clone(),
        json!({"expectedIDs":["last","task"],"activeID":"now","overID":"last"}),
    ] {
        assert_eq!(
            client
                .call("PATCH", "inbox", stale)
                .await
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
    }
    assert_eq!(
        client.call("GET", "inbox", Value::Null).await?,
        json!([last, steer, goal])
    );
    let reverse = json!({"expectedIDs":["last","task"],"activeID":"task","overID":"last"});
    assert_eq!(client.call("PATCH", "inbox", reverse.clone()).await?, true);
    assert_eq!(
        client.call("GET", "inbox", Value::Null).await?,
        json!([goal, steer, last])
    );
    let run = client.call("GET", "active", Value::Null).await?;
    let result = client
        .call(
            "POST",
            "interrupt",
            json!({"runID":run[&client.id]["runID"],"recoveryID":"owner"}),
        )
        .await?;
    drop(blocked);
    assert_eq!(finished(&mut rx, true).await?, ["first"]);
    assert_eq!(result["stoppedInbox"][0]["payload"], goal["payload"]);
    assert_eq!(
        client
            .call("PATCH", "inbox", reverse)
            .await
            .unwrap_err()
            .kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(
        client.call("GET", "inbox", Value::Null).await?,
        result["stoppedInbox"]
    );
    Ok(())
}

#[tokio::test]
async fn shell_moves_once_survives_turn_and_accepts_scoped_stop() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let (events, mut rx) = mpsc::unbounded_channel();
    let client = Client {
        app: Arc::new(app),
        id,
        events,
    };
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, req) = receive(&listener)?;
        assert!(req["tools"].to_string().contains("run_in_background"));
        assert!(!req["tools"].to_string().contains("task_output"));
        let command = if cfg!(windows) {
            "[Console]::WriteLine('ready'); Start-Sleep 12"
        } else {
            "echo ready; sleep 12"
        };
        let calls:Vec<_>=[false,true].into_iter().enumerate().map(|(index,bg)|json!({
            "index":index,"id":format!("shell{index}"),"type":"function",
            "function":{"name":"bash","arguments":json!({"command":command,"run_in_background":bg}).to_string()}
        })).collect();
        respond(stream, json!({"tool_calls":calls}))?;
        let (stream, req) = receive(&listener)?;
        assert!(req["messages"].to_string().contains("task_id"));
        assert!(!req.to_string().contains("task_output"));
        respond(stream, json!({"content":"continuing"}))?;
        let (stream, req) = receive(&listener)?;
        assert!(req["messages"].to_string().contains("read result"));
        respond(stream, json!({"content":"done"}))
    });
    client
        .call("POST", "prompt", json!({"id":"msg_first","text":"start"}))
        .await?;
    let (fg, bg) = timeout(Duration::from_secs(7), async {
        loop {
            let all = client
                .call("GET", "commands/status", Value::Null)
                .await
                .unwrap();
            let listed = client.call("GET", "commands", Value::Null).await.unwrap();
            let visible = listed["commands"].as_array().unwrap();
            if all["commands"].as_array().unwrap().len() == 2
                && visible.len() == 1
                && visible[0]["output"].as_str().unwrap().contains("ready")
            {
                assert_eq!(visible[0]["callID"], "shell1");
                let fg = all["commands"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|v| v["callID"] == "shell0")
                    .unwrap();
                break (fg["id"].clone(), visible[0]["id"].clone());
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .map_err(io::Error::other)?;
    client
        .call("POST", "commands/background", json!({"id":fg}))
        .await?;
    timeout(Duration::from_secs(5), async {
        while client
            .call("GET", "commands/status", Value::Null)
            .await
            .unwrap()["waiting"]
            != true
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .map_err(io::Error::other)?;
    let rows = client.call("GET", "commands", Value::Null).await?;
    assert_eq!(rows["commands"].as_array().unwrap().len(), 2);
    for id in [fg, bg] {
        client
            .call("POST", "commands/stop", json!({"id":id}))
            .await?;
    }
    timeout(Duration::from_secs(4), async {
        while client.call("GET", "commands", Value::Null).await.unwrap()["commands"] != json!([]) {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .map_err(io::Error::other)?;
    finished(&mut rx, false).await?;
    client
        .call(
            "POST",
            "prompt",
            json!({"id":"msg_second","text":"read result"}),
        )
        .await?;
    finished(&mut rx, false).await?;
    worker.await??;
    Ok(())
}

#[tokio::test]
async fn background_shell_keeps_unicode_preview_and_one_complete_log() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let (events, mut rx) = mpsc::unbounded_channel();
    let client = Client {
        app: Arc::new(app),
        id,
        events,
    };
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, _) = receive(&listener)?;
        let command = if cfg!(windows) {
            "[Console]::Write('音' * 5000); Start-Sleep -Milliseconds 1200"
        } else {
            "printf '音%.0s' {1..5000}; sleep 1.2"
        };
        let args = json!({"command":command,"run_in_background":true});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"sound","type":"function","function":{"name":"bash","arguments":args.to_string()}}]}),
        )?;
        let (stream, _) = receive(&listener)?;
        respond(stream, json!({"content":"started"}))?;
        let (stream, req) = receive(&listener)?;
        let payload = &req["messages"].as_array().unwrap().last().unwrap()["content"];
        let notification = payload
            .as_str()
            .or_else(|| payload[0]["text"].as_str())
            .unwrap();
        assert!(notification.contains("<task-notification>") && notification.contains("completed"));
        let data: Value = serde_json::from_str(
            notification
                .split_once(": [")
                .unwrap()
                .1
                .split_once("]</task-notification>")
                .unwrap()
                .0,
        )?;
        let read = json!({"path":data["logPath"],"offset":1,"limit":1});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"query","type":"function","function":{"name":"read","arguments":read.to_string()}}]}),
        )?;
        let (stream, req) = receive(&listener)?;
        let content = &req["messages"].as_array().unwrap().last().unwrap()["content"];
        assert!(content.to_string().contains("音音音"));
        respond(stream, json!({"content":"done"}))?;
        Ok(())
    });
    client
        .call("POST", "prompt", json!({"id":"msg_sound","text":"start"}))
        .await?;
    let live = timeout(Duration::from_secs(7), async {
        loop {
            let rows = client.call("GET", "commands", Value::Null).await.unwrap();
            let task = &rows["commands"][0];
            if task["output"]
                .as_str()
                .is_some_and(|text| text.len() >= 8190)
            {
                break task.clone();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .map_err(io::Error::other)?;
    finished(&mut rx, false).await?;
    timeout(Duration::from_secs(5), async {
        while client.call("GET", "commands", Value::Null).await.unwrap()["commands"] != json!([]) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .map_err(io::Error::other)?;
    let state = client.call("GET", "commands/status", Value::Null).await?;
    let completed = &state["commands"][0];
    assert_eq!(completed["id"], live["id"]);
    assert_eq!(completed["status"], "completed");
    assert!(completed.get("output").is_none());
    assert_eq!(completed["truncated"], true);
    let path = completed["fullOutputPath"].as_str().unwrap();
    assert_eq!(std::fs::metadata(path)?.len(), 15_000);
    let other = Client {
        app: client.app.clone(),
        id: client.app.sessions.create(&dir.0)?.header().id.clone(),
        events: client.events.clone(),
    };
    assert_eq!(
        other.call("GET", "commands/status", Value::Null).await?,
        json!({"commands":[]})
    );
    worker.await??;
    assert!(std::path::Path::new(path).exists());
    let route = format!("commands/log/{}/tail", completed["id"].as_str().unwrap());
    let page = client.call("GET", &route, Value::Null).await?;
    assert_eq!(page["text"], "音".repeat(5000));
    assert_eq!(page["running"], false);
    assert!(other.call("GET", &route, Value::Null).await.is_err());
    assert_eq!(completed["logPath"], live["logPath"]);
    assert_eq!(live["truncated"], true);
    assert_eq!(live["output"], "音".repeat(8192 / 3));
    Ok(())
}
