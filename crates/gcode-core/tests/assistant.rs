mod common;
use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use gcode_context::{MemoryScope, MemoryStore};
use gcode_core::Application;
use serde_json::{json, Value};
use std::{io, path::Path, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::timeout};

async fn request(
    app: &Arc<Application>,
    method: &str,
    path: &str,
    body: Value,
) -> io::Result<Value> {
    app.assistant(
        method,
        &format!("/api/gcode/assistants{path}"),
        &body,
        |_, _| {},
    )
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "process-isolated assistant paging benchmark"]
async fn large_contact_pages() -> io::Result<()> {
    use std::io::{BufWriter, Write};
    use std::time::Instant;
    let (dir, app, _listener) = Project::open()?;
    let app = Arc::new(app);
    let bot = request(
        &app,
        "POST",
        "",
        json!({"name":"助理","providerID":"connection","modelID":"vendor/model"}),
    )
    .await?;
    let id = bot["id"].as_str().unwrap();
    let repo = gcode_sessions::Repository::open(&dir.0.join(".gcode"))?.namespace("assistants")?;
    let session = repo.snapshot(bot["sessionID"].as_str().unwrap())?;
    let mut parent = session.leaf().map(|e| e.id.clone());
    let file = std::fs::OpenOptions::new()
        .append(true)
        .open(session.path())?;
    let mut out = BufWriter::new(file);
    let text = "x".repeat(4096);
    for i in 0..16_384 {
        let role = if i % 2 == 0 { "user" } else { "assistant" };
        let message_id = format!("m{i}");
        writeln!(
            out,
            "{}",
            json!({
                "type":"message","id":message_id,"parentId":parent,"timestamp":"2026-01-01T00:00:00.000Z",
                "message":{"role":role,"timestamp":i,"content":[{"type":"text","text":text}]}
            })
        )?;
        parent = Some(message_id);
    }
    out.flush()?;
    drop(out);
    let endpoint = format!("/{id}/contact/messages?limit=30");
    let mut path = endpoint.clone();
    let mut times = vec![];
    for i in 0..6 {
        let start = Instant::now();
        let page = request(&app, "GET", &path, Value::Null).await?;
        let bytes = serde_json::to_vec(&page)?;
        times.push(start.elapsed().as_micros());
        assert!(bytes.len() < 270_000);
        let rows = page["messages"].as_array().unwrap();
        assert_eq!(rows.len(), 30);
        for (offset, row) in rows.iter().enumerate() {
            let n = 16_384 - (i + 1) * 30 + offset;
            assert_eq!(row["messageID"], format!("m{n}"));
            assert_eq!(row["turnID"], format!("m{}", n - n % 2));
            assert_eq!(row["ordinal"], n + 1);
            assert_eq!(row["text"], text);
        }
        path = format!("{endpoint}&before={}", page["nextCursor"].as_str().unwrap());
    }
    println!(
        "contact bytes={} page_us={times:?}",
        session.path().metadata()?.len()
    );
    Ok(())
}

