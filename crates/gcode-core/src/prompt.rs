use super::{lock, Application, Submission};
use gcode_agent::{Delivery, Inbox};
use gcode_ai::{Image, Message};
use gcode_coding_agent::goal::{self, Goal, Status};
use gcode_coding_agent::{Event, Pending};
use gcode_sessions::Body;
use serde_json::{json, Value};
use std::{
    io::{Error, ErrorKind, Result},
    sync::Arc,
};

fn check_goal_mode(exploring: bool) -> Result<()> {
    if exploring {
        return Err(Error::new(
            ErrorKind::WouldBlock,
            "confirm or cancel the plan before starting a goal",
        ));
    }
    Ok(())
}

type Selection = (String, String, Option<String>);

pub(super) enum Source<'a> {
    Coding,
    Assistant(
        &'a gcode_sessions::Repository,
        gcode_coding_agent::ScheduleTask,
    ),
}

pub(super) struct Admission {
    pub session_selection: Selection,
    pub follow_up: Option<Selection>,
    pub plan: Option<String>,
    pub id: String,
    pub goal: Option<Goal>,
    pub parts: Option<Value>,
    pub schedule_task: Option<gcode_coding_agent::ScheduleTask>,
    pub source: Option<gcode_sessions::history::PromptSource>,
}

pub(super) fn receipt(sid: &str, id: &str, mode: Delivery, payload: &Value) -> Value {
    let delivery = match mode {
        Delivery::Steer => "steer",
        Delivery::FollowUp => "queue",
    };
    json!({"id":id,"sessionID":sid,"type":"user","delivery":delivery,"payload":payload})
}

fn expected_run(body: &Value) -> Result<Option<&str>> {
    match (body.get("requireRunning"), body.get("expectedRunID")) {
        (None | Some(Value::Bool(false)), None) => Ok(None),
        (Some(Value::Bool(true)), Some(Value::String(id)))
            if !id.trim().is_empty() && body["delivery"] == "queue" =>
        {
            Ok(Some(id))
        }
        _ => Err(Error::new(
            ErrorKind::InvalidInput,
            "invalid queue run guard",
        )),
    }
}

fn input(body: &Value) -> Result<Message> {
    let mut text = body["text"].as_str().unwrap_or_default().to_owned();
    let mut images = Vec::new();
    if let Some(files) = body.get("files") {
        for file in files
            .as_array()
            .ok_or_else(|| Error::other("invalid prompt files"))?
        {
            let uri = file["uri"]
                .as_str()
                .ok_or_else(|| Error::other("missing file URI"))?;
            let mut content = if let Some(image) = uri.strip_prefix("data:image/") {
                let (_, data) = image
                    .split_once(";base64,")
                    .filter(|(kind, _)| !kind.is_empty())
                    .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "invalid image"))?;
                gcode_tools::inline_image(data)?
            } else if uri.starts_with("file://") {
                let path = url::Url::parse(uri)
                    .map_err(Error::other)?
                    .to_file_path()
                    .map_err(|_| Error::other("invalid prompt file path"))?;
                let content = gcode_coding_agent::attachment(&path)?;
                if !content["image"].is_object() {
                    if file["mime"]
                        .as_str()
                        .is_some_and(|mime| mime.starts_with("image/"))
                    {
                        return Err(Error::new(ErrorKind::InvalidInput, "invalid image format"));
                    }
                    let body = content["text"]
                        .as_str()
                        .ok_or_else(|| Error::other("invalid prompt attachment"))?;
                    text.push_str(&format!(
                        "\n\n<attachment path={}>\n{}\n</attachment>",
                        json!(path),
                        body
                    ));
                    continue;
                }
                content
            } else {
                return Err(Error::other("unsupported prompt file"));
            };
            let image = &mut content["image"];
            let media_type = image["mimeType"]
                .as_str()
                .ok_or_else(|| Error::other("missing image type"))?
                .to_owned();
            let Value::String(data) = image["data"].take() else {
                return Err(Error::other("missing image data"));
            };
            images.push(Image { media_type, data });
        }
    }
    if text.trim().is_empty() && images.is_empty() {
        return Err(Error::other("empty prompt"));
    }
    Ok(Message::User { text, images })
}

