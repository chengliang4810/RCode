mod common;
use gcode_core::Application;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, ErrorKind},
    path::PathBuf,
    time::Duration,
};

struct Home(PathBuf);

impl Home {
    fn new() -> io::Result<Self> {
        let root =
            std::env::temp_dir().join(format!("gcode-retention-{}", gcode_sessions::new_run_id()?));
        fs::create_dir(&root)?;
        Ok(Self(root))
    }
    fn open(&self) -> io::Result<Application> {
        Application::open(&self.0)
    }
    fn state(&self) -> PathBuf {
        self.0.join(".gcode/retention-state.json")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn old(app: &Application, home: &Home, day: u8) -> io::Result<String> {
    let project = home.0.join(if day.is_multiple_of(2) {
        "项目甲"
    } else {
        "项目乙"
    });
    fs::create_dir_all(&project)?;
    let mut session = app.sessions.create(&project)?;
    session.rename(&format!("历史记录 {day}"))?;
    let id = session.header().id.clone();
    let path = session.path().to_owned();
    drop(session);
    age(&path, day)?;
    Ok(id)
}

fn age(path: &std::path::Path, day: u8) -> io::Result<()> {
    let mut data = String::new();
    for line in fs::read_to_string(path)?.lines() {
        let mut event: Value = serde_json::from_str(line)?;
        event["timestamp"] = json!(format!("2020-01-{day:02}T12:00:00.000Z"));
        data.push_str(&event.to_string());
        data.push('\n');
    }
    fs::write(path, data)
}

fn recent(app: &Application, home: &Home) -> io::Result<Vec<String>> {
    [23, 25, 21, 24, 22]
        .into_iter()
        .map(|day| old(app, home, day))
        .collect()
}

fn route(app: &Application, action: &str, body: Value) -> io::Result<Value> {
    let method = if action == "status" { "GET" } else { "POST" };
    app.retention_request(
        method,
        &format!("/api/session/retention/{action}"),
        &body,
        |_, _| {},
    )
}

fn preview(app: &Application) -> io::Result<Value> {
    route(app, "preview", json!({"protectedIDs":[]}))
}

fn run(app: &Application, plan: &Value) -> io::Result<Value> {
    route(
        app,
        "run",
        json!({"planID":plan["planID"],"protectedIDs":[]}),
    )
}

fn ids(app: &Application, archived: bool) -> io::Result<BTreeSet<String>> {
    let page = app.sessions.list(None, archived, "", 0, 100)?;
    assert!(page.errors.is_empty(), "{:?}", page.errors);
    Ok(page.items.into_iter().map(|s| s.id).collect())
}

fn completed(result: &Value, target: &str, action: &str) {
    let rows = result["results"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{result}");
    assert_eq!(rows[0]["id"], target);
    assert_eq!(rows[0]["action"], action);
    assert_eq!(rows[0]["status"], "completed");
}

#[test]
fn automatic_archive_preserves_global_five_and_respects_restart_and_daily_interval(
) -> io::Result<()> {
    let home = Home::new()?;
    let app = home.open()?;
    let keep: BTreeSet<_> = recent(&app, &home)?.into_iter().collect();
    let first = old(&app, &home, 3)?;
    let settings = app.settings("GET", &Value::Null)?;
    assert_eq!(settings["autoDeleteEnabled"], false);
    assert_eq!(settings["autoDeleteAfterDays"], 30);
    assert_eq!(settings["sessionRetentionAction"], "archive");
    for mut invalid in [
        json!({"autoDeleteAfterDays":0}),
        json!({"autoDeleteAfterDays":366}),
        json!({"autoDeleteAfterDays":1.5}),
        json!({"sessionRetentionAction":"remove"}),
        json!({"autoDeleteEnabled":1}),
    ] {
        invalid["expectedRetention"] = prefs();
        assert!(app.settings("PUT", &invalid).is_err());
    }
    assert_eq!(app.settings("GET", &Value::Null)?, settings);
    assert!(app.check_retention(|_, _| {})?.is_none());
    assert!(ids(&app, true)?.is_empty());
    app.settings(
        "PUT",
        &json!({"autoDeleteEnabled":true,"expectedRetention":prefs()}),
    )?;
    let report = app.check_retention(|_, _| {})?.unwrap();
    completed(&report, &first, "archive");
    assert_eq!(ids(&app, false)?, keep);
    assert_eq!(ids(&app, true)?, BTreeSet::from([first.clone()]));
    let second = old(&app, &home, 2)?;
    drop(app);
    let app = home.open()?;
    let status = route(&app, "status", Value::Null)?;
    assert_eq!(status["lastRunAt"], report["lastRunAt"]);
    completed(&status, &first, "archive");
    assert!(app.check_retention(|_, _| {})?.is_none());
    assert!(ids(&app, false)?.contains(&second));
    drop(app);
    let mut state: Value = serde_json::from_slice(&fs::read(home.state())?)?;
    state["lastAutoAt"] = json!(state["lastAutoAt"].as_i64().unwrap() - 86_401_000);
    fs::write(home.state(), serde_json::to_vec(&state)?)?;
    let app = home.open()?;
    completed(
        &app.check_retention(|_, _| {})?.unwrap(),
        &second,
        "archive",
    );
    assert_eq!(ids(&app, false)?, keep);
    assert_eq!(ids(&app, true)?, BTreeSet::from([first, second]));
    Ok(())
}

fn prefs() -> Value {
    json!({"autoDeleteEnabled":false,"autoDeleteAfterDays":30,"sessionRetentionAction":"archive"})
}

#[test]
fn completed_retention_events_match_reopened_sessions() -> io::Result<()> {
    for (automatic, action) in [
        (true, "archive"),
        (false, "archive"),
        (true, "delete"),
        (false, "delete"),
    ] {
        let home = Home::new()?;
        let app = home.open()?;
        app.settings(
            "PUT",
            &json!({
                "autoDeleteEnabled":automatic,
                "sessionRetentionAction":action,
                "expectedRetention":prefs()
            }),
        )?;
        let keep: BTreeSet<_> = recent(&app, &home)?.into_iter().collect();
        let mut targets = BTreeSet::from([old(&app, &home, 1)?, old(&app, &home, 2)?]);
        let events = std::cell::RefCell::new(Vec::new());
        let emit = |directory: &str, event: Value| {
            assert_eq!(event["type"], "gcode:session-index-changed");
            assert_eq!(event["properties"]["directory"], directory);
            events.borrow_mut().push(event);
        };
        if automatic {
            assert!(app.check_retention(emit)?.is_some());
            assert!(app.check_retention(emit)?.is_none());
        } else {
            let plan = preview(&app)?;
            let body = json!({"planID":plan["planID"],"protectedIDs":[]});
            for _ in 0..2 {
                app.retention_request("POST", "/api/session/retention/run", &body, emit)?;
            }
        }
        drop(app);
        let app = home.open()?;
        assert_eq!(ids(&app, false)?, keep);
        let archived = ids(&app, true)?;
        for event in events.into_inner() {
            let properties = &event["properties"];
            let id = properties["sessionID"].as_str().unwrap();
            assert!(targets.remove(id));
            if action == "delete" {
                assert_eq!(properties["deleted"], true);
                assert!(properties.get("archivedAt").is_none());
                assert!(!archived.contains(id));
                assert!(app.sessions.snapshot(id).is_err());
            } else {
                assert!(properties.get("deleted").is_none());
                assert!(archived.contains(id));
                let session = app.sessions.snapshot(id)?;
                let info = gcode_sessions::projection::session_info(&session)?;
                assert!(properties["archivedAt"].as_i64().unwrap() > 0);
                assert_eq!(properties["archivedAt"], info["time"]["archived"]);
                let receipt = app
                    .sessions
                    .retention_receipt(event["id"].as_str().unwrap())?;
                assert_eq!(
                    receipt.unwrap().archived_at(),
                    properties["archivedAt"].as_i64()
                );
            }
        }
        assert!(targets.is_empty());
    }
    Ok(())
}

#[test]
fn retention_rechecks_scheduled_bindings_during_each_batch() -> io::Result<()> {
    use gcode_automation::{Schedule, SessionPolicy, Status, Task};
    for action in ["archive", "delete"] {
        let home = Home::new()?;
        let app = home.open()?;
        app.settings("PUT", &json!({"autoDeleteEnabled":true,"sessionRetentionAction":action,"expectedRetention":prefs()}))?;
        recent(&app, &home)?;
        let paused = old(&app, &home, 4)?;
        let ordinary = old(&app, &home, 3)?;
        let late = old(&app, &home, 2)?;
        let during = old(&app, &home, 1)?;
        let task = |app: &Application, sid: &str, enabled| -> io::Result<Task> {
            let session = app.sessions.snapshot(sid)?;
            Ok(Task {
                id: sid.to_owned(),
                name: "定期检查".into(),
                project: session.header().cwd.clone(),
                model: "provider/model".into(),
                effort: None,
                prompt: "检查".into(),
                timezone: "UTC".into(),
                schedule: Schedule::Interval(60),
                session: SessionPolicy::Continue(sid.to_owned()),
                enabled,
            })
        };
        let bind = |app: &Application, sid: &str, enabled| {
            app.schedule(|s| s.save(task(app, sid, enabled)?, 1_700_000_000))
        };
        bind(&app, &paused, false)?;
        drop(app);
        let app = home.open()?;
        let plan = preview(&app)?;
        assert_eq!(plan["count"], 3);
        bind(&app, &late, true)?;
        let report = app.retention_request(
            "POST",
            "/api/session/retention/run",
            &json!({"planID":plan["planID"],"protectedIDs":[]}),
            |_, event| {
                assert_eq!(event["properties"]["sessionID"], ordinary);
                bind(&app, &during, true).unwrap();
            },
        )?;
        let rows = report["results"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        for id in [&late, &during] {
            assert!(rows
                .iter()
                .any(|row| row["id"] == *id && row["status"] == "skipped"));
        }
        let current = ids(&app, false)?;
        assert!(!current.contains(&ordinary));
        for id in [&paused, &late, &during] {
            assert!(current.contains(id));
        }
        assert_eq!(preview(&app)?["count"], 0);
        app.schedule(|s| s.remove(&paused))?;
        app.schedule(|s| s.enqueue_adhoc(task(&app, &paused, true)?, 1_700_000_000, Value::Null))?;
        assert_eq!(preview(&app)?["count"], 0);
        let run = app.schedule(|s| Ok(s.claim_due(1_700_000_000)?.unwrap().run))?;
        assert!(run.adhoc);
        app.stop_task(&run.task_id, &run.id)?;
        assert_eq!(preview(&app)?["count"], 0);
        app.schedule(|s| s.finish(&run.task_id, &run.id, Status::Stopped, 1_700_000_001))?;
        completed(&app.check_retention(|_, _| {})?.unwrap(), &paused, action);
        let current = ids(&app, false)?;
        assert!(current.contains(&late) && current.contains(&during));
    }
    Ok(())
}

#[tokio::test]
async fn detached_command_protects_its_session_until_the_process_stops() -> io::Result<()> {
    use common::{receive, respond, Project};
    use gcode_coding_agent::Event;
    use std::sync::Arc;
    use tokio::{
        sync::mpsc,
        time::{sleep, timeout},
    };
    let (dir, app, listener) = Project::open()?;
    let app = Arc::new(app);
    let session = app.sessions.create(&dir.0)?;
    let id = session.header().id.clone();
    let path = session.path().to_owned();
    drop(session);
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, _) = receive(&listener)?;
        let command = if cfg!(windows) {
            "[Console]::WriteLine('ready'); Start-Sleep 20"
        } else {
            "echo ready; sleep 20"
        };
        let args = json!({"command":command,"run_in_background":true});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"job","type":"function","function":{"name":"bash","arguments":args.to_string()}}]}),
        )?;
        let (stream, req) = receive(&listener)?;
        assert!(req["messages"].to_string().contains("task_id"));
        respond(stream, json!({"content":"done"}))
    });
    let (tx, mut rx) = mpsc::unbounded_channel();
    let endpoint = format!("/api/session/{id}");
    app.prompt(
        "POST",
        &format!("{endpoint}/prompt"),
        &json!({"id":"msg_start","text":"start"}),
        move |_, event| {
            if let Event::Finished { error, cancelled } = event {
                let _ = tx.send((error, cancelled));
            }
        },
    )
    .await
    .unwrap()?;
    worker.await??;
    assert!(app.running(&id)?.is_some());
    let status = format!("{endpoint}/commands/status");
    let commands = format!("{endpoint}/commands");
    let command_id = timeout(Duration::from_secs(6), async {
        loop {
            let rows = app
                .prompt("GET", &commands, &Value::Null, |_, _| {})
                .await
                .unwrap()
                .unwrap();
            if rows["commands"][0]["output"]
                .as_str()
                .is_some_and(|s| s.contains("ready"))
            {
                break rows["commands"][0]["id"].clone();
            }
            sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .map_err(io::Error::other)?;
    age(&path, 1)?;
    for _ in 0..5 {
        app.sessions.create(&dir.0)?;
    }
    app.settings("PUT",&json!({"autoDeleteEnabled":true,"sessionRetentionAction":"delete","expectedRetention":prefs()}))?;
    assert_eq!(preview(&app)?["count"], 0);
    assert_eq!(
        app.check_retention(|_, _| {})?.unwrap()["results"],
        json!([])
    );
    assert!(ids(&app, false)?.contains(&id));
    app.prompt(
        "POST",
        &format!("{endpoint}/commands/stop"),
        &json!({"id":command_id}),
        |_, _| {},
    )
    .await
    .unwrap()?;
    assert_eq!(
        timeout(Duration::from_secs(6), rx.recv())
            .await
            .map_err(io::Error::other)?,
        Some((None, false))
    );
    timeout(Duration::from_secs(6), async {
        loop {
            let rows = app
                .prompt("GET", &status, &Value::Null, |_, _| {})
                .await
                .unwrap()
                .unwrap();
            if rows["commands"][0]["status"] == "stopped" {
                break;
            }
            sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .map_err(io::Error::other)?;
    let plan = preview(&app)?;
    assert_eq!(plan["count"], 1);
    completed(&run(&app, &plan)?, &id, "delete");
    assert!(!path.exists());
    Ok(())
}

#[test]
fn settings_conflict_restart_and_delete_obey_exact_preview_scope() -> io::Result<()> {
    let home = Home::new()?;
    let app = home.open()?;
    let keep = recent(&app, &home)?;
    let selected = old(&app, &home, 1)?;
    let untouched = old(&app, &home, 2)?;
    let archived = old(&app, &home, 3)?;
    app.sessions.archive(&archived, true)?;
    let before = preview(&app)?;
    assert_eq!(before["count"], 2);
    assert_eq!(before["action"], "archive");
    assert_eq!(
        app.settings("PUT", &json!({"sessionRetentionAction":"delete"}))
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    app.settings(
        "PUT",
        &json!({"sessionRetentionAction":"delete","expectedRetention":prefs()}),
    )?;
    assert_eq!(
        app.settings(
            "PATCH",
            &json!({"autoDeleteAfterDays":1,"expectedRetention":prefs()})
        )
        .unwrap_err()
        .kind(),
        ErrorKind::WouldBlock
    );
    assert_eq!(
        run(&app, &before).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );
    let prior = preview(&app)?;
    assert_eq!(prior["action"], "delete");
    assert_eq!(prior["count"], 2);
    drop(app);
    let app = home.open()?;
    assert_eq!(run(&app, &prior).unwrap_err().kind(), ErrorKind::WouldBlock);
    let exact = route(
        &app,
        "preview",
        json!({"protectedIDs":[],"ids":[selected,archived,keep[0]]}),
    )?;
    assert_eq!(exact["count"], 1);
    let another = old(&app, &home, 4)?;
    let emitted = std::cell::RefCell::new(Vec::new());
    let report = app.retention_request(
        "POST",
        "/api/session/retention/run",
        &json!({"planID":exact["planID"],"protectedIDs":[]}),
        |dir, event| emitted.borrow_mut().push((dir.to_owned(), event)),
    )?;
    completed(&report, &selected, "delete");
    let emitted = emitted.into_inner();
    assert_eq!(emitted.len(), 1);
    assert_eq!(emitted[0].1["type"], "gcode:session-index-changed");
    assert_eq!(emitted[0].1["properties"]["sessionID"], selected);
    assert_eq!(emitted[0].1["properties"]["directory"], emitted[0].0);
    assert!(app.sessions.snapshot(&selected).is_err());
    assert_eq!(ids(&app, true)?, BTreeSet::from([archived]));
    assert_eq!(
        ids(&app, false)?,
        keep.into_iter().chain([untouched, another]).collect()
    );
    drop(app);
    let mut journal: Value = serde_json::from_slice(&fs::read(home.state())?)?;
    journal["results"][0]["status"] = json!("uncertain");
    fs::write(home.state(), serde_json::to_vec(&journal)?)?;
    let app = home.open()?;
    assert_eq!(route(&app, "status", Value::Null)?, report);
    assert_eq!(run(&app, &exact)?, report);
    drop(app);
    journal["planID"] = json!(gcode_sessions::new_run_id()?);
    fs::write(home.state(), serde_json::to_vec(&journal)?)?;
    let app = home.open()?;
    let unknown = route(&app, "status", Value::Null)?;
    assert_eq!(unknown["results"][0]["status"], "uncertain");
    Ok(())
}

const UNREAD: &str = "/api/gcode/session-unread";
const ORDER: &str = "/api/session-folders/order";

#[test]
fn retention_cleans_only_deleted_layout_and_flags_once_per_batch() -> io::Result<()> {
    for (automatic, action) in [(true, "delete"), (false, "delete"), (false, "archive")] {
        let home = Home::new()?;
        let app = home.open()?;
        app.settings("PUT", &json!({"autoDeleteEnabled":automatic,"sessionRetentionAction":action,"expectedRetention":prefs()}))?;
        recent(&app, &home)?;
        let a = old(&app, &home, 1)?;
        let b = old(&app, &home, 2)?;
        let keep = old(&app, &home, 3)?;
        let cwd = app.sessions.snapshot(&a)?.header().cwd.clone();
        let index = format!("/api/gcode/session-index/session/{a}");
        app.sessions
            .route("POST", &format!("{index}/settle"), &Value::Null)
            .unwrap()?;
        let settled = |app: &Application| -> io::Result<bool> {
            let row = app.sessions.route("GET", &index, &Value::Null).unwrap()?;
            Ok(row["session"]["time"]["settled"].is_number())
        };
        assert!(settled(&app)?);
        for sid in [&a, &b, &keep] {
            app.session_layout("PUT", &format!("{UNREAD}/{sid}"), &json!({"unread":true}))?;
        }
        app.session_layout("POST",ORDER,&json!({
            "scopeKey":"project","order":[a,keep,b],"activity":{(a.clone()):1,(b.clone()):2,(keep.clone()):3}
        }))?;
        let pin = format!("/api/gcode/session-index/session/{keep}/pin");
        app.sessions.route("POST", &pin, &Value::Null).unwrap()?;
        let report = if automatic {
            app.check_retention(|_, _| {})?.unwrap()
        } else {
            run(&app, &preview(&app)?)?
        };
        let rows = report["results"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r["status"] == "completed"));
        let unread = app.session_layout("GET", UNREAD, &Value::Null)?;
        let order = app.session_layout("GET", ORDER, &Value::Null)?;
        if action == "archive" {
            assert_eq!(unread["revision"], 3);
            assert_eq!(order["revision"], 1);
            assert!(settled(&app)?);
            continue;
        }
        assert_eq!(unread["revision"], 4);
        assert_eq!(unread["sessions"].as_object().unwrap().len(), 1);
        assert_eq!(unread["sessions"][&keep]["manual"], true);
        assert_eq!(order["revision"], 2);
        assert_eq!(order["sessionOrderByScope"]["project"], json!([keep]));
        assert_eq!(
            order["sessionOrderActivityByScope"]["project"],
            json!({(keep.clone()):3})
        );
        app.sessions
            .route(
                "POST",
                "/api/session",
                &json!({"id":a,"location":{"directory":cwd}}),
            )
            .unwrap()?;
        assert!(!settled(&app)?);
        app.session_layout("PUT", &format!("{UNREAD}/{a}"), &json!({"unread":true}))?;
        let mut journal: Value = serde_json::from_slice(&fs::read(home.state())?)?;
        for row in journal["results"].as_array_mut().unwrap() {
            row["status"] = json!("uncertain");
        }
        fs::write(home.state(), serde_json::to_vec(&journal)?)?;
        drop(app);
        let app = home.open()?;
        assert_eq!(route(&app, "status", Value::Null)?, report);
        let after = app.session_layout("GET", UNREAD, &Value::Null)?;
        assert_eq!(after["sessions"][&a]["manual"], true);
        assert_eq!(after["revision"], 5);
        assert_eq!(app.session_layout("GET", ORDER, &Value::Null)?, order);
    }
    Ok(())
}

#[test]
fn failed_deletion_and_archived_child_keep_their_parent_layout() -> io::Result<()> {
    let home = Home::new()?;
    let app = home.open()?;
    app.settings(
        "PUT",
        &json!({"sessionRetentionAction":"delete","expectedRetention":prefs()}),
    )?;
    recent(&app, &home)?;
    let parent = old(&app, &home, 1)?;
    let blocked = old(&app, &home, 2)?;
    let deleted = old(&app, &home, 3)?;
    let mut child = app.sessions.create(&home.0)?;
    child.set_parent(&parent, "worker")?;
    child.archive(true)?;
    drop(child);
    let owner = app.sessions.data_dir().join("snapshots").join(&blocked);
    fs::create_dir_all(&owner)?;
    fs::write(owner.join("unrelated"), "keep")?;
    app.session_layout(
        "POST",
        ORDER,
        &json!({"scopeKey":"project","order":[blocked,parent,deleted],"activity":{}}),
    )?;
    let report = run(&app, &preview(&app)?)?;
    let rows = report["results"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows
        .iter()
        .any(|r| r["id"] == blocked && r["status"] == "failed"));
    assert!(rows
        .iter()
        .any(|r| r["id"] == deleted && r["status"] == "completed"));
    assert_eq!(
        app.session_layout("GET", ORDER, &Value::Null)?["sessionOrderByScope"]["project"],
        json!([blocked, parent])
    );
    assert_eq!(fs::read_to_string(owner.join("unrelated"))?, "keep");
    Ok(())
}

#[test]
fn interrupted_layout_cleanup_is_visible_and_retries_only_metadata() -> io::Result<()> {
    let home = Home::new()?;
    let app = home.open()?;
    app.settings(
        "PUT",
        &json!({"sessionRetentionAction":"delete","expectedRetention":prefs()}),
    )?;
    recent(&app, &home)?;
    let id = old(&app, &home, 1)?;
    app.session_layout("PUT", &format!("{UNREAD}/{id}"), &json!({"unread":true}))?;
    app.session_layout(
        "POST",
        ORDER,
        &json!({"scopeKey":"project","order":[id],"activity":{}}),
    )?;
    let path = app.sessions.config_dir().join("session-unread.json");
    let saved = fs::read(&path)?;
    fs::write(&path, "!")?;
    let report = run(&app, &preview(&app)?)?;
    let row = &report["results"][0];
    assert_eq!(row["status"], "uncertain");
    assert_eq!(row["deletionConfirmed"], true);
    assert_eq!(row["layoutCleaned"], false);
    assert_eq!(row["indexCleaned"], true);
    assert!(app.sessions.resolve(&id).is_err());
    assert_eq!(fs::read(&path)?, b"!");
    assert_eq!(
        app.session_layout("GET", ORDER, &Value::Null)?["sessionOrderByScope"]["project"],
        json!([])
    );
    drop(app);
    fs::write(&path, saved)?;
    let app = home.open()?;
    completed(&route(&app, "status", Value::Null)?, &id, "delete");
    assert!(app.session_layout("GET", UNREAD, &Value::Null)?["sessions"][&id].is_null());
    Ok(())
}

fn protect(app: &Application, owner: &str, ids: &[&str]) -> io::Result<()> {
    assert_eq!(
        route(app, "protect", json!({"ownerID":owner,"protectedIDs":ids}))?["ok"],
        true
    );
    Ok(())
}

#[test]
fn overlapping_clients_and_new_pins_are_rechecked_at_execution() -> io::Result<()> {
    let home = Home::new()?;
    let app = home.open()?;
    recent(&app, &home)?;
    let shared = old(&app, &home, 1)?;
    let pinned = old(&app, &home, 2)?;
    let local = old(&app, &home, 3)?;
    let eligible = old(&app, &home, 4)?;
    let plan = preview(&app)?;
    assert_eq!(plan["count"], 4);
    protect(&app, "mobile", &[&shared])?;
    protect(&app, "desktop", &[&shared])?;
    protect(&app, "mobile", &[])?;
    assert_eq!(preview(&app)?["count"], 3);
    app.sessions
        .route(
            "POST",
            &format!("/api/gcode/session-index/session/{pinned}/pin"),
            &Value::Null,
        )
        .unwrap()?;
    assert_eq!(preview(&app)?["count"], 2);
    let report = route(
        &app,
        "run",
        json!({"planID":plan["planID"],"protectedIDs":[local]}),
    )?;
    let rows = report["results"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for id in [&shared, &pinned, &local] {
        assert!(
            rows.iter()
                .any(|r| r["id"] == *id && r["status"] == "skipped"),
            "{report}"
        );
    }
    assert_eq!(ids(&app, true)?, BTreeSet::from([eligible]));
    protect(&app, "desktop", &[])?;
    assert_eq!(preview(&app)?["count"], 2);
    Ok(())
}

#[test]
fn locked_or_unreadable_journal_never_allows_untracked_cleanup() -> io::Result<()> {
    let home = Home::new()?;
    let app = home.open()?;
    recent(&app, &home)?;
    let id = old(&app, &home, 1)?;
    let plan = preview(&app)?;
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .open(home.0.join(".gcode/retention.lock"))?;
    lock.try_lock()?;
    assert_eq!(run(&app, &plan).unwrap_err().kind(), ErrorKind::WouldBlock);
    drop(lock);
    fs::write(home.state(), b"{")?;
    assert!(route(&app, "status", Value::Null).is_err());
    assert!(run(&app, &plan).is_err());
    assert_eq!(fs::read(home.state())?, b"{");
    assert!(ids(&app, false)?.contains(&id));
    assert!(ids(&app, true)?.is_empty());
    Ok(())
}

#[test]
#[ignore = "waits for the real five-minute retention preview deadline"]
fn expired_preview_cannot_be_applied_after_client_heartbeat_expires() -> io::Result<()> {
    let home = Home::new()?;
    let app = home.open()?;
    recent(&app, &home)?;
    let protected = old(&app, &home, 1)?;
    old(&app, &home, 2)?;
    protect(&app, "mobile", &[&protected])?;
    let plan = preview(&app)?;
    assert_eq!(plan["count"], 1);
    std::thread::sleep(Duration::from_secs(301));
    assert_eq!(run(&app, &plan).unwrap_err().kind(), ErrorKind::WouldBlock);
    assert_eq!(preview(&app)?["count"], 2);
    assert!(ids(&app, true)?.is_empty());
    Ok(())
}

#[test]
fn one_unwritable_session_does_not_abort_the_batch_or_poison_retry() -> io::Result<()> {
    let home = Home::new()?;
    let app = home.open()?;
    recent(&app, &home)?;
    let blocked = old(&app, &home, 5)?;
    let eligible = old(&app, &home, 1)?;
    let path = app.sessions.snapshot(&blocked)?.path().to_owned();
    let lock = path.with_extension("lock");
    let saved = path.with_extension("lock.saved");
    let plan = preview(&app)?;
    assert_eq!(plan["count"], 2);
    fs::rename(&lock, &saved)?;
    fs::create_dir(&lock)?;
    let report = run(&app, &plan)?;
    fs::remove_dir(&lock)?;
    fs::rename(&saved, &lock)?;
    let rows = report["results"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (id, status) in [(&blocked, "failed"), (&eligible, "completed")] {
        assert!(
            rows.iter()
                .any(|row| row["id"] == *id && row["status"] == status),
            "{report}"
        );
    }
    assert_eq!(ids(&app, true)?, BTreeSet::from([eligible]));
    let retry = route(&app, "preview", json!({"ids":[blocked],"protectedIDs":[]}))?;
    completed(&run(&app, &retry)?, &blocked, "archive");
    Ok(())
}
