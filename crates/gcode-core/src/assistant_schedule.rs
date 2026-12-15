use crate::{
    lock,
    schedule_api::{invalid, missing, project_id, schedule_owner, task_row, text},
    Application,
};
use gcode_automation::{Job, Scheduler};
use serde_json::{json, Value};
use std::io::{Error, ErrorKind, Result};

fn target<'a>(
    s: &'a Scheduler,
    projects: &[Value],
    assistant_id: &str,
    args: &Value,
) -> Result<&'a Job> {
    let id = args["taskID"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::InvalidInput,
                "Provide both taskID and projectID. Use list to find this assistant's tasks.",
            )
        })?;
    let job = s.jobs().get(id);
    let scope = args["projectID"].as_str().ok_or_else(|| {
        let hint = job
            .filter(|j| schedule_owner(&j.presentation) == Some(assistant_id))
            .map(|j| {
                format!(
                    " Retry with {} and the changed fields.",
                    json!({"action":args["action"],"projectID":project_id(projects,j),"taskID":id})
                )
            })
            .unwrap_or_default();
        Error::new(
            ErrorKind::InvalidInput,
            format!("Missing projectID. Provide both projectID and taskID.{hint}"),
        )
    })?;
    job.filter(|j| {
        project_id(projects, j) == scope
            && schedule_owner(&j.presentation).is_none_or(|owner| owner == assistant_id)
    })
    .ok_or_else(missing)
}
fn item(s: &Scheduler, projects: &[Value], job: &Job) -> Value {
    json!({"projectID":project_id(projects,job),"taskID":job.task.id,"task":task_row(s,job)})
}

fn patch(row: &mut Value, args: &Value) -> Result<()> {
    for key in ["name", "enabled", "schedule"] {
        if let Some(value) = args.get(key) {
            row[key] = value.clone();
        }
    }
    if !matches!(
        text(&row["schedule"], "kind"),
        "daily" | "weekly" | "once" | "cron" | "interval"
    ) || text(&row["schedule"], "timezone").trim().is_empty()
        || text(row, "name").trim().is_empty()
    {
        return Err(invalid());
    }
    let execution = row["execution"].as_object_mut().ok_or_else(invalid)?;
    match (args.get("prompt"), args.get("source")) {
        (Some(prompt), None) if prompt.as_str().is_some_and(|p| !p.trim().is_empty()) => {
            execution.remove("source");
            execution.insert("kind".into(), json!("prompt"));
            execution.insert("prompt".into(), prompt.clone());
        }
        (None, Some(source)) if source.is_string() => {
            execution.remove("prompt");
            execution.insert("kind".into(), json!("script"));
            execution.insert("source".into(), source.clone());
        }
        (None, None) if !execution.is_empty() => (),
        _ => return Err(invalid()),
    }
    Ok(())
}

impl Application {
    pub fn assistant_schedule(&self, assistant_id: &str, args: &Value) -> Result<Value> {
        let bot = self.contacts.bot(assistant_id)?;
        if bot["enabled"] != true {
            return Err(missing());
        }
        let action = text(args, "action");
        let fields = args.as_object().ok_or_else(invalid)?;
        if fields.keys().any(|k| {
            !matches!(
                k.as_str(),
                "action"
                    | "projectID"
                    | "taskID"
                    | "name"
                    | "enabled"
                    | "schedule"
                    | "prompt"
                    | "source"
            )
        }) {
            return Err(invalid());
        }
        if action == "list" {
            let s = lock(&self.scheduler)?;
            let settings = self.settings("GET", &Value::Null)?;
            let projects = settings["projects"].as_array().ok_or_else(invalid)?;
            let tasks = match fields.len() {
                1 => s
                    .jobs()
                    .values()
                    .filter(|job| schedule_owner(&job.presentation) == Some(assistant_id))
                    .map(|job| item(&s, projects, job))
                    .collect::<Vec<_>>(),
                2 | 3
                    if fields
                        .keys()
                        .all(|k| matches!(k.as_str(), "action" | "projectID" | "taskID")) =>
                {
                    vec![item(
                        &s,
                        projects,
                        target(&s, projects, assistant_id, args)?,
                    )]
                }
                _ => return Err(invalid()),
            };
            let projects = projects
                .iter()
                .map(|p| json!({"id":p["id"],"name":p["name"],"directory":p["path"]}))
                .collect::<Vec<_>>();
            return Ok(json!({"projects":projects,"tasks":tasks}));
        }
        let scope = text(args, "projectID");
        self.schedule(|s| {
            let settings = self.settings("GET", &Value::Null)?;
            let projects = settings["projects"].as_array().ok_or_else(invalid)?;
            if action == "start" {
                if scope.is_empty() || text(args, "prompt").trim().is_empty()
                    || text(args, "name").trim().is_empty()
                    || fields.keys().any(|k| !matches!(k.as_str(), "action" | "name" | "prompt" | "projectID"))
                {
                    return Err(invalid());
                }
                // One-off dispatches use the scheduler's validated task schema. They never install a job.
                let row = json!({
                    "name":args["name"],"enabled":false,
                    "schedule":{"kind":"interval","seconds":60,"timezone":"UTC"},
                    "execution":{"kind":"prompt","prompt":args["prompt"],"assistantID":assistant_id,
                        "providerID":bot["providerID"],"modelID":bot["modelID"],"variant":bot["variant"]}
                });
                let (task, project) = self.scheduled_task(scope, projects, &settings, &row, None)?;
                let occupied = s.runs().iter().any(|r| {
                    r.directory.as_ref() == Some(&task.project) && matches!(r.status,
                        gcode_automation::Status::Running | gcode_automation::Status::Stopping)
                });
                if occupied {
                    return Err(Error::new(ErrorKind::WouldBlock, "A task is already running in this project"));
                }
                let presentation = json!({"projectId":scope,"boundProjectId":project,"execution":row["execution"]});
                s.enqueue_adhoc(task, crate::now(), presentation)?;
                let run = s.runs().last().ok_or_else(missing)?;
                return Ok(json!({"runID":run.id,"projectID":scope,"name":run.name,"status":"queued"}));
            }
            let (mut row, method) = match action {
                "create" if !scope.trim().is_empty() && !fields.contains_key("taskID") => {
                    let id = gcode_sessions::new_message_id()?;
                    if s.jobs().contains_key(&id) {
                        return Err(invalid());
                    }
                    (json!({"id":id,"execution":{},"enabled":true}), "POST")
                }
                "update" => {
                    let job = target(s, projects, assistant_id, args)?;
                    if fields.len() <= 3 {
                        return Err(Error::new(
                            ErrorKind::InvalidInput,
                            "Provide at least one changed field",
                        ));
                    }
                    (task_row(s, job), "PATCH")
                }
                _ => return Err(invalid()),
            };
            patch(&mut row, args)?;
            self.save_schedule(s, &settings, scope, &row, method, Some(assistant_id))?;
            let job = s.jobs().get(text(&row, "id")).ok_or_else(missing)?;
            Ok(item(s, projects, job))
        })
    }
}
