use gcode_ai::{Delta, Message, ToolCall, Usage};
use gcode_coding_agent::Event;
use gcode_core::realtime::Realtime;
use serde_json::{json, Value};

fn kinds(events: &[Value]) -> Vec<&str> {
    events.iter().map(|v| v["type"].as_str().unwrap()).collect()
}

#[test]
fn session_streams_use_persistent_message_ids_and_flush_before_refresh() {
    let rt = Realtime::default();
    let a = |event| rt.accept("session-a".into(), event);
    let b = |event| rt.accept("session-b".into(), event);
    let id = gcode_sessions::new_message_id().unwrap();
    let start = a(Event::Inference(id.clone()));
    assert_eq!(
        kinds(&start),
        ["session.execution.started", "session.step.started"]
    );
    assert_eq!(start[1]["properties"]["assistantMessageID"], id);
    b(Event::Inference("msg_b".into()));
    let thinking = a(Event::Stream(Delta::Thinking("思考".into())));
    assert_eq!(
        kinds(&thinking),
        ["session.reasoning.started", "session.reasoning.delta"]
    );
    b(Event::Stream(Delta::Text("unchanged".into())));
    let first = a(Event::Stream(Delta::Text("第".into())));
    assert_eq!(
        kinds(&first),
        ["session.text.started", "session.text.delta"]
    );
    assert_eq!(first[1]["properties"]["ordinal"], 0);
    let second = a(Event::Stream(Delta::Text("一".into())));
    assert_eq!(kinds(&second), ["session.text.delta"]);
    let end = a(Event::Finished {
        error: None,
        cancelled: false,
    });
    assert_eq!(
        kinds(&end),
        [
            "session.reasoning.ended",
            "session.text.ended",
            "session.step.ended",
            "session.execution.succeeded"
        ]
    );
    assert_eq!(end[1]["properties"]["text"], "第一");
    let root = std::env::temp_dir().join(format!("gcode-{id}"));
    std::fs::create_dir(&root).unwrap();
    let mut session = gcode_sessions::Session::create(&root, &root).unwrap();
    let path = session.path().to_path_buf();
    gcode_sessions::history::record_with_id(
        &mut session,
        &Message::Assistant(gcode_ai::Reply {
            text: "第一".into(),
            thinking: "思考".into(),
            ..Default::default()
        }),
        &id,
    )
    .unwrap();
    drop(session);
    let saved = gcode_sessions::Session::open(&path).unwrap();
    assert_eq!(
        end[1]["properties"]["assistantMessageID"],
        saved.branch().last().unwrap().id
    );
    drop(saved);
    std::fs::remove_dir_all(root).unwrap();
    for e in &end {
        assert_eq!(e["properties"]["sessionID"], "session-a");
        assert!(e["created"].as_u64().unwrap() > 0);
        assert!(!e["id"].as_str().unwrap().is_empty());
    }
    assert!(a(Event::Stream(Delta::Text("late".into()))).is_empty());
    let other = b(Event::Finished {
        error: None,
        cancelled: true,
    });
    assert_eq!(other[0]["properties"]["text"], "unchanged");
    assert_eq!(
        other.last().unwrap()["type"],
        "session.execution.interrupted"
    );
    assert_eq!(other.last().unwrap()["properties"]["reason"], "cancelled");
}

#[test]
fn tool_lifecycle_and_usage_preserve_identity_and_terminal_errors() {
    let rt = Realtime::default();
    let emit = |event| rt.accept("s".into(), event);
    emit(Event::Inference("msg".into()));
    let tokens = emit(Event::Usage(
        Usage {
            input: Some(10),
            output: Some(8),
            reasoning: Some(3),
            ..Default::default()
        },
        Some(0.5),
    ));
    assert_eq!(tokens[0]["properties"]["tokens"]["output"], 5);
    assert!(tokens[0]["properties"]["tokens"]["cache"]["read"].is_null());
    assert_eq!(tokens[0]["properties"]["cost"], 0.5);
    let started = emit(Event::ToolStarted(ToolCall {
        id: "tc1".into(),
        name: "read".into(),
        arguments: json!({"path":"a"}),
    }));
    assert_eq!(
        kinds(&started),
        [
            "session.tool.input.started",
            "session.tool.input.ended",
            "session.tool.called"
        ]
    );
    assert_eq!(started[2]["properties"]["input"]["path"], "a");
    let update = emit(Event::ToolProgress {
        id: "tc1".into(),
        output: "processing".into(),
    });
    assert_eq!(kinds(&update), ["session.tool.progress"]);
    assert_eq!(update[0]["properties"]["metadata"]["output"], "processing");
    assert_eq!(update[0]["properties"]["assistantMessageID"], "msg");
    let done = emit(Event::ToolFinished(Message::ToolResult {
        images: vec![],
        id: "tc1".into(),
        content: "missing".into(),
        is_error: true,
    }));
    assert_eq!(done[0]["type"], "session.tool.failed");
    assert_eq!(done[0]["properties"]["name"], "read");
    assert_eq!(done[0]["properties"]["content"][0]["text"], "missing");
    assert!(emit(Event::ToolProgress {
        id: "tc1".into(),
        output: "late".into(),
    })
    .is_empty());
    let next = emit(Event::Inference("msg2".into()));
    assert_eq!(kinds(&next), ["session.step.ended", "session.step.started"]);
    let end = emit(Event::Finished {
        error: Some("failed".into()),
        cancelled: false,
    });
    assert_eq!(
        kinds(&end),
        ["session.step.failed", "session.execution.failed"]
    );
    assert_eq!(end[0]["properties"]["assistantMessageID"], "msg2");
    assert_eq!(end[1]["properties"]["error"]["message"], "failed");
}

#[test]
fn inbox_events_only_affect_the_selected_queue_entry() {
    let rt = Realtime::default();
    let emit = |event| rt.accept("s".into(), event);
    let changed = emit(Event::InboxChanged);
    assert_eq!(changed[0]["type"], "session.inbox.changed");
    assert_eq!(changed[0]["properties"], json!({"sessionID":"s"}));
    let arrived = emit(Event::Delivered("one".into()));
    let stopped = emit(Event::Cancelled("two".into()));
    assert_eq!(arrived[0]["type"], "session.inbox.delivered");
    assert_eq!(
        arrived[0]["properties"],
        json!({"sessionID":"s","inboxID":"one"})
    );
    assert_eq!(stopped[0]["type"], "session.inbox.cancelled");
    assert_eq!(
        stopped[0]["properties"],
        json!({"sessionID":"s","inboxID":"two"})
    );
}
