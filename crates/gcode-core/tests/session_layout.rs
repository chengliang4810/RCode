mod common;
use common::{receive, respond, Project};
use gcode_agent::Delivery;
use gcode_ai::Message;
use gcode_core::{Application, Submission};
use serde_json::{json, Value};
use std::{fs, io};

const UNREAD: &str = "/api/gcode/session-unread";
const FOLDERS: &str = "/api/session-folders";
const ORDER: &str = "/api/session-folders/order";

#[tokio::test]
async fn completion_manual_mark_and_stale_reads_survive_restart() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let session = app.sessions.create(&dir.0)?;
    let id = session.header().id.clone();
    let path = format!("{UNREAD}/{id}");
    let server = tokio::task::spawn_blocking(move || {
        let (stream, _) = receive(&listener)?;
        respond(stream, json!({"content":"done"}))
    });
    let submission = Submission {
        session,
        connection: "connection".into(),
        model: "vendor/model".into(),
        effort: None,
        input: Message::User {
            text: "检查".into(),
            images: vec![],
        },
        delivery: Delivery::Steer,
    };
    assert_eq!(app.submit(submission, |_| {}).await?, "done");
    server.await??;
    let snapshot = app.session_layout("GET", UNREAD, &Value::Null)?;
    assert_eq!(snapshot["sessions"][&id]["unreadCount"], 1);
    assert_eq!(snapshot["sessions"][&id]["manual"], false);
    let marked = app.session_layout("PUT", &path, &json!({"unread":true}))?;
    assert_eq!(marked["sessions"][&id]["manual"], true);
    let stale = app.session_layout(
        "PUT",
        &path,
        &json!({"unread":false,"expectedRevision":snapshot["revision"]}),
    )?;
    assert_eq!(stale, marked);
    drop(app);
    let app = Application::open(&dir.0)?;
    assert_eq!(app.session_layout("GET", UNREAD, &Value::Null)?, marked);
    let cleared = app.session_layout(
        "PUT",
        &path,
        &json!({"unread":false,"expectedRevision":marked["revision"]}),
    )?;
    assert_eq!(cleared["sessions"][&id]["unreadCount"], 0);
    assert_eq!(cleared["sessions"][&id]["manual"], false);
    assert!(app
        .session_layout("PUT", &path, &json!({"unread":false}))
        .is_err());
    Ok(())
}

#[test]
fn scope_order_reopen_without_replacing_other_scopes() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let write = |scope: &str, order: Value, first: bool| {
        app.session_layout(
            "POST",
            ORDER,
            &json!({"scopeKey":scope,"order":order,"activity":{"two":44},"onlyIfAbsent":first}),
        )
    };
    let first = write("project", json!(["two", "one", "two"]), true)?;
    assert_eq!(
        first["sessionOrderByScope"]["project"],
        json!(["two", "one"])
    );
    assert_eq!(write("project", json!([]), true)?, first);
    let second = write("__pinned__", json!(["one"]), false)?;
    assert_eq!(second["revision"], 2);
    assert_eq!(
        second["sessionOrderByScope"]["project"],
        first["sessionOrderByScope"]["project"]
    );
    assert!(write("project", json!([1]), false).is_err());
    drop(app);
    let app = Application::open(&dir.0)?;
    assert!(app.session_layout("GET", FOLDERS, &Value::Null).is_err());
    assert_eq!(app.session_layout("GET", ORDER, &Value::Null)?, second);
    let file = app.sessions.data_dir().join("session-order.json");
    fs::write(&file, b"broken")?;
    assert!(app.session_layout("GET", ORDER, &Value::Null).is_err());
    assert_eq!(fs::read(file)?, b"broken");
    Ok(())
}

#[tokio::test]
async fn worktree_order_is_scoped_idempotent_and_durable() -> io::Result<()> {
    let (dir, app, _) = Project::open()?;
    let route = "/api/gcode/message-queue/worktrees/order";
    let get = format!("{route}?projectDirectory=%2Frepo%2Ba");
    let update = json!({"projectDirectory":"/repo+a","requestID":"one","expectedRevision":0,"orderedPaths":["/b","/a"]});
    assert_eq!(
        app.session_layout("GET", &get, &Value::Null)?["revision"],
        0
    );
    let saved = app.session_layout("PUT", route, &update)?;
    assert_eq!(saved["revision"], 1);
    assert_eq!(app.session_layout("PUT", route, &update)?, saved);
    let mut stale = update;
    stale["requestID"] = "two".into();
    assert_eq!(
        app.session_layout("PUT", route, &stale).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    stale["expectedRevision"] = 1.into();
    stale["orderedPaths"] = json!(["/a", "/a"]);
    assert!(app.session_layout("PUT", route, &stale).is_err());
    drop(app);
    let app = Application::open(&dir.0)?;
    assert_eq!(app.session_layout("GET", &get, &Value::Null)?, saved);
    assert_eq!(
        app.session_layout(
            "GET",
            &format!("{route}?projectDirectory=other"),
            &Value::Null
        )?["revision"],
        0
    );
    Ok(())
}

#[test]
fn permanent_delete_removes_owned_layout_snapshots_and_pin() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let sid = app.sessions.create(&dir.0)?.header().id.clone();
    let snapshots = app.sessions.data_dir().join("snapshots").join(&sid);
    let turn = snapshots.join("turn-1-changes");
    fs::create_dir_all(&turn)?;
    fs::write(turn.join("changes.json"), b"{}")?;
    app.session_layout("PUT", &format!("{UNREAD}/{sid}"), &json!({"unread":true}))?;
    app.session_layout(
        "POST",
        ORDER,
        &json!({"scopeKey":"project","order":[sid,"other"],"activity":{sid.clone():1}}),
    )?;
    let pin = format!("/api/gcode/session-index/session/{sid}/pin");
    app.sessions.route("POST", &pin, &Value::Null).unwrap()?;
    let value = app.delete_session(&sid, &dir.0, true, |_, _| {})?;
    assert_eq!(value["success"], true);
    assert_eq!(value["layout"], true);
    assert!(!snapshots.exists());
    assert!(app.sessions.resolve(&sid).is_err());
    assert!(app.session_layout("GET", UNREAD, &Value::Null)?["sessions"][&sid].is_null());
    assert_eq!(
        app.session_layout("GET", ORDER, &Value::Null)?["sessionOrderByScope"]["project"],
        json!(["other"])
    );
    Ok(())
}

#[tokio::test]
async fn assistant_in_project_directory_never_writes_project_unread() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let mut repo = gcode_sessions::Repository::open(app.sessions.config_dir())?;
    let session = repo.namespace("assistants")?.create(&dir.0)?;
    let id = session.header().id.clone();
    let server = tokio::task::spawn_blocking(move || {
        let (stream, _) = receive(&listener)?;
        respond(stream, json!({"content":"done"}))
    });
    let submission = Submission {
        session,
        connection: "connection".into(),
        model: "vendor/model".into(),
        effort: None,
        input: Message::User {
            text: "检查".into(),
            images: vec![],
        },
        delivery: Delivery::Steer,
    };
    assert_eq!(app.submit(submission, |_| {}).await?, "done");
    server.await??;
    let snapshot = app.session_layout("GET", UNREAD, &Value::Null)?;
    assert!(snapshot["sessions"][&id].is_null());
    Ok(())
}