fn edit(
    sid: &str,
    inbox: &mut Inbox<Pending>,
    action: &str,
    method: &str,
    body: &Value,
) -> Result<Value> {
    let id = &action["inbox/".len()..];
    if method == "PATCH" && body["delivery"] != "steer" {
        return Err(Error::other("invalid delivery"));
    }
    let missing = || Error::new(ErrorKind::NotFound, "prompt unavailable");
    if method == "DELETE" {
        inbox.withdraw(|item| item.id == id).ok_or_else(missing)?;
        return Ok(json!(true));
    }
    let item = inbox.steer(|item| item.id == id).ok_or_else(missing)?;
    Ok(receipt(sid, id, Delivery::Steer, &item.payload))
}
impl Application {
    pub(super) async fn session_model(
        &self,
        session: &gcode_sessions::Session,
    ) -> Result<(String, String, Option<String>)> {
        let branch = session.branch();
        let pair = branch.iter().rev().find_map(|entry| match &entry.body {
            Body::ModelChange { provider, model_id } => Some((provider.clone(), model_id.clone())),
            _ => None,
        });
        let (connection, model) = match pair {
            Some(pair) => pair,
            None => self
                .models
                .read()
                .await
                .connections()
                .find_map(|c| c.models.first().map(|m| (c.id.clone(), m.id.clone())))
                .ok_or_else(|| Error::other("model required"))?,
        };
        let effort = branch
            .iter()
            .rev()
            .find_map(|entry| match &entry.body {
                Body::ThinkingLevelChange { thinking_level } => Some(thinking_level.clone()),
                _ => None,
            })
            .filter(|s| s != "off");
        Ok((connection, model, effort))
    }

