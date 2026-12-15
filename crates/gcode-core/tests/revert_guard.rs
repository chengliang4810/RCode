mod common;

use common::{receive, respond, Project};
use gcode_coding_agent::Event;
use gcode_core::Application;
use gcode_tools::TurnChanges;
use serde_json::json;
use std::{fs, io, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::timeout};

fn stage(app: &Application, sid: &str, target: &str) -> io::Result<()> {
    app.sessions
        .route(
            "POST",
            &format!("/api/session/{sid}/revert/stage"),
            &json!({"messageID":target,"expectedMessageID":null}),
        )
        .unwrap()?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn staged_revert_blocks_other_windows_until_commit() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut session = app.sessions.create(&dir.0)?;
    let sid = session.header().id.clone();
    session.append_message(json!({"role":"user","content":"visible turn"}))?;
    session.append_message(json!({"role":"assistant","content":"answer"}))?;
    let target = session.append_message(json!({"role":"user","content":"hidden turn"}))?;
    drop(session);
    let app = Arc::new(app);
    let other = Arc::clone(&app);
    stage(&app, &sid, &target)?;
    let file = app.sessions.resolve(&sid)?;
    let before = fs::read(&file)?;
    let path = format!("/api/session/{sid}/prompt");
    other
        .prompt(
            "POST",
            &path,
            &json!({"id":target,"text":"hidden turn"}),
            |_, _| {},
        )
        .await
        .unwrap()?;
    for body in [
        json!({"id":"msg_direct","text":"send"}),
        json!({"id":"msg_queue","text":"later","delivery":"queue"}),
        json!({"id":"msg_running","text":"now","delivery":"queue","requireRunning":true,"expectedRunID":"prior"}),
        json!({"id":"msg_cancel","text":"/plan cancel"}),
    ] {
        let err = other
            .prompt("POST", &path, &body, |_, _| {})
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::WouldBlock, "{body} {err}");
    }
    assert_eq!(fs::read(&file)?, before);
    listener.set_nonblocking(true)?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    app.sessions
        .route(
            "POST",
            &format!("/api/session/{sid}/revert/commit"),
            &json!({"expectedMessageID":target}),
        )
        .unwrap()?;
    let (tx, mut rx) = mpsc::unbounded_channel();
    other
        .prompt(
            "POST",
            &path,
            &json!({"id":"msg_direct","text":"after commit"}),
            move |_, event| {
                if let Event::Finished { error, cancelled } = event {
                    let _ = tx.send((error, cancelled));
                }
            },
        )
        .await
        .unwrap()?;
    let (socket, request) = receive(&listener)?;
    respond(socket, json!({"content":"done"}))?;
    let messages = request["messages"].to_string();
    assert!(messages.contains("visible turn"));
    assert!(messages.contains("after commit"));
    assert!(!messages.contains("hidden turn"));
    assert_eq!(
        timeout(Duration::from_secs(8), rx.recv()).await.unwrap(),
        Some((None, false))
    );
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn scheduled_continuation_rechecks_staging_after_dispatch_is_claimed() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    app.settings("PATCH", &json!({"projects":[{"id":"p","path":dir.0}]}))?;
    let mut session = app.sessions.create(&dir.0)?;
    let sid = session.header().id.clone();
    let target = session.append_message(json!({"role":"user","content":"original"}))?;
    drop(session);
    let path = "/api/projects/p/scheduled-tasks";
    app.schedule_route(
        "PUT",
        path,
        &json!({"task":{
            "id":"job","name":"scheduled","enabled":true,
            "schedule":{"kind":"interval","seconds":3600,"timezone":"UTC"},
            "execution":{"kind":"session","sessionId":sid,"prompt":"continue"}
        }}),
    )
    .unwrap()?;
    app.schedule_route("POST", &format!("{path}/job/run"), &json!(null))
        .unwrap()?;
    let dispatch = timeout(Duration::from_secs(5), app.next_dispatch())
        .await
        .unwrap()?;
    stage(&app, &sid, &target)?;
    let file = app.sessions.resolve(&sid)?;
    let before = fs::read(&file)?;
    let err = timeout(Duration::from_secs(5), app.dispatch(dispatch, |_| {}))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
    assert_eq!(fs::read(file)?, before);
    listener.set_nonblocking(true)?;
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    Ok(())
}

