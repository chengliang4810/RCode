use gcode_progress::{todo_definition, PlanMode, Progress};
use serde_json::json;

#[test]
fn plan_restrictions_and_execution_follow_the_available_tools() {
    let mut progress = Progress::default();
    progress.begin_plan();
    for tools in [vec![], vec!["read"], vec!["question"], vec!["bash"]] {
        let prompt = progress
            .prompt_for_tools(tools.iter().copied(), "Inspect dependencies first.")
            .unwrap();
        assert!(prompt.contains("[PLAN MODE ACTIVE]"));
        assert!(prompt.contains("Inspect dependencies first."));
        assert!(prompt.contains("Plan:\n1."));
        assert!(prompt.contains("Do NOT attempt to make changes"));
        assert_eq!(prompt.contains("Restrictions:"), !tools.is_empty());
        assert_eq!(
            prompt.contains("edit and write tools are disabled"),
            !tools.is_empty()
        );
        assert_eq!(prompt.contains("bash tool"), tools.contains(&"bash"));
        assert_eq!(
            prompt.contains("question tool"),
            tools.contains(&"question")
        );
    }
    assert!(progress.observe_reply("Plan:\n1. Inspect dependencies"));
    progress.confirm_plan().unwrap();
    for tools in [
        vec![],
        vec!["read"],
        vec!["edit"],
        vec!["write"],
        vec!["write", "edit"],
    ] {
        let prompt = progress
            .prompt_for_tools(tools.iter().copied(), "")
            .unwrap();
        assert!(prompt.contains("1. Inspect dependencies"));
        assert_eq!(
            prompt.contains("Full tool access enabled"),
            tools.contains(&"edit") && tools.contains(&"write")
        );
        assert_eq!(
            prompt.contains("only for steps already completed"),
            tools.is_empty()
        );
    }
}

#[test]
fn restoring_a_branch_keeps_todos_separate_from_its_plan() {
    let mut progress = Progress::default();
    assert_eq!(todo_definition()["name"], "todo");
    progress
        .todo(&json!({"action":"add","text":"run checks"}))
        .unwrap();
    progress.begin_plan();
    assert!(progress.confirm_plan().is_err());
    assert!(!progress.allows_tool("edit"));
    assert!(!progress.allows_tool("write"));
    assert!(progress.allows_tool("bash"));
    let prompt = progress.prompt().unwrap();
    assert!(prompt.contains("read-only commands"));
    assert!(!prompt.contains("allowlist"));
    assert!(progress.observe_reply("Plan:\n1. Draft section\n**Plan:**\r\n4. **Check** the server logs\r\n5) 运行完整集成测试\n6. /ignored"));
    assert_eq!(progress.steps().len(), 2);
    assert_eq!(progress.steps()[0].text, "Server logs");
    assert_eq!(progress.steps()[1].step, 2);
    let branch = serde_json::to_vec(&progress).unwrap();
    progress.confirm_plan().unwrap();
    assert!(progress.allows_tool("edit"));
    assert!(progress.allows_tool("write"));
    assert!(progress.observe_reply("[DONE:1] [DONE:1]"));
    assert!(!progress.observe_reply("[Done:1] [DONE:0] [DONE:99] Step 2 is not done"));
    assert_eq!(progress.mode(), PlanMode::Execute);
    assert!(!progress.prompt().unwrap().contains("Server logs"));
    let result = progress.todo(&json!({"action":"toggle","id":1})).unwrap();
    assert_eq!(result["details"]["todos"][0]["done"], true);
    let encoded = serde_json::to_vec(&progress).unwrap();
    let mut restored: Progress = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(restored, progress);
    assert!(restored.observe_reply("Step 2 is complete"));
    assert_eq!(restored.mode(), PlanMode::Normal);
    assert!(restored.prompt().is_none());
    assert!(restored.steps().iter().all(|step| step.completed));
    assert_eq!(
        restored.todo(&json!({"action":"list"})).unwrap()["text"],
        "[x] #1: run checks"
    );
    restored.todo(&json!({"action":"clear"})).unwrap();
    assert!(restored.todos().is_empty());
    let mut original: Progress = serde_json::from_slice(&branch).unwrap();
    assert_eq!(original.mode(), PlanMode::Explore);
    assert!(original.steps().iter().all(|step| !step.completed));
    assert!(!original.todos()[0].done);
    original.leave_plan();
    assert!(original.steps().is_empty());
    assert_eq!(original.todos().len(), 1);
}

#[test]
fn failed_calls_do_not_mutate_the_branch_or_consume_ids() {
    let mut progress = Progress::default();
    for invalid in [
        json!({"action":"bad"}),
        json!({"action":"toggle","id":1}),
        json!({"action":"toggle","id":-1}),
        json!({"action":"add","text":" "}),
        json!({"action":"add"}),
        json!({"action":"clear","extra":1}),
    ] {
        assert!(progress.todo(&invalid).is_err());
        assert_eq!(progress, Progress::default());
    }
    let added = progress
        .todo(&json!({"action":"add","text":"first"}))
        .unwrap();
    assert_eq!(added["details"]["nextId"], 2);
    assert_eq!(progress.todos()[0].id, 1);
}