#[tokio::test]
async fn indexed_contacts_keep_ordinals_across_hidden_tools_and_branch_changes() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let app = Arc::new(app);
    let bot = request(
        &app,
        "POST",
        "",
        json!({"name":"分页","providerID":"connection","modelID":"vendor/model"}),
    )
    .await?;
    let id = bot["id"].as_str().unwrap();
    let sid = bot["sessionID"].as_str().unwrap();
    let repo = gcode_sessions::Repository::open(&dir.0.join(".gcode"))?.namespace("assistants")?;
    let mut session = repo.resume(sid)?;
    let first = session.append_message(json!({
        "role":"user","content":[{"type":"text","text":"x".repeat(300_000)}],
        "contactParts":[{"type":"file","attachmentID":"test-image","mime":"image/png"}]
    }))?;
    session.append_message(
        json!({"role":"assistant","content":[{"type":"toolCall","name":"read"}]}),
    )?;
    session.append_message(
        json!({"role":"toolResult","content":[{"type":"text","text":"internal"}]}),
    )?;
    let answer = session
        .append_message(json!({"role":"assistant","content":[{"type":"text","text":"第一轮"}]}))?;
    let second =
        session.append_message(json!({"role":"user","content":[{"type":"text","text":"继续"}]}))?;
    let last = session
        .append_message(json!({"role":"assistant","content":[{"type":"text","text":"第二轮"}]}))?;
    drop(session);
    let path = format!("/{id}/contact/messages");
    let page = request(&app, "GET", &format!("{path}?limit=2"), Value::Null).await?;
    assert_eq!(page["nextCursor"], "3");
    assert_eq!(page["messages"][1]["turnID"], second);
    assert_eq!(page["messages"][1]["messageID"], last);
    assert_eq!(page["messages"][1]["ordinal"], 4);
    let older = request(&app, "GET", &format!("{path}?before=3"), Value::Null).await?;
    assert_eq!(older["complete"], true);
    assert_eq!(
        older["messages"][0]["parts"][0]["attachmentID"],
        "test-image"
    );
    assert_eq!(older["messages"][1]["turnID"], first);
    assert_eq!(older["messages"][1]["messageID"], answer);
    assert!(serde_json::to_vec(&older)?.len() < 2048);
    let read = format!("/{id}/contact/read");
    let marked = request(
        &app,
        "POST",
        &read,
        json!({"messageID":answer,"generation":1,"ordinal":2}),
    )
    .await?;
    assert_eq!(marked["unreadCount"], 1);
    assert!(request(
        &app,
        "POST",
        &read,
        json!({"messageID":last,"generation":1,"ordinal":2})
    )
    .await
    .is_err());
    assert!(app.published_reply(id, sid, &second)?);
    repo.resume(sid)?.switch_to(Some(&answer))?;
    assert!(!app.published_reply(id, sid, &second)?);
    let lookup = request(
        &app,
        "GET",
        &format!("{path}?messageID={last}"),
        Value::Null,
    )
    .await?;
    assert_eq!(lookup["messages"], json!([]));
    Ok(())
}

