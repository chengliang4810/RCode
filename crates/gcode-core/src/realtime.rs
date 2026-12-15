use gcode_agent::delegation::State;
use gcode_ai::{Delta, Message};
use gcode_coding_agent::Event;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub struct Realtime {
    sessions: Mutex<HashMap<String, Step>>,
}

#[derive(Default)]
struct Step {
    message_id: String,
    text: Option<String>,
    thinking: Option<String>,
    tools: BTreeMap<String, String>,
}

struct Batch<'a> {
    session: &'a str,
    events: Vec<Value>,
}

impl Batch<'_> {
    fn push(&mut self, kind: &str, mut body: Value) {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let sequence = SEQ.fetch_add(1, Ordering::Relaxed);
        let created = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        if kind == "gcode:scheduled-tasks-changed" {
            body["occurredAt"] = json!(created);
        }
        body["sessionID"] = json!(self.session);
        self.events.push(json!({"type":kind,"created":created,"id":format!("evt_{created}_{sequence}"),"properties":body}));
    }
    fn part(&mut self, id: &str, kind: &str, mut body: Value) {
        body["assistantMessageID"] = json!(id);
        self.push(kind, body);
    }
    fn append(&mut self, id: &str, slot: &mut Option<String>, kind: &str, fragment: String) {
        if fragment.is_empty() {
            return;
        }
        if slot.is_none() {
            self.part(id, &format!("session.{kind}.started"), json!({"ordinal":0}))
        }
        slot.get_or_insert_with(String::new).push_str(&fragment);
        self.part(
            id,
            &format!("session.{kind}.delta"),
            json!({"ordinal":0,"delta":fragment}),
        );
    }
    fn flush(&mut self, step: &mut Step) {
        for (kind, slot) in [("reasoning", &mut step.thinking), ("text", &mut step.text)] {
            if let Some(text) = slot.take() {
                self.part(
                    &step.message_id,
                    &format!("session.{kind}.ended"),
                    json!({"ordinal":0,"text":text}),
                );
            }
        }
    }
    fn close(&mut self, mut step: Step, error: Option<&str>) {
        self.flush(&mut step);
        for (id, name) in step.tools {
            self.part(&step.message_id,"session.tool.failed",json!({"id":id,"name":name,"error":{"message":error.unwrap_or("interrupted")},"content":[]}));
        }
        if let Some(message) = error {
            self.part(
                &step.message_id,
                "session.step.failed",
                json!({"error":{"message":message}}),
            );
        } else {
            self.part(&step.message_id, "session.step.ended", json!({}));
        }
    }
}