#[test]
fn staged_revert_only_blocks_undo_of_hidden_turns() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let mut session = app.sessions.create(&dir.0)?;
    let sid = session.header().id.clone();
    let root = app.sessions.data_dir().join("snapshots").join(&sid);
    let mut turns = Vec::new();
    for name in ["one.txt", "two.txt", "three.txt"] {
        let id = session.append_message(json!({"role":"user","content":name}))?;
        TurnChanges::open(&root, &id)?
            .execute(
                &dir.0,
                "write",
                &json!({"path":name,"content":id}),
                &false.into(),
                |_| {},
            )
            .map_err(io::Error::other)?;
        turns.push(id);
    }
    drop(session);
    stage(&app, &sid, &turns[1])?;
    let undo = |id: &str| {
        app.undo_changes(
            &dir.0,
            "POST",
            &format!("/api/session/{sid}/changes/undo"),
            &json!({"messageID":id}),
        )
        .unwrap()
    };
    undo(&turns[0])?;
    assert!(!dir.0.join("one.txt").exists());
    for (id, name) in turns[1..].iter().zip(["two.txt", "three.txt"]) {
        assert_eq!(undo(id).unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(fs::read_to_string(dir.0.join(name))?, *id);
    }
    app.sessions
        .route(
            "DELETE",
            &format!("/api/session/{sid}/revert"),
            &json!({"expectedMessageID":turns[1]}),
        )
        .unwrap()?;
    undo(&turns[1])?;
    assert!(!dir.0.join("two.txt").exists());
    Ok(())
}

#[test]
fn staging_a_correction_blocks_undo_of_its_visible_parent() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let mut session = app.sessions.create(&dir.0)?;
    let sid = session.header().id.clone();
    let parent = "msg_parent";
    let correction = "msg_correction";
    let input = |text: &str| gcode_ai::Message::User {
        text: text.into(),
        images: vec![],
    };
    gcode_sessions::history::record_delivery(
        &mut session,
        &input("first"),
        parent,
        None,
        parent,
        None,
    )?;
    session.append_message(json!({"role":"assistant","stopReason":"toolUse","content":[{"type":"toolCall","name":"write","id":"call","arguments":{"path":"file.txt","content":"saved"}}]}))?;
    let root = app.sessions.data_dir().join("snapshots").join(&sid);
    TurnChanges::open(&root, parent)?
        .execute(
            &dir.0,
            "write",
            &json!({"path":"file.txt","content":"saved"}),
            &false.into(),
            |_| {},
        )
        .map_err(io::Error::other)?;
    session.append_message(json!({"role":"toolResult","toolCallId":"call","toolName":"write","content":[{"type":"text","text":"done"}],"isError":false}))?;
    gcode_sessions::history::record_delivery(
        &mut session,
        &input("correct"),
        correction,
        None,
        parent,
        None,
    )?;
    session.append_message(json!({"role":"assistant","content":"done"}))?;
    assert_eq!(session.code_turn(correction)?, parent);
    drop(session);
    stage(&app, &sid, correction)?;
    let undo = |id: &str| {
        app.undo_changes(
            &dir.0,
            "POST",
            &format!("/api/session/{sid}/changes/undo"),
            &json!({"messageID":id}),
        )
        .unwrap()
    };
    for id in [parent, correction] {
        assert_eq!(undo(id).unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }
    assert_eq!(fs::read_to_string(dir.0.join("file.txt"))?, "saved");
    app.sessions
        .route(
            "DELETE",
            &format!("/api/session/{sid}/revert"),
            &json!({"expectedMessageID":correction}),
        )
        .unwrap()?;
    undo(parent)?;
    assert!(!dir.0.join("file.txt").exists());
    Ok(())
}
