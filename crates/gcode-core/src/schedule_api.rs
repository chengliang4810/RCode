use crate::{driver::ScheduledEvent, lock, now, Application};
use gcode_automation::{Dispatch, Job, Schedule, Scheduler, SessionPolicy, Status, Task};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Error, ErrorKind, Result},
    path::Path,
};

pub(super) fn validate_effort(
    model: &gcode_ai::settings::Model,
    effort: Option<&str>,
) -> Result<()> {
    if effort.is_some_and(|level| {
        !level.is_empty()
            && level != "off"
            && !model.metadata.reasoning_levels.iter().any(|v| v == level)
    }) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "unsupported scheduled reasoning effort",
        ));
    }
    Ok(())
}

pub(super) fn invalid() -> Error {
    Error::new(ErrorKind::InvalidInput, "invalid scheduled task")
}
pub(super) fn missing() -> Error {
    Error::new(ErrorKind::NotFound, "scheduled task not found")
}
pub(super) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
fn decode(value: &str) -> String {
    url::form_urlencoded::parse(
        format!("id={}", value.replace('+', "%2B").replace('&', "%26")).as_bytes(),
    )
    .next()
    .map(|(_, s)| s.into_owned())
    .unwrap_or_default()
}
fn status(v: Status) -> &'static str {
    match v {
        Status::Running | Status::Stopping => "running",
        Status::Completed => "success",
        Status::Stopped => "cancelled",
        Status::Failed | Status::Interrupted => "error",
    }
}
fn parse_schedule(s: &Value) -> Result<Schedule> {
    Ok(match text(s, "kind") {
        "once" => Schedule::once_local(text(s, "date"), text(s, "time"), text(s, "timezone"))?,
        "interval" => Schedule::Interval(s["seconds"].as_u64().ok_or_else(invalid)?),
        "cron" => Schedule::Cron(text(s, "cron").into()),
        "weekly" | "daily" => Schedule::Calendar {
            times: if s["times"].is_null() {
                vec![text(s, "time").into()]
            } else {
                serde_json::from_value(s["times"].clone()).map_err(|_| invalid())?
            },
            weekdays: if s["kind"] == "daily" {
                (0..7).collect()
            } else {
                serde_json::from_value(s["weekdays"].clone()).map_err(|_| invalid())?
            },
        },
        _ => return Err(invalid()),
    })
}

fn template(source: &str, scope: &str) -> Result<(String, Option<Value>)> {
    let bad = || {
        Error::new(
            ErrorKind::InvalidInput,
            "unsupported scheduled script, expected gcode.sessions.create template",
        )
    };
    let mut s = source.trim();
    while s.starts_with("//") {
        s = s.split_once('\n').ok_or_else(bad)?.1.trim_start();
    }
    let mut query = None;
    if let Some(rest) = s.strip_prefix("const model = await gcode.models.match(") {
        let (head, tail) = rest.split_once('\n').ok_or_else(bad)?;
        query = Some(
            serde_json::from_str(head.trim_end().strip_suffix(')').ok_or_else(bad)?)
                .map_err(|_| bad())?,
        );
        s = tail.trim_start();
    }
    if scope.is_empty() {
        s = s
            .strip_prefix("const { projects } = await gcode.projects.list()")
            .ok_or_else(bad)?
            .trim_start();
        let (skip, tail) = s.split_once('\n').ok_or_else(bad)?;
        let literal = skip
            .trim_end()
            .strip_prefix("if (!projects.length) return run.skip(")
            .and_then(|t| t.strip_suffix(')'))
            .ok_or_else(bad)?;
        serde_json::from_str::<String>(literal).map_err(|_| bad())?;
        s = tail.trim_start();
    }
    s = s
        .strip_prefix("await gcode.sessions.create({")
        .ok_or_else(bad)?
        .trim_start()
        .strip_prefix("project:")
        .ok_or_else(bad)?
        .trim_start();
    let project = if scope.is_empty() {
        "projects[0].id".into()
    } else {
        serde_json::to_string(scope)?
    };
    let (comment, tail) = s
        .strip_prefix(&project)
        .and_then(|s| s.strip_prefix(','))
        .and_then(|s| s.split_once('\n'))
        .ok_or_else(bad)?;
    if !comment.trim().is_empty() && !comment.trim().starts_with("//") {
        return Err(bad());
    }
    let mut chars = tail
        .trim_start()
        .strip_prefix("prompt:")
        .ok_or_else(bad)?
        .trim_start()
        .strip_prefix('`')
        .ok_or_else(bad)?
        .chars();
    let mut prompt = String::new();
    loop {
        match chars.next().ok_or_else(bad)? {
            '`' => break,
            '$' if chars.as_str().starts_with('{') => return Err(bad()),
            '\\' => prompt.push(match chars.next().ok_or_else(bad)? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                c @ ('\\' | '$' | '`') => c,
                _ => return Err(bad()),
            }),
            c => prompt.push(c),
        }
    }
    let mut end = chars
        .as_str()
        .trim_start()
        .strip_prefix(',')
        .ok_or_else(bad)?
        .trim_start();
    if query.is_some() {
        end = end.strip_prefix("model,").ok_or_else(bad)?.trim_start();
    }
    let end = end
        .strip_prefix("wait:")
        .ok_or_else(bad)?
        .trim_start()
        .strip_prefix("true,")
        .ok_or_else(bad)?
        .trim();
    if end != "})" {
        return Err(bad());
    }
    Ok((prompt, query))
}