    pub async fn prompt(
        self: &Arc<Self>,
        method: &str,
        path: &str,
        body: &Value,
        emit: impl Fn(String, Event) + Send + Sync + 'static,
    ) -> Option<Result<Value>> {
        if let Some(result) = self.form_route(method, path, body).await {
            return Some(result);
        }
        let path = path.split_once('?').map_or(path, |(path, _)| path);
        if let Some(sid) = path
            .strip_prefix("/api/sessions/")
            .and_then(|p| p.strip_suffix("/delivery"))
        {
            return (method == "GET").then(|| self.delivery_status(sid));
        }
        if method == "POST" && matches!(path, "/api/rpc/gcode.goal/get" | "/rpc/gcode.goal/get") {
            return Some(
                self.read_goal(body["input"]["sessionID"].as_str().unwrap_or_default())
                    .map(|goal| json!({"output":goal})),
            );
        }
        let tail = path
            .strip_prefix("/api")
            .unwrap_or(path)
            .strip_prefix("/session/")?;
        if tail == "active" && method == "GET" {
            return Some(lock(&self.active).map(|active| {
                Value::Object(
                    active
                        .iter()
                        .flat_map(|(id, run)| {
                            std::iter::once((id, &run.run_id))
                                .chain(run.children.iter().map(|(id, child)| (id, &child.run_id)))
                        })
                        .map(|(id, run_id)| {
                            let mut status = json!({"type":"running","runID":run_id});
                            if active
                                .get(id)
                                .is_some_and(|run| run.control.waiting_shell())
                            {
                                status["waitingShell"] = true.into();
                            }
                            (id.clone(), status)
                        })
                        .collect(),
                )
            }));
        }
        if matches!(method, "PATCH" | "PUT") {
            let sid = tail.strip_suffix("/title").unwrap_or(tail);
            if !sid.is_empty() && !sid.contains('/') {
                let control = match self.running(sid) {
                    Ok(Some(control)) => control,
                    Ok(None) => return None,
                    Err(error) => return Some(Err(error)),
                };
                let Some(title) = body["title"].as_str() else {
                    return Some(Err(ErrorKind::InvalidInput.into()));
                };
                let response = match control.request_rename(title.to_owned()) {
                    Ok(response) => response,
                    Err(error) => return Some(Err(error)),
                };
                drop(control);
                // If the owner stopped before accepting the edit, use the idle route.
                return response.await.ok();
            }
        }
        let (sid, action) = tail.split_once('/')?;
        if method == "POST" && matches!(action, "prompt" | "command") && body.get("agent").is_some()
        {
            return Some(Err(Error::new(
                ErrorKind::InvalidInput,
                "agents can only be selected for delegated tasks",
            )));
        }
        match (method, action) {
            ("GET", route) if route.starts_with("commands/log/") => {
                let (id, cursor) = route.strip_prefix("commands/log/")?.split_once('/')?;
                let (tasks, sid, id, cursor) = (
                    self.shell.clone(),
                    sid.to_owned(),
                    id.to_owned(),
                    cursor.to_owned(),
                );
                Some(
                    tokio::task::spawn_blocking(move || tasks.log_page(&sid, &id, &cursor))
                        .await
                        .unwrap_or_else(|e| Err(Error::other(e))),
                )
            }
            ("GET", "commands" | "commands/status") => {
                let mut snapshot = json!({"commands":self.shell.snapshot(sid,action=="commands")});
                if self
                    .running(sid)
                    .ok()
                    .flatten()
                    .is_some_and(|control| control.waiting_shell())
                {
                    snapshot["waiting"] = true.into();
                }
                Some(Ok(snapshot))
            }
            ("POST", "commands/stop" | "commands/background") => {
                let id = body["id"].as_str().unwrap_or_default();
                let ok = if action == "commands/stop" {
                    self.shell.stop(sid, id)
                } else {
                    self.shell.background(sid, id)
                };
                Some(if ok {
                    Ok(
                        json!({"stopping":action == "commands/stop", "background":action == "commands/background"}),
                    )
                } else {
                    Err(ErrorKind::NotFound.into())
                })
            }
            ("GET" | "PUT", "ponytail") => {
                let app = self.clone();
                let sid = sid.to_owned();
                let update = (method == "PUT").then(|| body["mode"].clone());
                Some(
                    tokio::task::spawn_blocking(move || app.ponytail_mode(&sid, update))
                        .await
                        .map_err(Error::other)
                        .and_then(|result| result),
                )
            }
            ("POST", "compact") => Some(self.start_compact(sid, body, emit).await),
            ("POST", "prompt") => Some(self.admit(Source::Coding, sid, body, None, emit).await),
            ("POST", "command") if body["name"] == "goal" => {
                Some(self.goal_command(sid, body, emit).await)
            }
            ("POST", "command") => {
                let Some(name) = body["name"]
                    .as_str()
                    .filter(|s| !s.is_empty() && !s.contains([']', '\n', '\r']))
                else {
                    return Some(Err(Error::other("invalid command name")));
                };
                let mut payload = body.clone();
                if payload.get("id").is_none() {
                    payload["id"] = match gcode_sessions::new_message_id() {
                        Ok(id) => json!(id),
                        Err(error) => return Some(Err(error)),
                    };
                }
                let args = body["text"].as_str().unwrap_or_default();
                payload["draftText"] = json!(format!("/{name} {args}").trim_end());
                payload["text"] = if name == "plan" || name.starts_with("skill:") {
                    json!(format!("/{name} {args}"))
                } else {
                    json!(format!("[command:{name}] {args}"))
                };
                Some(self.admit(Source::Coding, sid, &payload, None, emit).await)
            }
            ("POST", "interrupt") => Some(match body["runID"].as_str().filter(|v| !v.is_empty()) {
                Some(run_id) => {
                    self.interrupt_prompt(sid, run_id, body.get("recoveryID"))
                        .await
                }
                None => Err(Error::new(ErrorKind::InvalidInput, "missing run ID")),
            }),
            ("POST", "ack-stopped-inbox") => Some(self.ack_stopped(sid, body, emit)),
            ("GET" | "PATCH", "inbox") => {
                let result = self.edit_inbox(sid, action, method, body);
                if result.is_ok() && method == "PATCH" {
                    emit(sid.into(), Event::InboxChanged);
                }
                Some(result)
            }
            ("PATCH" | "DELETE", a) if a.starts_with("inbox/") => {
                let result = self.edit_inbox(sid, action, method, body);
                if result.is_ok() && method == "DELETE" {
                    emit(sid.into(), Event::Cancelled(a[6..].into()));
                } else if result.is_ok() {
                    emit(sid.into(), Event::InboxChanged);
                }
                Some(result)
            }
            _ => None,
        }
    }