#[tokio::test]
async fn contact_delivery_uses_steering_by_default_and_retains_queue_preference() -> io::Result<()>
{
    let (dir, app, listener) = Project::open()?;
    let mut app = Arc::new(app);
    let bot = request(
        &app,
        "POST",
        "",
        json!({
            "name":"助理", "providerID":"connection", "modelID":"vendor/model"
        }),
    )
    .await?;
    let path = format!("/{}/messages", bot["id"].as_str().unwrap());
    for queued in [false, true] {
        if queued {
            app.settings("PATCH", &json!({"followUpBehavior":"queue"}))?;
            drop(app);
            app = Arc::new(Application::open(&dir.0)?);
        }
        let input = |name: &str| {
            json!({
                "messageID":format!("{name}_{queued}"),
                "parts":[{"type":"text","text":format!("{name}_{queued}")}]
            })
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        app.assistant(
            "POST",
            &format!("/api/gcode/assistants{path}"),
            &input("start"),
            move |_, event| {
                if let Event::Contact {
                    turn,
                    started: false,
                    ..
                } = event
                {
                    let _ = tx.send(turn);
                }
            },
        )
        .await
        .unwrap()?;
        let socket = listener.try_clone()?;
        let (stream, _) = tokio::task::spawn_blocking(move || receive(&socket)).await??;
        let mut stale = input("stale");
        stale["delivery"] = json!("queue");
        stale["requireRunning"] = json!(true);
        stale["expectedRunID"] = json!("another_run");
        assert_eq!(
            request(&app, "POST", &path, stale)
                .await
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
        request(&app, "POST", &path, input("next")).await?;
        let socket = listener.try_clone()?;
        tokio::task::spawn_blocking(move || -> io::Result<()> {
            respond(stream, json!({"tool_calls":[{"index":0,"id":format!("list_{queued}"),"type":"function","function":{"name":"ls","arguments":"{}"}}]}))?;
            let (mut stream, mut req) = receive(&socket)?;
            if queued {
                assert_eq!(req["messages"].as_array().unwrap().last().unwrap()["role"], "tool");
                assert!(!req["messages"].to_string().contains("next_true"));
                respond(stream, json!({"content":"第一轮完成"}))?;
                (stream, req) = receive(&socket)?;
            }
            let last = req["messages"].as_array().unwrap().last().unwrap();
            assert_eq!(last["role"], "user");
            assert!(last["content"].to_string().contains(&format!("next_{queued}")));
            respond(stream, json!({"content":"完成"}))
        }).await??;
        for name in ["start", "next"] {
            assert_eq!(
                timeout(Duration::from_secs(5), rx.recv()).await?,
                Some(format!("{name}_{queued}"))
            );
        }
        timeout(Duration::from_secs(5), async {
            while Arc::strong_count(&app) > 1 {
                tokio::task::yield_now().await;
            }
        })
        .await?;
    }
    Ok(())
}

#[tokio::test]
async fn contact_retains_memories_across_reset_and_restart() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    let mut coding_model = provider.models[0].clone();
    coding_model.id = "vendor/coding".into();
    provider.models.push(coding_model);
    app.models()?
        .save(provider, gcode_ai::settings::Credential::Clear)
        .map_err(io::Error::other)?;
    app.role_request(
        "POST",
        "/api/config/agents/build",
        &json!({
            "scope":"user","native":{"model":"connection/vendor/coding","prompt":"Coding only XR47"}
        }),
    )
    .unwrap()?;
    let app = Arc::new(app);
    let bot=request(&app,"POST","",json!({"name":"助理","defaultPrompt":"先核对变更","providerID":"connection","modelID":"vendor/model"})).await?;
    let id = bot["id"].as_str().unwrap();
    let memory = MemoryStore::open(
        &dir.0,
        Path::new(bot["effectiveWorkspacePath"].as_str().unwrap()),
    )?;
    memory.save(MemoryScope::Project, None, "使用工作区命令")?;
    memory.save(MemoryScope::Global, None, "优先中文")?;
    let path = format!("/{id}/contact");
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        for n in 0..2 {
            let (stream, req) = receive(&listener)?;
            let messages = req["messages"].to_string();
            assert_eq!(req["model"], "vendor/model");
            assert!(!messages.contains("XR47"));
            assert!(messages.contains("先核对变更"));
            assert!(messages.contains("使用工作区命令"));
            assert!(messages.contains("优先中文"));
            assert_eq!(messages.contains("一轮消息"), n == 0);
            respond(stream, json!({"content":"已完成"}))?;
        }
        Ok(())
    });
    let mut app = app;
    for n in 0..2 {
        let message_id = format!("msg_{n}");
        let text = if n == 0 {
            "一轮消息"
        } else {
            "二轮消息"
        };
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ack = app
            .assistant(
                "POST",
                &format!("/api/gcode/assistants/{id}/messages"),
                &json!({"messageID":message_id,"parts":[{"type":"text","text":text}]}),
                move |_, event| {
                    let _ = tx.send(event);
                },
            )
            .await
            .unwrap()?;
        assert_eq!(ack["messageID"], message_id);
        assert_eq!(ack["admitted"], true);
        timeout(Duration::from_secs(5), async {
            let mut started = false;
            while let Some(event) = rx.recv().await {
                if let Event::Contact {
                    started: active,
                    turn,
                    ..
                } = event
                {
                    assert_eq!(turn, message_id);
                    if !active {
                        assert!(started);
                        return;
                    }
                    started = true;
                }
            }
            panic!("contact did not finish")
        })
        .await
        .map_err(io::Error::other)?;
        let snap = request(&app, "GET", "/snapshot", Value::Null).await?;
        let current = snap["assistants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == id)
            .unwrap();
        assert_eq!(current["unreadCount"], 1);
        assert_eq!(current["working"], false);
        let latest = request(
            &app,
            "GET",
            &format!("{path}/messages?limit=1"),
            Value::Null,
        )
        .await?;
        assert_eq!(latest["messages"][0]["text"], "已完成");
        let cursor = latest["nextCursor"].as_str().unwrap();
        let previous = request(
            &app,
            "GET",
            &format!("{path}/messages?before={cursor}"),
            Value::Null,
        )
        .await?;
        assert_eq!(previous["messages"][0]["messageID"], message_id);
        let marked = request(
            &app,
            "POST",
            &format!("{path}/read"),
            current["readTip"].clone(),
        )
        .await?;
        assert_eq!(marked["unreadCount"], 0);
        if n == 0 {
            let destination = dir.0.join("new-data");
            app.storage_settings("PUT", &json!({"dataDirectory":destination}))?;
            let reset = request(&app, "POST", &format!("{path}/reset"), Value::Null).await?;
            assert!(destination
                .join("assistants/sessions")
                .read_dir()?
                .next()
                .is_some());
            assert!(!destination.join("assistants/contacts.json").exists());
            assert_eq!(reset["historyCleared"], true);
            assert!(request(
                &app,
                "POST",
                &format!("{path}/read"),
                current["readTip"].clone()
            )
            .await
            .is_err());
            drop(app);
            app = Arc::new(Application::open(&dir.0)?);
        }
    }
    worker.await??;
    Ok(())
}
#[tokio::test]
async fn stale_contact_edits_cannot_replace_live_settings_or_wipe_history() -> io::Result<()> {
    let (_dir, app, _listener) = Project::open()?;
    let app = Arc::new(app);
    let draft = json!({"name":"独立助理","providerID":"connection","modelID":"vendor/model"});
    let first = request(&app, "POST", "", draft.clone()).await?;
    let id = first["id"].as_str().unwrap();
    let path = format!("/{id}");
    assert_eq!(app.contact_generation(id)?, 1);
    let current = request(
        &app,
        "PATCH",
        &path,
        json!({"expectedRevision":1,"name":"新名称","pinnedAt":23}),
    )
    .await?;
    assert_eq!(current["revision"], 2);
    assert_eq!(current["sessionID"], first["sessionID"]);
    for method in ["PATCH", "DELETE"] {
        assert!(request(
            &app,
            method,
            &path,
            json!({"expectedRevision":1,"name":"过期值"})
        )
        .await
        .is_err());
    }
    let snapshot = request(&app, "GET", "/snapshot", Value::Null).await?;
    assert!(snapshot["assistants"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b["id"] == id && b["name"] == "新名称"));
    let removed = request(&app, "DELETE", &path, json!({"expectedRevision":2})).await?;
    assert_eq!(removed["assistantID"], id);
    assert!(app.contact_generation(id).is_err());
    assert!(request(&app, "GET", &path, Value::Null).await.is_err());
    Ok(())
}
#[tokio::test]
async fn contact_attachments_keep_descriptors_and_reject_stale_generation() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let bot = request(
        &app,
        "POST",
        "",
        json!({"name":"助理","providerID":"connection","modelID":"vendor/model"}),
    )
    .await?;
    let id = bot["id"].as_str().unwrap();
    let transfer = gcode_core::transfer::Transfer::for_contact(
        &app.sessions.data_dir(),
        id.into(),
        app.contact_generation(id)?,
    )?;
    let headers = std::collections::HashMap::from([
        ("X-Content-Size".into(), "3".into()),
        (
            "X-Content-Sha256".into(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        ),
        ("X-Attachment-Filename".into(), "input.txt".into()),
        ("Content-Type".into(), "text/plain".into()),
    ]);
    let descriptor = transfer.upload(
        &format!("/api/gcode/assistants/{id}/contact/attachments/upload-1?generation=1"),
        &headers,
        &b"abc"[..],
    )?;
    app.sessions.set_data_dir(&dir.0.join("next"))?;
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, req) = receive(&listener)?;
        assert!(
            req["messages"].as_array().unwrap().last().unwrap()["content"]
                .to_string()
                .contains("abc")
        );
        respond(stream, json!({"content":"收到"}))
    });
    let (tx, mut rx) = mpsc::unbounded_channel();
    let body =
        json!({"messageID":"attachment1","parts":[{"type":"text","text":"附件"},descriptor]});
    app.assistant(
        "POST",
        &format!("/api/gcode/assistants/{id}/messages"),
        &body,
        move |_, event| {
            if matches!(event, Event::Contact { started: false, .. }) {
                let _ = tx.send(());
            }
        },
    )
    .await
    .unwrap()?;
    timeout(Duration::from_secs(5), rx.recv())
        .await
        .map_err(io::Error::other)?
        .unwrap();
    worker.await??;
    let page = request(&app, "GET", &format!("/{id}/contact/messages"), Value::Null).await?;
    assert_eq!(page["messages"][0]["parts"], body["parts"]);
    request(&app, "POST", &format!("/{id}/contact/reset"), Value::Null).await?;
    assert!(request(&app, "POST", &format!("/{id}/messages"), body)
        .await
        .is_err());
    Ok(())
}