pub(super) fn schedule_owner(row: &Value) -> Option<&str> {
    row["execution"]["assistantID"].as_str()
}

pub(super) fn project_id<'a>(projects: &'a [Value], job: &'a Job) -> &'a str {
    job.presentation["projectId"].as_str().unwrap_or_else(|| {
        projects
            .iter()
            .find(|p| Path::new(text(p, "path")) == job.task.project)
            .map(|p| text(p, "id"))
            .unwrap_or_default()
    })
}
fn bound_project<'a>(
    projects: &'a [Value],
    presentation: &Value,
    directory: &Path,
) -> Result<&'a Value> {
    let id = presentation["boundProjectId"]
        .as_str()
        .unwrap_or_else(|| text(presentation, "projectId"));
    projects
        .iter()
        .find(|project| {
            (id.is_empty() || text(project, "id") == id)
                && Path::new(text(project, "path")) == directory
        })
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "scheduled project removed or moved"))
}

pub(super) fn task_row(s: &Scheduler, job: &Job) -> Value {
    with_recent(
        job,
        s.runs().iter().rev().find(|r| r.task_id == job.task.id),
    )
}
fn with_recent(job: &Job, recent: Option<&gcode_automation::Run>) -> Value {
    let t = &job.task;
    let mut row = job.presentation.clone();
    if let Some(obj) = row.as_object_mut() {
        obj.remove("projectId");
        obj.remove("boundProjectId");
    } else {
        let (provider, model) = t.model.split_once('/').unwrap_or_default();
        row = json!({"execution":{"prompt":t.prompt,"providerID":provider,"modelID":model,"variant":t.effort},"schedule":{"timezone":t.timezone}});
        match &t.schedule {
            Schedule::Cron(expr) => {
                row["schedule"]["kind"] = json!("cron");
                row["schedule"]["cron"] = json!(expr);
            }
            Schedule::Interval(v) => {
                row["schedule"]["kind"] = json!("interval");
                row["schedule"]["seconds"] = json!(v);
            }
            Schedule::Once(v) => {
                row["schedule"]["kind"] = json!("once");
                row["schedule"]["at"] = json!(v * 1000);
            }
            Schedule::Calendar { times, weekdays } => {
                row["schedule"] =
                    json!({"kind":"weekly","times":times,"weekdays":weekdays,"timezone":t.timezone})
            }
            Schedule::Invalid(v) => row["schedule"] = v.clone(),
        }
    }
    row["id"] = json!(t.id);
    row["name"] = json!(t.name);
    row["enabled"] = json!(t.enabled);
    row["state"] = json!({"lastStatus":recent.map(|r|status(r.status)),"lastRunAt":recent.map(|r|r.started_at*1000),"lastSessionId":recent.and_then(|r|r.session_id.as_ref()),"nextRunAt":job.next_at.map(|v|v*1000),"lastError":job.error});
    row
}
type Query = HashMap<String, String>;
fn history(s: &Scheduler, projects: &[Value], query: &Query) -> Result<Value> {
    let limit = query
        .get("limit")
        .map(|x| x.parse::<usize>().map_err(|_| invalid()))
        .transpose()?
        .unwrap_or(20)
        .clamp(1, 100);
    let end = match query.get("before") {
        Some(cursor) => s
            .runs()
            .iter()
            .position(|r| r.id == *cursor)
            .ok_or_else(invalid)?,
        None => s.runs().len(),
    };
    let mut rows = vec![];
    let mut cursor = None;
    for run in s.runs()[..end].iter().rev() {
        let job = s.jobs().get(&run.task_id);
        let project = run
            .project_id
            .as_deref()
            .or_else(|| job.map(|j| project_id(projects, j)))
            .unwrap_or_default();
        if query.get("runId").is_some_and(|id| id != &run.id)
            || query.get("projectId").is_some_and(|p| p != project)
            || query.get("taskId").is_some_and(|id| *id != run.task_id)
        {
            continue;
        }
        if rows.len() == limit {
            cursor = rows.last().map(|r: &Value| r["id"].clone());
            break;
        }
        rows.push(json!({
            "id":run.id,"projectId":project,"taskId":if run.adhoc{""}else{&run.task_id},"taskName":run.name.as_ref().or_else(||job.map(|j|&j.task.name)).unwrap_or(&run.task_id),
            "trigger":if run.adhoc{"adhoc"}else if run.manual{"manual"}else{"scheduled"},"status":status(run.status),"sessionId":run.session_id,
            "startedAt":run.started_at*1000,"finishedAt":run.finished_at.map(|t|t*1000),"durationMs":run.finished_at.map(|t|(t-run.started_at).max(0)*1000),
            "directory":run.directory.as_ref().or_else(||job.map(|j|&j.task.project)),"error":if run.status==Status::Interrupted{Some("interrupted")}else{None}
        }));
        if query.contains_key("runId") {
            break;
        }
    }
    Ok(json!({"runs":rows,"complete":cursor.is_none(),"nextCursor":cursor}))
}

