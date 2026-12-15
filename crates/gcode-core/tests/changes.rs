use gcode_core::Application;
use gcode_tools::TurnChanges;
use serde_json::json;
use std::{fs, io, path::PathBuf, sync::atomic::AtomicBool};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap()
    }
}

#[test]
fn undo_across_data_roots_uses_original_snapshots_and_protects_external_edits() -> io::Result<()> {
    let dir = Temp(std::env::temp_dir().join(format!(
        "gcode-changes-{}",
        gcode_sessions::new_message_id()?
    )));
    fs::create_dir(&dir.0)?;
    let file = dir.0.join("file.txt");
    fs::write(&file, "original")?;
    let app = Application::open(&dir.0)?;
    let mut session = app.sessions.create(&dir.0)?;
    let sid = session.header().id.clone();
    let mut turn = |app: &Application, text: &str| -> io::Result<(String, String)> {
        let user = session.append_message(json!({"role":"user","content":text}))?;
        let root = app.sessions.data_dir().join("snapshots").join(&sid);
        TurnChanges::open(&root, &user)?
            .execute(
                &dir.0,
                "write",
                &json!({"path":"file.txt","content":text}),
                &AtomicBool::new(false),
                |_| {},
            )
            .map_err(io::Error::other)?;
        let assistant = session.append_message(json!({"role":"assistant","content":"done"}))?;
        Ok((user, assistant))
    };
    let old = app.sessions.data_dir().to_owned();
    let new = dir.0.join("新目录");
    let (first, reply) = turn(&app, "one")?;
    app.sessions.set_data_dir(&new)?;
    let (second, reply2) = turn(&app, "two")?;
    let empty = session.append_message(json!({"role":"user","content":"no edit"}))?;
    drop(session);
    drop(app);
    let app = Application::open(&dir.0)?;
    let undo = |id: &str| {
        app.undo_changes(
            &dir.0,
            "POST",
            &format!("/api/session/{sid}/changes/undo"),
            &json!({"messageID":id}),
        )
        .unwrap()
    };
    let get = |path: &str| {
        app.sessions
            .route("GET", &format!("/api/session/{sid}/{path}"), &json!({}))
            .unwrap()
    };
    let snapshot =
        |reply: &str| get(&format!("message/{reply}")).map(|row| row["snapshot"]["files"].clone());
    let diff = |id: &str| get(&format!("diff?from={id}"));
    let recorded = |root: &std::path::Path, id: &str| {
        root.join("snapshots")
            .join(&sid)
            .join(format!("turn-{id}-changes"))
    };
    assert_eq!(snapshot(&reply)?, json!(["file.txt"]));
    assert_eq!(snapshot(&reply2)?, json!(["file.txt"]));
    assert_eq!(diff(&first)?[0]["before"], "original");
    assert_eq!(diff(&second)?[0]["before"], "one");
    assert_eq!(undo(&empty).unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(undo(&first).unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert_eq!(fs::read_to_string(&file)?, "two");
    fs::write(&file, "external")?;
    assert_eq!(undo(&second).unwrap_err().kind(), io::ErrorKind::WouldBlock);
    assert_eq!(fs::read_to_string(&file)?, "external");
    fs::write(&file, "two")?;
    undo(&second)?;
    assert_eq!(fs::read_to_string(&file)?, "one");
    assert!(snapshot(&reply2)?.is_null());
    assert_eq!(diff(&second)?, json!([]));
    assert_eq!(snapshot(&reply)?, json!(["file.txt"]));
    let duplicate = recorded(&new, &first);
    assert!(!duplicate.exists());
    fs::create_dir(&duplicate)?;
    fs::copy(
        recorded(&old, &first).join("changes.json"),
        duplicate.join("changes.json"),
    )?;
    assert!(undo(&first).is_err());
    assert!(diff(&first).is_err());
    assert_eq!(fs::read_to_string(&file)?, "one");
    fs::remove_file(duplicate.join("changes.json"))?;
    fs::remove_dir(duplicate)?;
    undo(&first)?;
    assert_eq!(fs::read_to_string(&file)?, "original");
    assert!(snapshot(&reply)?.is_null());
    assert_eq!(diff(&first)?, json!([]));
    assert_eq!(undo(&first).unwrap_err().kind(), io::ErrorKind::NotFound);
    assert_eq!(app.sessions.resume(&sid)?.leaf().unwrap().id, empty);
    assert!(!recorded(&old, &second).exists());
    assert!(!recorded(&new, &first).exists());
    for root in [&old, &new] {
        assert!(!recorded(root, &empty).exists());
    }
    Ok(())
}

#[test]
fn undo_one_turn_preserves_history_and_other_turns() -> io::Result<()> {
    let dir = Temp(std::env::temp_dir().join(format!(
        "gcode-changes-{}",
        gcode_sessions::new_message_id()?
    )));
    fs::create_dir(&dir.0)?;
    let app = Application::open(&dir.0)?;
    let mut session = app.sessions.create(&dir.0)?;
    let sid = session.header().id.clone();
    let uri = format!(
        "/api/session/{sid}/changes/undo?directory={}",
        url::form_urlencoded::byte_serialize(dir.0.to_string_lossy().as_bytes())
            .collect::<String>()
    );
    let first = session.append_message(json!({"role":"user","content":"one"}))?;
    let reply = gcode_sessions::history::record(
        &mut session,
        &gcode_ai::Message::Assistant(gcode_ai::Reply {
            text: "done".into(),
            ..Default::default()
        }),
    )?;
    let second = session.append_message(json!({"role":"user","content":"two"}))?;
    let root = app.sessions.data_dir().join("snapshots").join(&sid);
    let before = session.entries().len();
    drop(session);
    let write = |id: &str, name: &str| -> io::Result<()> {
        TurnChanges::open(&root, id)?
            .execute(
                &dir.0,
                "write",
                &json!({"path":name,"content":id}),
                &AtomicBool::new(false),
                |_| {},
            )
            .map_err(io::Error::other)?;
        Ok(())
    };
    let alpha = dir.0.join("alpha.txt");
    let beta = dir.0.join("beta.txt");
    fs::write(&alpha, "original")?;
    write(&first, "alpha.txt")?;
    write(&first, "beta.txt")?;
    write(&second, "gamma.txt")?;
    let fetch = |action: &str| {
        app.sessions
            .route("GET", &format!("/api/session/{sid}/{action}"), &json!({}))
            .unwrap()
    };
    let diff = fetch(&format!("diff?from={first}"))?;
    assert_eq!(diff[0]["before"], "original");
    assert_eq!(diff[0]["after"], first);
    assert_eq!(diff[1]["status"], "added");
    assert_eq!(
        fetch(&format!("message/{reply}"))?["snapshot"]["files"],
        json!(["alpha.txt", "beta.txt"])
    );
    let (events, pending) = std::sync::mpsc::channel();
    let request = |project: &std::path::Path, id: &str| {
        app.undo_changes_with_events(project, "POST", &uri, &json!({"messageID":id}), |d, e| {
            events.send((d.to_owned(), e)).unwrap()
        })
        .unwrap()
    };
    let undo = |id: &str| request(&dir.0, id);
    assert!(undo("missing").is_err());
    for (action, body) in [("clone", json!({})), ("fork", json!({"messageID":second}))] {
        let copied = app
            .sessions
            .route("POST", &format!("/api/session/{sid}/{action}"), &body)
            .unwrap()?;
        let copy_id = copied["id"].as_str().unwrap();
        let copy = app.sessions.snapshot(copy_id)?;
        assert!(copy.branch().iter().any(|entry| entry.id == first));
        let copy_undo = format!("/api/session/{copy_id}/changes/undo");
        let err = app
            .undo_changes(&dir.0, "POST", &copy_undo, &json!({"messageID":first}))
            .unwrap()
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert_eq!(fs::read_to_string(&alpha)?, first);
        assert_eq!(fs::read_to_string(&beta)?, first);
    }
    let post = |action: &str, body| {
        app.sessions
            .route("POST", &format!("/api/session/{sid}/{action}"), &body)
            .unwrap()
    };
    post("revert/stage", json!({"messageID":first}))?;
    post("revert/commit", json!({}))?;
    assert_eq!(
        undo(&first).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(fs::read_to_string(&alpha)?, first);
    assert_eq!(fs::read_to_string(&beta)?, first);
    post("branch", json!({"entryID":reply}))?;
    assert_eq!(fs::read_to_string(&alpha)?, first);
    assert_eq!(fs::read_to_string(&beta)?, first);
    app.sessions.resume(&sid)?.switch_to(Some(&second))?;
    assert_eq!(
        request(&root, &first).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    fs::write(&beta, "external edit")?;
    let conflict = undo(&first).unwrap_err();
    assert_eq!(conflict.kind(), io::ErrorKind::WouldBlock);
    assert!(conflict
        .to_string()
        .contains("file changed outside this turn:"));
    assert_eq!(fs::read_to_string(&alpha)?, first);
    assert_eq!(fs::read_to_string(&beta)?, "external edit");
    assert!(pending.try_recv().is_err());
    assert_eq!(
        fetch(&format!("diff?from={first}"))?
            .as_array()
            .unwrap()
            .len(),
        2
    );
    fs::write(&beta, &first)?;
    let result = undo(&first)?;
    let (directory, event) = pending.try_recv().unwrap();
    assert_eq!(std::path::Path::new(&directory), dir.0);
    assert_eq!(event["properties"]["turnID"], first);
    assert_eq!(result["turnID"], first);
    assert!(pending.try_recv().is_err());
    assert!(fetch(&format!("message/{reply}"))?["snapshot"].is_null());
    assert_eq!(fetch(&format!("diff?from={first}"))?, json!([]));
    assert_eq!(result["messageID"], first);
    assert_eq!(result["paths"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read_to_string(&alpha)?, "original");
    assert!(!beta.exists());
    assert_eq!(fs::read_to_string(dir.0.join("gamma.txt"))?, second);
    let mut restored = app.sessions.resume(&sid)?;
    assert_eq!(restored.entries().len(), before);
    assert_eq!(restored.leaf().unwrap().id, second);
    restored.revert_to(&second)?;
    assert_eq!(fs::read_to_string(dir.0.join("gamma.txt"))?, second);
    Ok(())
}