impl Realtime {
    pub fn accept(&self, session_id: String, event: Event) -> Vec<Value> {
        let mut active = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        let mut batch = Batch {
            session: &session_id,
            events: vec![],
        };
        match event {
            Event::AutoCompactStarted(id) => batch.push(
                "session.compaction.started",
                json!({"inputID":id,"reason":"automatic"}),
            ),
            Event::CompactStarted(id) => batch.push(
                "session.compaction.started",
                json!({"inputID":id,"reason":"manual"}),
            ),
            Event::CompactEnded(id, text) => batch.push(
                "session.compaction.ended",
                json!({"inputID":id,"text":text}),
            ),
            Event::CompactFailed(id, error) => batch.push(
                "session.compaction.failed",
                json!({"inputID":id,"error":{"message":error}}),
            ),
            Event::InboxChanged => batch.push("session.inbox.changed", json!({})),
            Event::Enqueued(item) => batch.push("session.inbox.enqueued", json!({"item":item})),
            Event::Inference(id) => {
                if let Some(previous) = active.remove(&session_id) {
                    batch.close(previous, None);
                } else {
                    batch.push("session.execution.started", json!({}));
                }
                batch.part(&id, "session.step.started", json!({}));
                active.insert(
                    session_id.clone(),
                    Step {
                        message_id: id,
                        ..Default::default()
                    },
                );
            }
            Event::Usage(usage, cost) => {
                if let Some(step) = active.get_mut(&session_id) {
                    batch.flush(step)
                }
                let output = usage
                    .output
                    .and_then(|count| count.checked_sub(usage.reasoning.unwrap_or_default()));
                batch.push(
                    "session.usage.updated",
                    json!({"cost":cost,"tokens":{
                        "input":usage.input,"output":output,"reasoning":usage.reasoning,
                        "cache":{"read":usage.cache_read,"write":usage.cache_write}
                    }}),
                );
            }
            Event::Child {
                id,
                state,
                session_id: child,
            } => {
                let status = match state {
                    State::Queued => "queued",
                    State::Running => "running",
                    State::Cancelling => "cancelling",
                    State::Stopped => "stopped",
                    State::Completed => "completed",
                    State::Failed => "failed",
                };
                batch.push(
                    "gcode:session-child",
                    json!({"childID":id,"childSessionID":child,"status":status}),
                );
            }
            Event::FormOpened(form) => batch.push("form.created", json!({"form":form})),
            Event::FormClosed { form, cancelled } => batch.push(
                if cancelled {
                    "form.cancelled"
                } else {
                    "form.replied"
                },
                json!({"form":form}),
            ),
            Event::HookError(error) => {
                batch.push("gcode:session-hook-error", json!({"message":error}))
            }
            Event::Contact {
                assistant,
                turn,
                started,
            } => batch.push(
                if started {
                    "gcode:contact-turn-start"
                } else {
                    "gcode:contact-turn-end"
                },
                json!({"assistantID":assistant,"turnID":turn,"messageID":turn}),
            ),
            Event::AssistantsChanged(revision) => {
                batch.push("gcode:assistants-changed", json!({"revision":revision}))
            }
            Event::ScheduledTasksChanged(project) => batch.push(
                "gcode:scheduled-tasks-changed",
                json!({"projectId":project}),
            ),
            Event::Goal(goal) => batch.push("rpc.gcode.goal.changed", json!({"goal":goal})),
            Event::Delivered(id) => batch.push("session.inbox.delivered", json!({"inboxID":id})),
            Event::Cancelled(id) => batch.push("session.inbox.cancelled", json!({"inboxID":id})),
            Event::Finished { error, cancelled } => {
                if let Some(step) = active.remove(&session_id) {
                    batch.close(step, if cancelled { None } else { error.as_deref() });
                }
                if cancelled {
                    batch.push(
                        "session.execution.interrupted",
                        json!({"reason":"cancelled"}),
                    )
                } else if let Some(message) = error {
                    batch.push(
                        "session.execution.failed",
                        json!({"error":{"message":message}}),
                    )
                } else {
                    batch.push("session.execution.succeeded", json!({}))
                }
            }
            other => {
                let Some(step) = active.get_mut(&session_id) else {
                    return vec![];
                };
                let id = &step.message_id;
                match other {
                    Event::Stream(Delta::Text(text)) => {
                        batch.append(id, &mut step.text, "text", text)
                    }
                    Event::Stream(Delta::Thinking(text)) => {
                        batch.append(id, &mut step.thinking, "reasoning", text)
                    }
                    // Argument fragments have provider indexes only. Start the NSH part once its actual call ID is known.
                    Event::Stream(Delta::Arguments { .. }) => {}
                    Event::ToolStarted(call) => {
                        if step.tools.contains_key(&call.id) {
                            return vec![];
                        }
                        batch.part(
                            id,
                            "session.tool.input.started",
                            json!({"id":call.id,"name":call.name}),
                        );
                        batch.part(id,"session.tool.input.ended",json!({"id":call.id,"name":call.name,"text":call.arguments.to_string()}));
                        batch.part(
                            id,
                            "session.tool.called",
                            json!({"id":call.id,"name":call.name,"input":call.arguments}),
                        );
                        step.tools.insert(call.id, call.name);
                    }
                    Event::ToolProgress { id: call, output } => {
                        if let Some(name) = step.tools.get(&call) {
                            batch.part(
                                id,
                                "session.tool.progress",
                                json!({
                                    "id":call,"name":name,"metadata":{"output":output}
                                }),
                            );
                        }
                    }
                    Event::ToolFinished(Message::ToolResult {
                        images: _,
                        id: call,
                        content,
                        is_error,
                    }) => {
                        let Some(name) = step.tools.remove(&call) else {
                            return vec![];
                        };
                        let mut body = json!({"id":call,"name":name,"content":[{"type":"text","text":content}]});
                        let kind = if is_error {
                            body["error"] = json!({"message":content});
                            "session.tool.failed"
                        } else {
                            "session.tool.success"
                        };
                        batch.part(id, kind, body)
                    }
                    _ => {}
                }
            }
        }
        batch.events
    }
}