impl Application {
    pub(super) fn validate_scheduled_project(&self, dispatch: &Dispatch) -> Result<()> {
        if dispatch.run.project_id.is_none() {
            return Ok(());
        }
        let settings = self.settings("GET", &Value::Null)?;
        let projects = settings["projects"].as_array().ok_or_else(invalid)?;
        bound_project(projects, &dispatch.presentation, &dispatch.task.project)?;
        Ok(())
    }
    pub fn schedule_event(&self, event: &ScheduledEvent) -> Result<Option<Value>> {
        let run_id = match event {
            ScheduledEvent::Started { run_id, .. } | ScheduledEvent::Finished { run_id, .. } => {
                run_id
            }
            ScheduledEvent::Agent { .. } => return Ok(None),
        };
        let scheduler = lock(&self.scheduler)?;
        let run = scheduler
            .runs()
            .iter()
            .rev()
            .find(|r| r.id == *run_id)
            .ok_or_else(missing)?;
        Ok(Some(json!({
            "type":"gcode:scheduled-task-ran",
            "properties":{
                "projectId":run.project_id.as_deref().unwrap_or_default(),
                "taskId":if run.adhoc { "" } else { &run.task_id },
                "runId":run.id,
                "status":status(run.status),
                "ranAt":run.started_at*1000,
                "sessionId":run.session_id
            }
        })))
    }