    fn ponytail_mode(&self, sid: &str, update: Option<Value>) -> Result<Value> {
        use gcode_coding_agent::ponytail;
        let mode = if let Some(value) = update {
            let mode = if value == "" {
                None
            } else {
                Some(
                    serde_json::from_value(value)
                        .map_err(|_| Error::from(ErrorKind::InvalidInput))?,
                )
            };
            if self.running(sid)?.is_some() {
                return Err(ErrorKind::WouldBlock.into());
            }
            ponytail::set(&mut self.sessions.resume(sid)?, mode)?;
            mode
        } else {
            ponytail::load(&self.sessions.snapshot(sid)?)?
        };
        Ok(json!({"mode":mode.map_or("", |mode| mode.as_str())}))
    }

    fn check_goal_plan(&self, sid: &str, session: &gcode_sessions::Session) -> Result<()> {
        let active = lock(&self.active)?.get(sid).map(|run| run.exploring);
        check_goal_mode(match active {
            Some(exploring) => exploring,
            None => {
                gcode_coding_agent::Run::restore_progress(session)?.mode()
                    == gcode_progress::PlanMode::Explore
            }
        })
    }

    fn read_goal(&self, sid: &str) -> Result<Option<Goal>> {
        let session = self.sessions.snapshot(sid)?;
        let mut current = goal::load(&session)?;
        if let Some(g) = current.as_mut() {
            let active = lock(&self.active)?;
            g.reconcile_execution(active.get(sid).and_then(|run| run.goal_boot.as_deref()));
        }
        Ok(current)
    }

