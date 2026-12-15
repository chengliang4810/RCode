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
fn only_final_replies_propose_or_finish_plans_on_their_own_branch() {
    let root = std::env::temp_dir().join(format!("gcode-plan-final-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut session = Session::create(&root, &root).unwrap();
    let path = session.path().to_owned();
    let mut progress = Progress::default();
    progress
        .todo(&json!({"action":"add","text":"待核对"}))
        .unwrap();
    progress.begin_plan();
    assert!(!progress.observe_tool_reply("Plan:\n1. Draft only"));
    assert!(!progress.observe_reply("仅举例：\n~~~\nPlan:\n1. 示例\n~~~"));
    assert!(!progress.observe_reply("> Plan:\n1. Quoted example"));
    assert!(!progress.observe_reply("If approved, Plan:\n1. Draft"));
    assert!(progress.confirm_plan().is_err());
    assert!(progress.observe_reply("## 计划：\n    1. 检查 \x60src\x60\n    2. 验证结果"));
    assert!(!progress.observe_tool_reply("Plan:\n1. Other draft"));
    assert_eq!(progress.steps()[0].text, "检查 src");
    progress.confirm_plan().unwrap();
    assert!(progress.observe_tool_reply("[DONE:1]\nAll steps complete."));
    assert!(progress.steps()[0].completed);
    assert!(!progress.steps()[1].completed);
    let partial = persist(&mut session, &progress);
    assert!(progress.observe_reply("验证通过。所有步骤均已完成。"));
    assert_eq!(progress.mode(), PlanMode::Normal);
    assert!(progress.steps().iter().all(|s| s.completed));
    assert_eq!(progress.todos().len(), 1);
    assert!(!progress.todos()[0].done);
    persist(&mut session, &progress);
    drop(session);
    let mut session = Session::open(&path).unwrap();
    assert_eq!(restore(&session), progress);
    assert!(restore(&session).prompt().is_none());
    session.switch_to(Some(&partial)).unwrap();
    let old = restore(&session);
    assert_eq!(old.mode(), PlanMode::Execute);
    assert!(!old.steps()[1].completed);
    assert!(old.prompt().unwrap().contains("验证结果"));
    drop(session);
    fs::remove_file(path.with_extension("lock")).unwrap();
    fs::remove_file(path).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn whole_plan_claims_require_unambiguous_final_prose() {
    let mut progress = Progress::default();
    progress.begin_plan();
    assert!(progress.observe_reply("Plan:\n1. Inspect files\n2. Verify results"));
    progress.confirm_plan().unwrap();
    for text in [
        "The plan isn't complete.",
        "Not all steps complete.",
        "If all steps complete.",
        "All steps complete?",
        "All steps complete, except for tests.",
        "The plan is complete. Actually tests failed.",
        "Maybe the plan is done",
        "Example:\nAll steps complete.",
        "> The plan is complete.",
        "    All steps complete.",
        "\x60All steps complete.\x60",
        "~~~\nAll steps complete.\n~~~",
        "\"The plan is complete.\"",
        "假设计划已完成。",
        "计划已完成吗？",
        "所有步骤尚未完成。",
        "所有步骤已完成，但还有遗留问题。",
        "“所有步骤已完成。”",
        "示例：\n计划已完成。",
    ] {
        assert!(!progress.observe_reply(text), "{text}");
        assert!(progress.steps().iter().all(|step| !step.completed));
    }
    for text in [
        "All steps complete.",
        "All steps complete, wrapping up",
        "Every step is finished",
        "[DONE:1] All steps complete.",
        "The plan is done",
        "Tests passed. The plan is complete.",
        "计划已完成。",
        "全部步骤都已完成！",
        "所有步骤已经完成。",
        "整个计划已全部完成。",
    ] {
        let mut current = progress.clone();
        let first_done = text.starts_with("[DONE:1]");
        assert_eq!(current.observe_tool_reply(text), first_done, "{text}");
        assert_eq!(current.mode(), PlanMode::Execute);
        assert_eq!(current.steps()[0].completed, first_done);
        assert!(!current.steps()[1].completed);
        assert!(current.observe_reply(text), "{text}");
        assert_eq!(current.mode(), PlanMode::Normal);
        assert!(current.steps().iter().all(|step| step.completed));
    }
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