    fn script_route(&self, method: &str, parts: &[&str], body: &Value) -> Result<Value> {
        if (method, parts) == ("GET", &["api"][..]) {
            return Ok(json!({"methods":[
                {"name":"gcode.sessions.create","signature":"create({ project, prompt, model, wait })","description":"在指定项目新建会话并执行提示词"},
                {"name":"gcode.models.match","signature":"match(query)","description":"传入唯一模型 ID 或包含 providerID 和 modelID 的 JSON 对象"},
                {"name":"gcode.projects.list","signature":"list()","description":"获取本机项目列表"}
            ]}));
        }
        let settings = self.settings("GET", &Value::Null)?;
        let projects = settings["projects"].as_array().ok_or_else(invalid)?;
        let detail = |s: &Scheduler, id: &str| -> Result<Value> {
            let run = s
                .runs()
                .iter()
                .rev()
                .find(|r| r.id == id)
                .ok_or_else(missing)?;
            let page = history(s, projects, &Query::from([("runId".into(), id.into())]))?;
            let mut dto = page["runs"][0].clone();
            dto["sourceSnapshot"] = json!(run.source);
            Ok(json!({"run":dto}))
        };
        match (method, parts) {
            ("POST", ["run"]) => {
                let source = text(body, "source");
                let project = source
                    .lines()
                    .find_map(|line| line.trim_start().strip_prefix("project:"))
                    .ok_or_else(invalid)?
                    .trim();
                let scope = if project.starts_with("projects[0].id,") {
                    String::new()
                } else {
                    serde_json::Deserializer::from_str(project)
                        .into_iter::<String>()
                        .next()
                        .ok_or_else(invalid)?
                        .map_err(|_| invalid())?
                };
                let name = match text(body, "name") {
                    "" => "临时运行",
                    name => name,
                };
                let mut row = json!({"name":name,"execution":{"kind":"script","source":source},"enabled":false,"schedule":{"kind":"interval","seconds":60,"timezone":"UTC"}});
                for field in ["providerID", "modelID", "variant"] {
                    if let Some(value) = body.get(field) {
                        row["execution"][field] = value.clone();
                    }
                }
                let (task, project_id) =
                    self.scheduled_task(&scope, projects, &settings, &row, None)?;
                self.schedule(|s| {
                    s.enqueue_adhoc(
                        task,
                        now(),
                        json!({"projectId":scope,"boundProjectId":project_id,"execution":row["execution"]}),
                    )?;
                    detail(s, &s.runs().last().ok_or_else(missing)?.id)
                })
            }
            ("GET", ["runs", id]) => detail(&*lock(&self.scheduler)?, id),
            ("POST", ["runs", id, "cancel"]) => self.schedule(|s| {
                let task = s
                    .runs()
                    .iter()
                    .rev()
                    .find(|r| r.id == *id)
                    .ok_or_else(missing)?
                    .task_id
                    .clone();
                s.stop(&task, id)?;
                Ok(json!({"cancelled":true}))
            }),
            _ => Err(missing()),
        }
    }
    fn scheduled_model(
        &self,
        project: &Value,
        settings: &Value,
        e: &Value,
        query: Option<Value>,
    ) -> Result<String> {
        let normalize = |s: &str| {
            s.to_lowercase()
                .replace(['-', '_'], " ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };

        let models = self
            .models
            .try_read()
            .map_err(|_| Error::other("model settings busy"))?;
        let available = || {
            models
                .connections()
                .flat_map(|c| c.models.iter().map(move |m| (c.id.as_str(), m.id.as_str())))
        };
        let unavailable = || Error::new(ErrorKind::InvalidInput, "scheduled model unavailable");
        let explicit = |v: &Value| -> Result<String> {
            let provider = text(v, "providerID");
            let model = text(v, "modelID");
            if !available().any(|pair| pair == (provider, model)) {
                return Err(unavailable());
            }
            Ok(format!("{provider}/{model}"))
        };
        let configured = !text(e, "providerID").is_empty() || !text(e, "modelID").is_empty();
        match query {
            Some(q) => {
                let selected = match &q {
                    Value::Object(fields) if fields.len() == 2 => explicit(&q)?,
                    Value::String(id) if !id.trim().is_empty() => {
                        let exact = available().any(|(_, m)| m == id);
                        let search = normalize(id);
                        let mut candidates = available().filter(|(_, m)| {
                            if exact {
                                *m == id
                            } else {
                                normalize(m) == search
                            }
                        });
                        let (provider, model) = candidates.next().ok_or_else(unavailable)?;
                        if candidates.next().is_some() {
                            return Err(Error::new(
                                ErrorKind::InvalidInput,
                                "ambiguous scheduled model; specify providerID and modelID",
                            ));
                        }
                        format!("{provider}/{model}")
                    }
                    _ => return Err(invalid()),
                };
                if configured && selected != explicit(e)? {
                    return Err(invalid());
                }
                Ok(selected)
            }
            None if configured => explicit(e),
            None => {
                let preferred = [
                    text(project, "defaultModel"),
                    text(settings, "defaultModel"),
                ];
                available()
                    .map(|(c, m)| format!("{c}/{m}"))
                    .min_by_key(|id| preferred.iter().position(|p| *p == id).unwrap_or(2))
                    .ok_or_else(unavailable)
            }
        }
    }
    pub(super) fn scheduled_task(
        &self,
        scope: &str,
        projects: &[Value],
        settings: &Value,
        row: &Value,
        existing: Option<&Job>,
    ) -> Result<(Task, String)> {
        let project = if let Some(job) = existing {
            Some(bound_project(
                projects,
                &job.presentation,
                &job.task.project,
            )?)
        } else if scope.is_empty() {
            projects.first()
        } else {
            projects.iter().find(|p| p["id"] == scope)
        }
        .ok_or_else(missing)?;
        let e = &row["execution"];
        if [row, e].iter().any(|item| item.get("agent").is_some()) {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "agents can only be selected for delegated tasks",
            ));
        }
        let (prompt, query) = match text(e, "kind") {
            "script" => template(text(e, "source"), scope)?,
            "prompt" | "session" | "" => (text(e, "prompt").to_owned(), None),
            _ => return Err(invalid()),
        };
        let model = self.scheduled_model(project, settings, e, query)?;
        let effort = match &e["variant"] {
            Value::Null => None,
            Value::String(level) if level.is_empty() || level == "off" => None,
            Value::String(level) => {
                let (connection, id) = model.split_once('/').ok_or_else(invalid)?;
                let models = self
                    .models
                    .try_read()
                    .map_err(|_| Error::other("model settings busy"))?;
                let (_, config) = models.resolve(connection, id).map_err(Error::other)?;
                validate_effort(&config, Some(level))?;
                Some(level.clone())
            }
            _ => return Err(invalid()),
        };
        let schedule = &row["schedule"];
        let directory = Path::new(text(project, "path"));
        let session = match text(e, "sessionId") {
            "" => SessionPolicy::New,
            id => {
                let session = self.sessions.snapshot(id)?;
                if session.project_root()?.canonicalize()? != directory.canonicalize()? {
                    return Err(invalid());
                }
                SessionPolicy::Continue(id.into())
            }
        };
        Ok((
            Task {
                id: text(row, "id").into(),
                name: text(row, "name").into(),
                project: directory.into(),
                enabled: row["enabled"].as_bool().ok_or_else(invalid)?,
                prompt,
                model,
                effort,
                timezone: text(schedule, "timezone").into(),
                schedule: parse_schedule(schedule)?,
                session,
            },
            text(project, "id").into(),
        ))
    }