#[test]
fn storage_switch_rejects_conflicting_assistant_directory_before_commit() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let old = app.sessions.data_dir();
    let next = dir.0.join("conflict");
    std::fs::create_dir(&next)?;
    std::fs::write(next.join("assistants"), "preserve")?;
    assert!(app
        .storage_settings("PUT", &json!({"dataDirectory":next}))
        .is_err());
    assert_eq!(app.sessions.data_dir(), old);
    assert_eq!(
        std::fs::read_to_string(next.join("assistants"))?,
        "preserve"
    );
    drop(app);
    assert_eq!(Application::open(&dir.0)?.sessions.data_dir(), old);
    Ok(())
}

#[tokio::test]
async fn builtin_can_be_customized_but_not_removed() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let app = Arc::new(app);
    let snap = request(&app, "GET", "/snapshot", Value::Null).await?;
    let bot = &snap["assistants"][0];
    assert_eq!(bot["builtIn"], true);
    assert_eq!(bot["name"], "我的 Bot");
    assert_eq!(bot["modelID"], "vendor/model");
    assert!(!bot["defaultPrompt"].as_str().unwrap().is_empty());
    let path = format!("/{}", bot["id"].as_str().unwrap());
    request(&app, "PATCH", &path, json!({"expectedRevision":1,"name":"Custom","defaultPrompt":"Plan","avatarSeed":"test","builtIn":false})).await?;
    drop(app);
    let app = Arc::new(Application::open(&dir.0)?);
    let snap = request(&app, "GET", "/snapshot", Value::Null).await?;
    assert_eq!(snap["assistants"].as_array().unwrap().len(), 1);
    let edited = &snap["assistants"][0];
    assert_eq!(edited["builtIn"], true);
    assert_eq!(edited["name"], "Custom");
    assert_eq!(edited["defaultPrompt"], "Plan");
    assert_eq!(edited["avatarSeed"], "test");
    assert_eq!(
        request(&app, "DELETE", &path, json!({"expectedRevision":2}))
            .await
            .unwrap_err()
            .kind(),
        io::ErrorKind::PermissionDenied
    );
    Ok(())
}

