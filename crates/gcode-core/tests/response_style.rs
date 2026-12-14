mod common;
use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use gcode_core::Application;
use gcode_sessions::Body;
use serde_json::{json, Value};
use std::{io, net::TcpListener, sync::Arc, time::Duration};

async fn turn(
    app: &Arc<Application>,
    listener: &TcpListener,
    sid: &str,
    text: &str,
) -> io::Result<Value> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    app.prompt(
        "POST",
        &format!("/api/session/{sid}/prompt"),
        &json!({"id":gcode_sessions::new_message_id()?, "text":text}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    let (socket, body) = receive(listener)?;
    respond(socket, json!({"content":"ok"}))?;
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(8), rx.recv()).await?,
        Some((None, false))
    );
    Ok(body["messages"].clone())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_message_style_survives_restart_and_compaction_privately() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let id = app.sessions.create(&dir.0)?.header().id.clone();
    let app = Arc::new(app);
    let custom = "每次答复先列出关键结论";
    app.settings("PATCH",&json!({"responseStyleEnabled":true,"responseStylePreset":"custom","responseStyleCustomInstructions":custom}))?;
    let request = turn(&app, &listener, &id, "第一条").await?;
    let first = request.as_array().unwrap().last().unwrap();
    assert_eq!(first["role"], "user");
    assert!(first["content"].to_string().contains(custom));
    assert!(first["content"].to_string().contains("第一条"));
    drop(app);
    let app = Arc::new(Application::open(&dir.0)?);
    app.settings("PATCH", &json!({"responseStyleEnabled":false}))?;
    let second = turn(&app, &listener, &id, "第二条").await?;
    assert_eq!(second.to_string().matches(custom).count(), 1);
    assert!(!second
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .to_string()
        .contains(custom));
    let view = app
        .sessions
        .route("GET", &format!("/api/session/{id}/message"), &Value::Null)
        .unwrap()?;
    assert!(!view.to_string().contains(custom));
    assert_eq!(view["data"][3]["parts"][0]["text"], "第一条");
    let search = app
        .sessions
        .route(
            "GET",
            &format!("/api/gcode/content-search?q={custom}"),
            &Value::Null,
        )
        .unwrap()?;
    assert_eq!(search["hits"], json!([]));
    app.sessions.resume(&id)?.append(Body::Compaction {
        summary: "保留历史".into(),
        first_kept_entry_id: view["data"][1]["id"].as_str().unwrap().into(),
        tokens_before: 500,
        extra: Default::default(),
    })?;
    let third = turn(&app, &listener, &id, "第三条").await?;
    assert_eq!(third.to_string().matches(custom).count(), 1);
    assert!(!third.to_string().contains("第一条"));
    let fresh = app.sessions.create(&dir.0)?.header().id.clone();
    let request = turn(&app, &listener, &fresh, "新会话").await?;
    assert!(!request.to_string().contains(custom));
    assert!(!dir.0.join(".gcode/AGENTS.md").exists());
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn style_presets_are_distinct_and_custom_is_opt_in() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let mut seen = std::collections::HashSet::new();
    for preset in [
        "concise",
        "detailed",
        "mentor",
        "pushback",
        "noFiller",
        "matchEnergy",
        "warmPeer",
    ] {
        app.settings("PATCH", &json!({"responseStyleEnabled":true,"responseStylePreset":preset,"responseStyleCustomInstructions":"customonly"}))?;
        let id = app.sessions.create(&dir.0)?.header().id.clone();
        let messages = turn(&app, &listener, &id, "请检查").await?;
        let input = messages.as_array().unwrap().last().unwrap()["content"].to_string();
        assert!(input.contains("<response_style>"));
        assert!(!input.contains("customonly"));
        assert!(seen.insert(input));
    }
    for invalid in [
        json!({"responseStyleEnabled":"true"}),
        json!({"responseStylePreset":"bad"}),
        json!({"responseStyleCustomInstructions":"😀".repeat(100_001)}),
    ] {
        assert!(app.settings("PATCH", &invalid).is_err());
    }
    Ok(())
}