    pub(super) fn save_schedule(
        &self,
        s: &mut Scheduler,
        settings: &Value,
        scope: &str,
        row: &Value,
        method: &str,
        assistant: Option<&str>,
    ) -> Result<()> {
        let projects = settings["projects"].as_array().ok_or_else(invalid)?;
        let existing = s.jobs().get(text(row, "id"));
        let owner = existing.and_then(|job| schedule_owner(&job.presentation));
        if owner.zip(assistant).is_some_and(|(a, b)| a != b) {
            return Err(missing());
        }
        let mut execution = row["execution"].clone();
        if row.get("assistantID").is_some()
            || row.get("assistantId").is_some()
            || execution.get("assistantId").is_some()
            || execution
                .get("assistantID")
                .is_some_and(|v| owner.is_none_or(|id| v != id))
        {
            return Err(invalid());
        }
        let (task, project_id) = self.scheduled_task(scope, projects, settings, row, existing)?;
        if let Some(id) = owner.or(assistant) {
            let fields = execution.as_object_mut().ok_or_else(invalid)?;
            fields.insert("assistantID".into(), json!(id));
            if fields.get("kind").is_none_or(|v| v != "script")
                && !fields.contains_key("providerID")
            {
                let (provider, model) = task.model.split_once('/').ok_or_else(invalid)?;
                fields.insert("providerID".into(), json!(provider));
                fields.insert("modelID".into(), json!(model));
            }
        }
        let presentation = json!({"projectId":scope,"boundProjectId":project_id,"execution":execution,"schedule":row["schedule"]});
        if existing.is_some_and(|j| j.task == task && j.presentation == presentation) {
            return Ok(());
        }
        if existing.is_some() && method == "POST" {
            return Err(Error::new(ErrorKind::AlreadyExists, "task exists"));
        }
        s.save_presented(task, now(), presentation)
    }

