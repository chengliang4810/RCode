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

type Selection = (String, String, Option<String>);

pub(super) enum Source<'a> {
    Coding,
    Assistant(&'a gcode_sessions::Repository),
}

pub(super) struct Admission {
    pub session_selection: Selection,
    pub follow_up: Option<Selection>,
    pub role: Option<super::roles::Role>,
    pub plan: Option<String>,
    pub id: String,
    pub goal: Option<Goal>,
    pub parts: Option<Value>,
}

fn receipt(sid: &str, id: &str, mode: Delivery, payload: &Value) -> Value {
    let delivery = match mode {
        Delivery::Steer => "steer",
        Delivery::FollowUp => "queue",
    };
    json!({"id":id,"sessionID":sid,"type":"user","delivery":delivery,"payload":payload})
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
    if action == "inbox" {
        return Ok(Value::Array(
            inbox
                .pending()
                .map(|(mode, item)| {
                    if item.input.is_none() {
                        return super::compact::receipt(sid, &item.id, *mode);
                    }
                    receipt(sid, &item.id, *mode, &item.payload)
                })
                .collect(),
        ));
    }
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

    fn validate_session_agent(&self, sid: &str, query: &str, body: &Value) -> Result<()> {
        let name = body["agent"]
            .as_str()
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "invalid agent name"))?;
        let directory = if sid.is_empty() {
            let params: std::collections::HashMap<_, _> =
                url::form_urlencoded::parse(query.as_bytes()).collect();
            body["location"]["directory"]
                .as_str()
                .or_else(|| {
                    ["directory", "location[directory]"]
                        .into_iter()
                        .find_map(|key| {
                            params
                                .get(key)
                                .map(|value| value.as_ref())
                                .filter(|value| !value.is_empty())
                        })
                })
                .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "missing directory"))?
                .into()
        } else {
            if self.running(sid)?.is_some() {
                return Err(Error::new(
                    ErrorKind::WouldBlock,
                    "finish the current turn before switching agents",
                ));
            }
            self.sessions.snapshot(sid)?.header().cwd.clone()
        };
        self.resolve_role(&directory, name.trim()).map(|_| ())
    }

    pub async fn prompt(
        self: &Arc<Self>,
        method: &str,
        path: &str,
        body: &Value,
        emit: impl Fn(String, Event) + Send + Sync + 'static,
    ) -> Option<Result<Value>> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        if method == "POST" && !body["agent"].is_null() {
            let route = path.strip_prefix("/api").unwrap_or(path);
            if let Some(tail) = route
                .strip_prefix("/session")
                .or_else(|| route.strip_prefix("/gcode/sessions"))
            {
                let tail = tail.trim_matches('/');
                let sid = if tail.is_empty() {
                    Some("")
                } else {
                    tail.strip_suffix("/agent")
                };
                if let Some(sid) = sid {
                    let app = self.clone();
                    let (sid, query, body) = (sid.to_owned(), query.to_owned(), body.clone());
                    return tokio::task::spawn_blocking(move || {
                        app.validate_session_agent(&sid, &query, &body)
                    })
                    .await
                    .map_err(Error::other)
                    .and_then(|result| result)
                    .err()
                    .map(Err);
                }
            }
        }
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
                        .map(|(id, run_id)| (id.clone(), json!({"type":"running","runID":run_id})))
                        .collect(),
                )
            }));
        }
        let (sid, action) = tail.split_once('/')?;
        match (method, action) {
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
                payload["text"] = if name == "plan" || name.starts_with("skill:") {
                    json!(format!("/{name} {args}"))
                } else {
                    json!(format!("[command:{name}] {args}"))
                };
                Some(self.admit(Source::Coding, sid, &payload, None, emit).await)
            }
            ("POST", "interrupt") => Some(match body["runID"].as_str().filter(|v| !v.is_empty()) {
                Some(run_id) => self.interrupt_prompt(sid, run_id).await,
                None => Err(Error::new(ErrorKind::InvalidInput, "missing run ID")),
            }),
            ("GET", "inbox") => Some(self.edit_inbox(sid, action, method, body)),
            ("PATCH" | "DELETE", a) if a.starts_with("inbox/") => {
                let result = self.edit_inbox(sid, action, method, body);
                if result.is_ok() && method == "DELETE" {
                    emit(sid.into(), Event::Cancelled(a[6..].into()));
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
        let current = self.read_goal(sid)?;
        let goal = match text.trim() {
            "" => return Ok(Value::Null),
            "pause" | "clear" => {
                if current.as_ref().is_some_and(|g| g.status == Status::Active) {
                    let run_id = running.as_deref().ok_or(ErrorKind::WouldBlock)?;
                    if self.interrupt_prompt(sid, run_id).await?["interrupted"] != true {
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
                let mut g = current.ok_or_else(|| Error::other("missing goal"))?;
                g.resume()?;
                g
            }
            _ => Goal::new(text)?,
        };
        let mut payload = body.clone();
        if payload.get("id").is_none() {
            payload["id"] = json!(gcode_sessions::new_message_id()?);
        }
        payload["text"] = json!(goal.objective);
        self.admit(Source::Coding, sid, &payload, Some(goal), emit)
            .await?;
        Ok(Value::Null)
    }

    async fn interrupt_prompt(&self, sid: &str, run_id: &str) -> Result<Value> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let control = {
            let mut active = lock(&self.active)?;
            if let Some(run) = active.get_mut(sid).filter(|r| r.run_id == run_id) {
                run.stopped.push(tx);
                run.control.clone()
            } else if let Some(child) = active
                .values_mut()
                .find_map(|run| run.children.get_mut(sid))
                .filter(|r| r.run_id == run_id)
            {
                child.stopped.push(tx);
                child.control.clone()
            } else {
                return Ok(json!({"interrupted":false}));
            }
        };
        control.stop();
        rx.await.map_err(Error::other)?;
        Ok(json!({"interrupted":true}))
    }

    fn edit_inbox(&self, sid: &str, action: &str, method: &str, body: &Value) -> Result<Value> {
        let active = lock(&self.active)?;
        if let Some(run) = active.get(sid).filter(|r| r.control.initial_id.is_some()) {
            let mut queue = lock(&run.control.inbox)?;
            if method == "PATCH" {
                let id = &action["inbox/".len()..];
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
        let mut drafts = lock(&self.drafts)?;
        match drafts.get_mut(sid) {
            Some(inbox) => edit(sid, inbox, action, method, body),
            None if method == "GET" => Ok(json!([])),
            None => Err(Error::new(ErrorKind::NotFound, "prompt unavailable")),
        }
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
        let (repository, coding) = match source {
            Source::Coding => (&self.sessions, true),
            Source::Assistant(repository) => (repository, false),
        };
        let plan = body["text"]
            .as_str()
            .map(str::trim)
            .filter(|_| goal.is_none() && coding)
            .and_then(|text| text.strip_prefix("/plan"))
            .filter(|s| s.is_empty() || s.starts_with(char::is_whitespace))
            .map(|s| s.trim().to_owned());
        let resource = body.get("skills").is_some()
            || body["text"].as_str().is_some_and(|s| {
                s.starts_with("[command:") || (s.starts_with('/') && !s.starts_with("/plan"))
            });
        let (message, selected, agent) = if resource
            || body
                .get("files")
                .and_then(Value::as_array)
                .is_some_and(|v| !v.is_empty())
        {
            let mut owned = body.clone();
            let app = self.clone();
            let cwd = if resource {
                Some(repository.snapshot(sid)?.header().cwd.clone())
            } else {
                None
            };
            tokio::task::spawn_blocking(move || {
                if let Some(dir) = cwd {
                    let (text, model, agent) = app.expand_resources_with_selection(
                        &dir,
                        &owned,
                        owned["text"].as_str().unwrap_or_default(),
                    )?;
                    owned["text"] = json!(text);
                    return input(&owned).map(|message| (message, model, agent));
                }
                input(&owned).map(|message| (message, None, None))
            })
            .await??
        } else {
            (input(body)?, None, None)
        };
        let requested = match &body["agent"] {
            Value::Null => None,
            Value::String(name) if name.is_empty() || !name.trim().is_empty() => Some(name.trim()),
            _ => return Err(Error::new(ErrorKind::InvalidInput, "invalid agent name")),
        };
        let requested = agent.as_deref().or(requested).filter(|_| coding);
        let mut payload = body.clone();
        if let Some(obj) = payload.as_object_mut() {
            obj.remove("id");
            obj.remove("delivery");
            if coding {
                obj.remove("contactParts");
            }
        }
        let result = receipt(sid, id, mode, &payload);
        if let Some(control) = self.running(sid)? {
            if control.is_child() {
                return Err(Error::new(
                    ErrorKind::WouldBlock,
                    "child session is running",
                ));
            }
            if requested.is_some_and(|name| name != control.agent) {
                return Err(Error::new(
                    ErrorKind::WouldBlock,
                    "finish the current turn before switching agents",
                ));
            }
            if plan.is_some() || selected.is_some() {
                return Err(Error::new(
                    ErrorKind::WouldBlock,
                    "finish the current turn before switching mode or model",
                ));
            }
            let mut queue = lock(&control.inbox)?;
            if control.stopped() || !queue.accepting {
                return Err(Error::other("session busy"));
            }
            let accepts_images = match mode {
                Delivery::Steer => queue.current_images,
                Delivery::FollowUp => queue.follow_up_images,
            };
            gcode_coding_agent::validate_images(&message, accepts_images)?;
            if queue.seen.insert(id.to_owned()) {
                queue.pending.enqueue(
                    Pending {
                        goal,
                        id: id.into(),
                        payload,
                        input: Some(message),
                    },
                    Some(mode),
                );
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
        if let Some(entry) = session.entries().iter().find(|entry| entry.id == id) {
            if matches!(&entry.body,Body::Message{message} if message["role"]=="user") {
                return Ok(result);
            }
            return Err(Error::other("message ID conflict"));
        }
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
        let role = if coding {
            let directory = session.header().cwd.clone();
            let name = requested
                .unwrap_or_else(|| session.selected_agent())
                .to_owned();
            let app = self.clone();
            let from_template = agent.is_some();
            let role = tokio::task::spawn_blocking(move || {
                app.resolve_prompt_role(&directory, &name, from_template)
            })
            .await?
            .map_err(|error| {
                if agent.is_some() && error.kind() == ErrorKind::NotFound {
                    Error::new(ErrorKind::InvalidInput, "unknown command agent")
                } else {
                    error
                }
            })?;
            Some(role)
        } else {
            None
        };
        let session_selection = self.session_model(&session).await?;
        let persistent = match role.as_ref().and_then(|r| r.model.as_deref()) {
            Some(model) => self.selected_model(model, "invalid agent model").await?,
            None => session_selection.clone(),
        };
        let target = match selected.filter(|_| coding) {
            Some(model) => self.selected_model(&model, "invalid command model").await?,
            None => persistent.clone(),
        };
        let follow_up = (target != persistent).then_some(persistent);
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
                        role,
                        plan,
                        id,
                        goal,
                        parts: payload.get("contactParts").cloned(),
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