#[tokio::test]
async fn builtin_without_provider_is_editable_and_created_once() -> io::Result<()> {
    let (dir, _app, _listener) = Project::open()?;
    let app = Arc::new(Application::open(&dir.0.join("empty"))?);
    let (left, right) = tokio::join!(
        request(&app, "GET", "/snapshot", Value::Null),
        request(&app, "GET", "/snapshot", Value::Null)
    );
    let snap = left?;
    assert_eq!(snap, right?);
    assert_eq!(snap["assistants"].as_array().unwrap().len(), 1);
    let bot = &snap["assistants"][0];
    assert_eq!(bot["modelID"], "");
    let path = format!("/{}", bot["id"].as_str().unwrap());
    let edited = request(
        &app,
        "PATCH",
        &path,
        json!({"expectedRevision":1,"name":"Custom","defaultPrompt":""}),
    )
    .await?;
    assert_eq!(edited["defaultPrompt"], "");
    assert_eq!(
        request(&app, "GET", &path, Value::Null).await?["name"],
        "Custom"
    );
    Ok(())
}

#[tokio::test]
async fn group_uses_real_members_scopes_mentions_and_keeps_private_history_separate(
) -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut provider = app.models()?.connections().next().unwrap().clone();
    let mut other = provider.models[0].clone();
    other.id = "vendor/review".into();
    provider.models[0].metadata.input_types.push("image".into());
    provider.models.push(other);
    app.models()?
        .save(provider, gcode_ai::settings::Credential::Clear)
        .map_err(io::Error::other)?;
    let app = Arc::new(app);
    let lead=request(&app,"POST","",json!({"name":"主持","providerID":"connection","modelID":"vendor/model","defaultPrompt":"核实结论"})).await?;
    let peer=request(&app,"POST","",json!({"name":"测试","providerID":"connection","modelID":"vendor/review","defaultPrompt":"关注测试风险"})).await?;
    for ids in [
        json!([lead["id"]]),
        json!([lead["id"], lead["id"]]),
        json!([lead["id"], "unknown"]),
    ] {
        assert!(
            request(&app, "POST", "", json!({"name":"无效","memberIDs":ids}))
                .await
                .is_err()
        );
    }
    let group = request(
        &app,
        "POST",
        "",
        json!({"name":"评审","memberIDs":[lead["id"],peer["id"]],"mentionOnly":true}),
    )
    .await?;
    let path = format!("/{}", group["id"].as_str().unwrap());
    let peer_path = format!("/{}", peer["id"].as_str().unwrap());
    for edit in [
        json!({"expectedRevision":1,"name":"主持"}),
        json!({"expectedRevision":1,"enabled":false}),
    ] {
        assert!(request(&app, "PATCH", &peer_path, edit).await.is_err());
    }
    assert!(request(
        &app,
        "PATCH",
        &path,
        json!({"expectedRevision":1,"memberIDs":[lead["id"],group["id"]]})
    )
    .await
    .is_err());
    assert!(request(
        &app,
        "PATCH",
        &peer_path,
        json!({"expectedRevision":1,"memberIDs":[lead["id"],peer["id"]]})
    )
    .await
    .is_err());
    assert!(
        request(&app, "DELETE", &peer_path, json!({"expectedRevision":1}))
            .await
            .is_err()
    );
    assert!(request(
        &app,
        "POST",
        &format!("{path}/messages"),
        json!({"messageID":"ignored","parts":[{"type":"text","text":"无人"}]})
    )
    .await
    .is_err());
    let image = json!({"type":"file","url":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC","filename":"photo.png"});
    let error = request(
        &app,
        "POST",
        &format!("{path}/messages"),
        json!({"messageID":"peer_image","parts":[{"type":"text","text":"@测试 查看图片"}, image]}),
    )
    .await
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("group organizer"));

    let group_id = group["id"].as_str().unwrap();
    let generation = app.contact_generation(group_id)?;
    let transfer = gcode_core::transfer::Transfer::for_contact(
        &app.sessions.data_dir(),
        group_id.into(),
        generation,
    )?;
    let descriptor = transfer.upload(
        &format!(
            "/api/gcode/assistants/{group_id}/contact/attachments/upload-1?generation={generation}"
        ),
        &std::collections::HashMap::from([
            ("X-Content-Size".into(), "9".into()),
            (
                "X-Content-Sha256".into(),
                "22c11f0cb0b934caa06acdb517f158dc2866670dedc1b68b10dbce499af7bcf4".into(),
            ),
            ("X-Attachment-Filename".into(), "mentions.txt".into()),
            ("Content-Type".into(), "text/plain".into()),
        ]),
        &b"@Everyone"[..],
    )?;
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        for n in 0..3 {
            let (stream, req) = common::receive_json(&listener)?;
            let data = req["messages"].to_string();
            if n == 1 {
                assert_eq!(req["model"], "vendor/model");
                assert!(data.contains("核实结论") && data.contains("验证边界"));
                assert!(data.contains("data:image/png;base64,"));
                respond(stream, json!({"content":"汇总意见"}))?;
            } else {
                assert_eq!(req["model"], "vendor/review");
                assert!(data.contains("关注测试风险"));
                assert!(!data.contains("核实结论"));
                assert!(!data.contains("data:image/png;base64,"));
                if n == 2 {
                    assert!(data.contains("@Everyone") && data.contains("请复查"));
                }
                respond(stream, json!({"content":"验证边界"}))?;
            }
        }
        Ok(())
    });
    for (id, text, file) in [
        ("all", "@所有人 评审", image),
        ("one", "@测试 请复查", descriptor),
    ] {
        let (tx, mut rx) = mpsc::unbounded_channel();
        app.assistant(
            "POST",
            &format!("/api/gcode/assistants{path}/messages"),
            &json!({"messageID":id,"parts":[{"type":"text","text":text},file]}),
            move |_, e| {
                let _ = tx.send(e);
            },
        )
        .await
        .unwrap()?;
        timeout(Duration::from_secs(6), async {
            while let Some(event) = rx.recv().await {
                if matches!(event, Event::Contact { started: false, .. }) {
                    return;
                }
            }
            panic!("no group result");
        })
        .await?;
    }
    worker.await??;
    drop(app);
    let app = Arc::new(Application::open(&dir.0)?);
    let page = request(
        &app,
        "GET",
        &format!("{path}/contact/messages"),
        Value::Null,
    )
    .await?;
    let rows = page["messages"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[1]["role"], "peer");
    assert_eq!(rows[1]["fromAssistantID"], peer["id"]);
    assert_eq!(rows[1]["text"], "验证边界");
    assert_eq!(rows[2]["fromAssistantID"], lead["id"]);
    assert_eq!(rows[2]["text"], "汇总意见");
    assert_eq!(rows[4]["turnID"], "one");
    assert_eq!(
        request(
            &app,
            "GET",
            &format!("{peer_path}/contact/messages"),
            Value::Null
        )
        .await?["messages"],
        json!([])
    );
    Ok(())
}