    pub fn schedule_route(&self, method: &str, path: &str, body: &Value) -> Option<Result<Value>> {
        let (path, params) = path.split_once('?').unwrap_or((path, ""));
        let segments = path.trim_matches('/').split('/').collect::<Vec<_>>();
        let (project, rest) = match segments.as_slice() {
            ["api", "gcode", "scripts", parts @ ..] => {
                return Some(self.script_route(method, parts, body))
            }
            ["api", "gcode", "scheduled-task-runs"] if method == "GET" => {
                let query = url::form_urlencoded::parse(params.as_bytes())
                    .into_owned()
                    .collect::<Query>();
                return Some(self.settings("GET", &Value::Null).and_then(|settings| {
                    let scheduler = lock(&self.scheduler)?;
                    history(
                        &scheduler,
                        settings["projects"].as_array().ok_or_else(invalid)?,
                        &query,
                    )
                }));
            }
            ["api", "projects", id, "scheduled-tasks", rest @ ..] => (Some(decode(id)), rest),
            ["api", "gcode", "scheduled-tasks", rest @ ..] => (None, rest),
            _ => return None,
        };
        let catalog = project.is_none() && rest.is_empty() && method == "GET";
        let query = url::form_urlencoded::parse(params.as_bytes())
            .into_owned()
            .collect::<Query>();
        let scope = project
            .or_else(|| query.get("projectId").cloned())
            .unwrap_or_else(|| text(body, "projectId").into());
        let row = &body["task"];
        let id = rest
            .first()
            .map(|id| decode(id))
            .unwrap_or_else(|| text(row, "id").into());
        let operation = |s: &mut Scheduler| -> Result<Value> {
            let settings = self.settings("GET", &Value::Null)?;
            let projects = settings["projects"].as_array().ok_or_else(invalid)?;
            let rows = |s: &Scheduler| {
                let mut recent = HashMap::new();
                for run in s.runs().iter().rev() {
                    if s.jobs().contains_key(&run.task_id) {
                        recent.entry(&run.task_id).or_insert(run);
                        if recent.len() == s.jobs().len() {
                            break;
                        }
                    }
                }
                s.jobs()
                    .values()
                    .filter(|j| catalog || project_id(projects, j) == scope)
                    .map(|j| {
                        let task = with_recent(j, recent.get(&j.task.id).copied());
                        if catalog {
                            json!({"projectId":project_id(projects,j),"task":task})
                        } else {
                            task
                        }
                    })
                    .collect::<Vec<_>>()
            };
            if method == "GET" && rest.is_empty() {
                return Ok(json!({"tasks":rows(s),"failedProjectIds":[]}));
            }
            if id.is_empty() || id.len() > 256 || (!text(row, "id").is_empty() && row["id"] != id) {
                return Err(invalid());
            }
            let existing = s.jobs().get(&id);
            if existing.is_some_and(|j| project_id(projects, j) != scope) {
                return Err(missing());
            }
            if existing.is_none() && !matches!((method, rest), ("POST" | "PUT", [])) {
                return Err(missing());
            }
            match (method, rest) {
                ("GET", [_]) => {
                    return Ok(
                        json!({"task":task_row(s,existing.ok_or_else(missing)?),"projectId":scope}),
                    )
                }
                ("DELETE", [_]) => s.remove(&id)?,
                ("POST", [_, "run"]) => {
                    if !existing.ok_or_else(missing)?.task.enabled {
                        return Err(invalid());
                    }
                    s.enqueue(&id, now())?;
                    let run = s.runs().last().ok_or_else(missing)?;
                    return Ok(
                        json!({"ok":true,"sessionId":run.session_id,"runId":run.id,"task":task_row(s,&s.jobs()[&id])}),
                    );
                }
                ("POST", [_, "stop"]) => s.stop(&id, text(body, "runId"))?,
                ("PATCH", [] | [_])
                    if row.as_object().is_some_and(|r| {
                        r.len() == 2 && r.contains_key("id") && r.contains_key("enabled")
                    }) =>
                {
                    s.set_enabled(&id, row["enabled"].as_bool().ok_or_else(invalid)?, now())?;
                }
                ("PATCH", [] | [_]) | ("PUT" | "POST", []) => {
                    if row["id"] != id {
                        return Err(invalid());
                    }
                    self.save_schedule(s, &settings, &scope, row, method, None)?;
                }
                _ => return Err(invalid()),
            }
            Ok(
                json!({"ok":true,"schedulerSynced":true,"projectId":scope,"tasks":rows(s),"task":s.jobs().get(&id).map(|job|task_row(s,job))}),
            )
        };
        if method == "GET" {
            Some(lock(&self.scheduler).and_then(|mut s| operation(&mut s)))
        } else {
            Some(self.schedule(operation))
        }
    }
}
