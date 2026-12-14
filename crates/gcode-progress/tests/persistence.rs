use gcode_progress::{PlanMode, Progress};
use gcode_sessions::{Body, Session};
use serde_json::json;
use std::fs;

fn persist(session: &mut Session, progress: &Progress) -> String {
    session
        .append(Body::Custom {
            custom_type: "gcode.progress".into(),
            data: serde_json::to_value(progress).unwrap(),
        })
        .unwrap()
}

fn restore(session: &Session) -> Progress {
    session
        .branch()
        .iter()
        .rev()
        .find_map(|entry| match &entry.body {
            Body::Custom { custom_type, data } if custom_type == "gcode.progress" => {
                Some(serde_json::from_value(data.clone()).unwrap())
            }
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn markdown_examples_do_not_advance_the_executing_branch() {
    let root = std::env::temp_dir().join(format!("gcode-plan-examples-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut session = Session::create(&root, &root).unwrap();
    let path = session.path().to_owned();
    let mut progress = Progress::default();
    progress.begin_plan();
    assert!(progress.observe_reply("Plan:\n1. Locate paths\n2. Resolve paths\n3. Check result"));
    progress.confirm_plan().unwrap();
    let base = persist(&mut session, &progress);
    let examples = concat!(
        "  > > [DONE:1]\r\n",
        "  ````rust\r\n```\r\n[DONE:1]\r\n  `````\r\n",
        "~~~txt\nStep 2 is complete\n~~~\n",
        "示例：“[DONE:3]” `[Done: 1]` ``a ` Done: 2\nStep 3 finished ` b``\n",
        "'[DONE:1]' \"Done: 2\" 「Step 3 done」\n",
        "```\n[DONE:3]"
    );
    assert!(!progress.observe_reply(examples));
    assert!(progress.steps().iter().all(|step| !step.completed));
    assert!(progress.observe_reply("`[DONE:2]` [Done 1] `Step 3 finished`"));
    let first = persist(&mut session, &progress);
    session.switch_to(Some(&base)).unwrap();
    let mut alternate = restore(&session);
    assert!(alternate.observe_reply("~~~\n[DONE:1]\n~~~\nDone: 2\n> Step 3 finished"));
    let second = persist(&mut session, &alternate);
    drop(session);
    let mut session = Session::open(&path).unwrap();
    for (id, expected) in [
        (first, [true, false, false]),
        (second, [false, true, false]),
    ] {
        session.switch_to(Some(&id)).unwrap();
        let branch = restore(&session);
        assert_eq!(branch.mode(), PlanMode::Execute);
        assert_eq!(
            branch
                .steps()
                .iter()
                .map(|step| step.completed)
                .collect::<Vec<_>>(),
            expected
        );
    }
    drop(session);
    fs::remove_file(path.with_extension("lock")).unwrap();
    fs::remove_file(path).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn reopening_after_branch_changes_recovers_only_selected_progress() {
    let root = std::env::temp_dir().join(format!("gcode-progress-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut session = Session::create(&root, &root).unwrap();
    let path = session.path().to_owned();
    let mut progress = Progress::default();
    progress
        .todo(&json!({"action":"add","text":"check paths"}))
        .unwrap();
    progress.begin_plan();
    progress.observe_reply("Plan:\n1. Locate paths\n2. Resolve paths");
    let base = persist(&mut session, &progress);
    progress.confirm_plan().unwrap();
    progress.observe_reply("[DONE:1]");
    progress.todo(&json!({"action":"toggle","id":1})).unwrap();
    let executed = persist(&mut session, &progress);
    session.switch_to(Some(&base)).unwrap();
    let mut other = restore(&session);
    assert_eq!(other.mode(), PlanMode::Explore);
    assert!(!other.todos()[0].done);
    other.todo(&json!({"action":"clear"})).unwrap();
    let alternate = persist(&mut session, &other);
    session.switch_to(Some(&executed)).unwrap();
    drop(session);
    let mut session = Session::open(&path).unwrap();
    assert_eq!(restore(&session), progress);
    session.switch_to(Some(&alternate)).unwrap();
    assert_eq!(restore(&session), other);
    let mut cleared = restore(&session);
    assert_eq!(
        cleared.todo(&json!({"action":"clear"})).unwrap()["details"]["nextId"],
        2
    );
    cleared
        .todo(&json!({"action":"add","text":"replacement"}))
        .unwrap();
    assert_eq!(cleared.todos()[0].id, 2);
    let replacement = persist(&mut session, &cleared);
    drop(session);
    let mut session = Session::open(&path).unwrap();
    let mut restored = restore(&session);
    assert!(restored.todo(&json!({"action":"toggle","id":1})).is_err());
    assert_eq!(restored, cleared);
    restored.todo(&json!({"action":"toggle","id":2})).unwrap();
    assert!(restored.todos()[0].done);
    session.switch_to(Some(&executed)).unwrap();
    let mut original = restore(&session);
    assert_eq!(original, progress);
    assert_eq!(
        original.todo(&json!({"action":"list"})).unwrap()["details"]["nextId"],
        2
    );
    session.switch_to(Some(&replacement)).unwrap();
    assert_eq!(restore(&session), cleared);
    drop(session);
    fs::remove_file(path.with_extension("lock")).unwrap();
    fs::remove_file(path).unwrap();
    fs::remove_dir(root).unwrap();
}