    async fn goal_command(
        self: &Arc<Self>,
        sid: &str,
        body: &Value,
        emit: impl Fn(String, Event) + Send + Sync + 'static,
    ) -> Result<Value> {
        let expected = expected_run(body)?;
        if expected.is_some()
            && (body.get("edit").is_some()
                || matches!(
                    body["text"].as_str().map(str::trim),
                    Some("" | "pause" | "clear")
                ))
        {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "cannot queue goal controls",
            ));
        }
        if let Some(change) = body.get("edit") {
            let edit: goal::Edit = serde_json::from_value(change.clone())?;
            if let Some(control) = self.running(sid)? {
                control.edit_goal(edit).await?;
            } else {
                let mut session = self.sessions.resume(sid)?;
                let mut current =
                    goal::load(&session)?.ok_or_else(|| Error::other("missing goal"))?;
                current.reconcile_execution(None);
                edit.apply(&mut current, &mut session, &mut |event| {
                    emit(sid.into(), event)
                })?;
            }
            return Ok(Value::Null);
        }
        let text = body["text"]
            .as_str()
            .ok_or_else(|| Error::other("missing goal objective"))?;
        let running = lock(&self.active)?.get(sid).map(|run| run.run_id.clone());
        if expected.is_some() && expected != running.as_deref() {
            return Err(Error::new(ErrorKind::WouldBlock, "queued turn changed"));
        }
        let current = self.read_goal(sid)?;
        let goal = match text.trim() {
            "" => return Ok(Value::Null),
            "pause" | "clear" => {
                if current.as_ref().is_some_and(|g| g.status == Status::Active) {
                    let run_id = running.as_deref().ok_or(ErrorKind::WouldBlock)?;
                    if self.interrupt_prompt(sid, run_id, None).await?["interrupted"] != true {
                        return Err(ErrorKind::WouldBlock.into());
                    }
                }
                if text.trim() == "clear" {
                    let mut session = self.sessions.resume(sid)?;
                    goal::save(&mut session, None, &mut |event| emit(sid.into(), event))?;
                }
                return Ok(Value::Null);
            }
            "resume" => {
                let Some(mut g) = current else {
                    self.check_goal_plan(sid, &self.sessions.snapshot(sid)?)?;
                    return Err(Error::other("missing goal"));
                };
                g.resume()?;
                g
            }
            _ => Goal::new(text)?,
        };
        let mut payload = body.clone();
        if payload.get("id").is_none() {
            payload["id"] = json!(gcode_sessions::new_message_id()?);
        }
        payload["draftText"] = json!(format!("/goal {text}"));
        payload["text"] = json!(goal.objective);
        self.admit(Source::Coding, sid, &payload, Some(goal), emit)
            .await?;
        Ok(Value::Null)
    }

    fn edit_inbox(&self, sid: &str, action: &str, method: &str, body: &Value) -> Result<Value> {
        let active = lock(&self.active)?;
        let run = active.get(sid).filter(|r| r.control.initial_id.is_some());
        if method == "GET" {
            let mut entries = lock(&self.drafts)?
                .get(sid)
                .map(|d| d.entries())
                .unwrap_or_default();
            if let Some(run) = run {
                let queue = lock(&run.control.inbox)?;
                entries.extend(queue.pending.pending().map(|(mode, item)| {
                    if item.input.is_none() {
                        return super::compact::receipt(sid, &item.id, *mode);
                    }
                    receipt(sid, &item.id, *mode, &item.payload)
                }));
            }
            return Ok(Value::Array(entries));
        }
        if action == "inbox" {
            let expected: Vec<String> = serde_json::from_value(body["expectedIDs"].clone())
                .map_err(|_| Error::from(ErrorKind::InvalidInput))?;
            let active_id = body["activeID"].as_str().ok_or(ErrorKind::InvalidInput)?;
            let over = body["overID"].as_str().ok_or(ErrorKind::InvalidInput)?;
            let stale = || Error::new(ErrorKind::WouldBlock, "queue changed");
            let run = run.ok_or_else(stale)?;
            let mut queue = lock(&run.control.inbox)?;
            if run.control.stopped()
                || !queue.accepting
                || queue.compacting
                || queue
                    .pending
                    .pending()
                    .any(|(_, item)| item.input.is_none())
                || !queue
                    .pending
                    .move_follow_up(&expected, active_id, over, |item| &item.id)
            {
                return Err(stale());
            }
            return Ok(json!(true));
        }
        let id = &action["inbox/".len()..];
        if method == "DELETE" {
            if let Some(drafts) = lock(&self.drafts)?.get_mut(sid) {
                if drafts.discard(id)? {
                    return Ok(json!(true));
                }
            }
        }
        if let Some(run) = run {
            let mut queue = lock(&run.control.inbox)?;
            if method == "PATCH" {
                if let Some(input) = queue
                    .pending
                    .pending()
                    .find(|(_, item)| item.id == id)
                    .and_then(|(_, item)| item.input.as_ref())
                {
                    gcode_coding_agent::validate_images(input, queue.current_images)?;
                }
            }
            return edit(sid, &mut queue.pending, action, method, body);
        }
        Err(Error::new(ErrorKind::NotFound, "prompt unavailable"))
    }

    pub(super) async fn selected_model(
        &self,
        selected: &str,
        reason: &'static str,
    ) -> Result<Selection> {
        let invalid = || Error::new(ErrorKind::InvalidInput, reason);
        let (provider, model) = selected.split_once('/').ok_or_else(invalid)?;
        let (model, effort) = match model.rsplit_once('#') {
            Some((model, level)) => (model, Some(level)),
            None => (model, None),
        };
        let settings = self.models.read().await;
        let (_, config) = settings.resolve(provider, model).map_err(|_| invalid())?;
        if effort.is_some_and(|level| !config.metadata.reasoning_levels.iter().any(|v| v == level))
        {
            return Err(invalid());
        }
        Ok((
            provider.to_owned(),
            model.to_owned(),
            effort.map(str::to_owned),
        ))
    }

    pub(super) async fn admit(
        self: &Arc<Self>,
        source: Source<'_>,
        sid: &str,
        body: &Value,
        goal: Option<Goal>,
        emit: impl Fn(String, Event) + Send + Sync + 'static,
    ) -> Result<Value> {
        let id = body["id"]
            .as_str()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 256
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
            .ok_or_else(|| Error::other("invalid prompt ID"))?;
        let mode = match body.get("delivery") {
            None => self.default_delivery()?,
            Some(v) if v == "steer" => Delivery::Steer,
            Some(v) if v == "queue" => Delivery::FollowUp,
            _ => return Err(Error::other("invalid delivery")),
        };
        let (repository, coding, schedule_task) = match source {
            Source::Coding => (&self.sessions, true, None),
            Source::Assistant(repository, schedule) => (repository, false, Some(schedule)),
        };
        // Lease closes the old inbox before another run can register for this session.
        let required = if let Some(expected) = expected_run(body)? {
            let active = lock(&self.active)?;
            let run = active
                .get(sid)
                .filter(|run| run.run_id == expected)
                .ok_or_else(|| Error::new(ErrorKind::WouldBlock, "queued turn changed"))?;
            Some(run.control.clone())
        } else {
            None
        };
        let plan = body["text"]
            .as_str()
            .map(str::trim)
            .filter(|_| goal.is_none() && coding)
            .and_then(|text| text.strip_prefix("/plan"))
            .filter(|s| s.is_empty() || s.starts_with(char::is_whitespace))
            .map(|s| s.trim().to_owned());
        let resource = body.get("skills").is_some()
            || body
                .get("agents")
                .is_some_and(|v| v.as_array().is_none_or(|items| !items.is_empty()))
            || body["text"].as_str().is_some_and(|s| {
                s.starts_with("[command:") || (s.starts_with('/') && !s.starts_with("/plan"))
            });
        let (message, selected, source) = if resource
            || body
                .get("files")
                .and_then(Value::as_array)
                .is_some_and(|v| !v.is_empty())
        {
            let mut owned = body.clone();
            let app = self.clone();
            let cwd = if resource {
                Some(repository.snapshot(sid)?.project_root()?)
            } else {
                None
            };
            tokio::task::spawn_blocking(move || {
                if let Some(dir) = cwd {
                    let expanded = app.expand_prompt(
                        &dir,
                        &owned,
                        owned["text"].as_str().unwrap_or_default(),
                    )?;
                    owned["text"] = Value::String(expanded.text);
                    return input(&owned).map(|message| (message, expanded.model, expanded.source));
                }
                input(&owned).map(|message| (message, None, None))
            })
            .await??
        } else {
            (input(body)?, None, None)
        };
        let mut payload = body.clone();
        if let Some(obj) = payload.as_object_mut() {
            obj.remove("id");
            obj.remove("delivery");
            obj.remove("requireRunning");
            obj.remove("expectedRunID");
            if coding {
                obj.remove("contactParts");
            }
        }
        let result = receipt(sid, id, mode, &payload);
        let control = match required {
            Some(pinned) => Some(pinned),
            None => self.running(sid)?,
        };
        if let Some(control) = control {
            if control.is_child() {
                return Err(Error::new(
                    ErrorKind::WouldBlock,
                    "child session is running",
                ));
            }
            if goal.is_some() {
                check_goal_mode(
                    lock(&self.active)?
                        .get(sid)
                        .is_some_and(|run| run.exploring),
                )?;
            }
            if plan.is_some() || selected.is_some() {
                return Err(Error::new(
                    ErrorKind::WouldBlock,
                    "finish the current turn before switching mode or model",
                ));
            }
            let mut queue = lock(&control.inbox)?;
            if control.stopped() || !queue.accepting {
                return Err(Error::new(ErrorKind::WouldBlock, "session busy"));
            }
            let accepts_images = match mode {
                Delivery::Steer => queue.current_images,
                Delivery::FollowUp => queue.follow_up_images,
            };
            gcode_coding_agent::validate_images(&message, accepts_images)?;
            self.check_retired(sid, id)?;
            if queue.seen.insert(id.to_owned()) {
                queue.pending.enqueue(
                    Pending {
                        goal,
                        id: id.into(),
                        payload,
                        input: Some(message),
                        source,
                    },
                    Some(mode),
                );
                drop(queue);
                control.inbox_changed();
                emit(sid.into(), Event::InboxChanged);
            } else if let Some((current, item)) =
                queue.pending.pending().find(|(_, item)| item.id == id)
            {
                if item.input.is_none() {
                    return Err(Error::other("message ID conflict"));
                }
                return Ok(receipt(sid, id, *current, &item.payload));
            }
            return Ok(result);
        }
        let mut session = repository.resume(sid)?;
        self.check_retired(sid, id)?;
        if let Some(entry) = session.entries().iter().find(|entry| entry.id == id) {
            if matches!(&entry.body,Body::Message{message} if message["role"]=="user") {
                return Ok(result);
            }
            return Err(Error::other("message ID conflict"));
        }
        session.require_committed_history()?;
        if matches!(plan.as_deref(), Some("cancel" | "取消")) {
            if !session.entries().iter().any(|entry| matches!(&entry.body,
                Body::Custom { custom_type, data } if custom_type == "gcode.progress" && data["cancelledBy"] == id
            )) {
                let mut progress = gcode_coding_agent::Run::restore_progress(&session)?;
                progress.leave_plan();
                let mut data = serde_json::to_value(progress)?;
                data["cancelledBy"] = id.into();
                session.append(Body::Custom { custom_type: "gcode.progress".into(), data })?;
            }
            drop(session);
            emit(sid.into(), Event::Delivered(id.into()));
            emit(
                sid.into(),
                Event::Finished {
                    error: None,
                    cancelled: false,
                },
            );
            return Ok(result);
        }
        if goal.is_some() {
            self.check_goal_plan(sid, &session)?;
        }
        let session_selection = if !coding {
            match self.contacts.organizer_model(&session)? {
                Some(model) => model,
                None => self.session_model(&session).await?,
            }
        } else {
            self.session_model(&session).await?
        };
        let target = match selected.filter(|_| coding) {
            Some(model) => self.selected_model(&model, "invalid command model").await?,
            None => session_selection.clone(),
        };
        let follow_up = (target != session_selection).then(|| session_selection.clone());
        let (connection, model, effort) = target;
        let submission = Submission {
            session,
            connection,
            model,
            effort,
            input: message,
            delivery: Delivery::Steer,
        };
        let app = self.clone();
        let sid = sid.to_owned();
        let id = id.to_owned();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut ready = Some(tx);
            let outcome = app
                .execute(
                    submission,
                    Some(Admission {
                        session_selection,
                        follow_up,
                        plan,
                        id,
                        goal,
                        parts: payload.get("contactParts").cloned(),
                        schedule_task,
                        source,
                    }),
                    |event| {
                        if matches!(event, Event::Delivered(_)) {
                            if let Some(tx) = ready.take() {
                                let _ = tx.send(Ok(()));
                            }
                        }
                        emit(sid.clone(), event);
                    },
                )
                .await;
            let cancelled = outcome
                .as_ref()
                .is_err_and(|e| e.kind() == ErrorKind::Interrupted);
            let error = outcome.err();
            if let Some(tx) = ready {
                let _ = tx.send(Err(
                    error.unwrap_or_else(|| Error::other("prompt admission failed"))
                ));
            } else {
                emit(
                    sid,
                    Event::Finished {
                        error: error.filter(|_| !cancelled).map(|e| e.to_string()),
                        cancelled,
                    },
                );
            }
        });
        rx.await.map_err(Error::other)??;
        Ok(result)
    }
}
