use crate::{Control, Event};
use gcode_ai::{Message, Tool, ToolCall};
use serde_json::{json, Value};
use std::{io, sync::Arc};

pub type ScheduleTask = Arc<dyn Fn(&Value) -> io::Result<Value> + Send + Sync>;

pub(super) fn definition() -> Tool {
    Tool {
        name: "schedule_task".into(),
        description: "Use start with only projectID, name and prompt for one immediate independent background task requested by the user. Its result returns to this conversation. Queued does not mean completed. Use list alone to get available projects and this assistant's scheduled tasks. Use list with both projectID and taskID to inspect one unassigned task or this assistant's task. Create requires projectID, name, schedule and either prompt or source. For every update copy both projectID and taskID from the same result and include the changed fields.".into(),
        parameters: json!({
            "type":"object","additionalProperties":false,"required":["action"],
            "properties":{
                "action":{"type":"string","enum":["list","start","create","update"]},
                "projectID":{"type":"string","description":"Required for create and update. For update copy the task's projectID even when only changing enabled."},
                "taskID":{"type":"string","description":"Required for update. Always send the matching projectID with taskID."},
                "name":{"type":"string"},
                "enabled":{"type":"boolean","description":"To pause or resume send action=update, projectID, taskID and enabled=false or true."},
                "prompt":{"type":"string","description":"Coding task instructions"},
                "source":{"type":"string","description":"Supported GCode script template"},
                "schedule":{
                    "type":"object","additionalProperties":false,"required":["kind","timezone"],
                    "properties":{
                        "kind":{"type":"string","enum":["daily","weekly","once","cron","interval"]},
                        "seconds":{"type":"integer","minimum":60,"maximum":31622400,"description":"Required for interval. Fixed delay in seconds, from 60 seconds to 366 days."},
                        "timezone":{"type":"string","description":"IANA time zone, e.g. Asia/Shanghai"},
                        "times":{"type":"array","items":{"type":"string"},"description":"Daily and weekly local times in HH:mm"},
                        "weekdays":{"type":"array","items":{"type":"integer","minimum":0,"maximum":6},"description":"Weekly, Sunday=0"},
                        "date":{"type":"string","description":"Once, YYYY-MM-DD"},
                        "time":{"type":"string","description":"Once, HH:mm"},
                        "cron":{"type":"string","description":"Five-field cron expression"}
                    }
                }
            }
        }),
    }
}

pub(super) async fn execute(
    control: &Control,
    call: ToolCall,
    emit: &mut impl FnMut(Event),
) -> Message {
    let changed = matches!(call.arguments["action"].as_str(), Some("start" | "create" | "update"));
    let handler = control.schedule_task.clone();
    let child = control.is_child();
    let stop = control.stopped.clone();
    let result = tokio::task::spawn_blocking(move || {
        if stop.load(std::sync::atomic::Ordering::Acquire) {
            return Err(io::Error::other("cancelled"));
        }
        let handler = handler
            .filter(|_| !child)
            .ok_or_else(|| io::Error::other("schedule_task unavailable"))?;
        handler(&call.arguments)
    })
    .await
    .unwrap_or_else(|error| Err(io::Error::other(error)));
    let is_error = result.is_err();
    let content = match result {
        Ok(value) => {
            if changed {
                if let Some(project) = value["projectID"].as_str() {
                    emit(Event::ScheduledTasksChanged(project.to_owned()));
                }
            }
            value.to_string()
        }
        Err(error) => error.to_string(),
    };
    Message::ToolResult {
        id: call.id,
        content,
        is_error,
        images: vec![],
    }
}
