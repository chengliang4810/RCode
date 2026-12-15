use gcode_ai::Message;
use gcode_sessions::{
    history::{history, record, record_delivery, record_partial, record_submission},
    projection::messages,
    Body, Repository,
};
use serde_json::{json, Value};
use std::{env, fs, io::Result, path::PathBuf, process::Command};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self> {
        let path = env::temp_dir().join(format!(
            "gcode-request-{}",
            gcode_sessions::new_message_id()?
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn user(text: &str) -> Message {
    Message::User {
        text: text.into(),
        images: vec![],
    }
}

fn page(repo: &Repository, sid: &str) -> Result<Value> {
    repo.route(
        "GET",
        &format!("/api/session/{sid}/message?type=assistant&limit=1"),
        &Value::Null,
    )
    .unwrap()
}

#[test]
fn killed_writer_recovers_once_without_sending_the_notice_to_the_model() -> Result<()> {
    const KEY: &str = "GCODE_TEST_RECOVERY_ROOT";
    if let Some(directory) = env::var_os(KEY) {
        let root = PathBuf::from(directory);
        let repo = Repository::open(&root)?;
        let mut session = repo.create(&root)?;
        record_submission(
            &mut session,
            &user(&"x".repeat(300_000)),
            Some("first"),
            None,
            None,
        )?;
        session.append(Body::Custom {
            custom_type: "gcode.goal".into(),
            data: json!({"status":"active"}),
        })?;
        fs::write(root.join("created"), &session.header().id)?;
        std::process::exit(73);
    }
    let root = Scratch::new()?;
    let result = Command::new(env::current_exe()?)
        .args([
            "--exact",
            "killed_writer_recovers_once_without_sending_the_notice_to_the_model",
        ])
        .env(KEY, &root.0)
        .status()?;
    assert_eq!(result.code(), Some(73));
    let sid = fs::read_to_string(root.0.join("created"))?;
    let repo = Repository::open(&root.0)?;
    let first = page(&repo, &sid)?;
    let row = &first["data"][0];
    assert_eq!(row["finish"], "interrupted");
    assert_eq!(row["parentID"], "first");
    assert_eq!(row["error"]["type"], "interrupted");
    assert_eq!(row["parts"], json!([]));
    let size = fs::metadata(repo.resolve(&sid)?)?.len();
    assert_eq!(page(&repo, &sid)?, first);
    let mut session = repo.resume(&sid)?;
    assert_eq!(fs::metadata(session.path())?.len(), size);
    assert_eq!(messages(&session)?.len(), 2);
    record_submission(&mut session, &user("continue"), None, None, None)?;
    let restored = history(&session)?;
    assert!(
        matches!(&restored[..], [Message::User { text, .. }, Message::User { text: next, .. }] if text.len()==300_000 && next=="continue")
    );
    Ok(())
}

#[test]
fn cached_active_page_rechecks_the_lock_even_when_the_file_is_unchanged() -> Result<()> {
    let root = Scratch::new()?;
    let repo = Repository::open(&root.0)?;
    let mut session = repo.create(&root.0)?;
    let sid = session.header().id.clone();
    record_submission(&mut session, &user(&"x".repeat(300_000)), None, None, None)?;
    assert_eq!(page(&repo, &sid)?["data"], json!([]));
    assert_eq!(page(&repo, &sid)?["data"], json!([]));
    drop(session);
    assert_eq!(page(&repo, &sid)?["data"][0]["finish"], "interrupted");
    assert_eq!(messages(&repo.snapshot(&sid)?)?.len(), 2);
    Ok(())
}

#[test]
fn live_writer_history_branch_and_independent_copies_do_not_claim_a_crash() -> Result<()> {
    let root = Scratch::new()?;
    let repo = Repository::open(&root.0)?;
    let mut session = repo.create(&root.0)?;
    let sid = session.header().id.clone();
    record(&mut session, &user("history only"))?;
    drop(session);
    assert_eq!(page(&repo, &sid)?["data"], json!([]));
    let mut session = repo.resume(&sid)?;
    let id = record_submission(&mut session, &user("active"), None, None, None)?;
    assert_eq!(page(&repo, &sid)?["data"], json!([]));
    for copy in [session.fork_at(&id)?, session.clone_branch()?] {
        let copied = copy.header().id.clone();
        drop(copy);
        assert_eq!(page(&repo, &copied)?["data"], json!([]));
    }
    session.append_message(json!({"role":"assistant","content":"done"}))?;
    session.switch_to(Some(&id))?;
    drop(session);
    let mut session = repo.resume(&sid)?;
    session.rename("renamed")?;
    drop(session);
    assert_eq!(page(&repo, &sid)?["data"], json!([]));
    Ok(())
}

#[test]
fn explicit_failure_stop_partial_and_delivered_followup_keep_distinct_outcomes() -> Result<()> {
    let root = Scratch::new()?;
    let repo = Repository::open(&root.0)?;
    let mut session = repo.create(&root.0)?;
    let sid = session.header().id.clone();
    for stopped in [true, false] {
        record_submission(&mut session, &user("start"), None, None, None)?;
        session.fail_pending_request(stopped)?;
        session = {
            drop(session);
            repo.resume(&sid)?
        };
        let rows = messages(&session)?;
        assert_eq!(
            rows.last().unwrap()["finish"],
            if stopped { "aborted" } else { "error" }
        );
    }
    record_submission(&mut session, &user("stream"), None, None, None)?;
    record_partial(&mut session, "partial", "unfinished", false)?;
    session.fail_pending_request(false)?;
    assert_eq!(messages(&session)?.len(), 6);
    record_delivery(
        &mut session,
        &user("queued"),
        "queued",
        None,
        "queued",
        None,
    )?;
    drop(session);
    let session = repo.resume(&sid)?;
    let rows = messages(&session)?;
    assert_eq!(rows.len(), 8);
    assert_eq!(rows[7]["finish"], "interrupted");
    assert_eq!(rows[7]["parentID"], "queued");
    assert_eq!(rows[7]["turnID"], "queued");
    Ok(())
}
