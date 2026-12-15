use super::{lock, Application};
use gcode_coding_agent::Event;
use gcode_sessions::{new_message_id, Body, Repository, Session};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{Error, ErrorKind, Result},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

mod group;
mod reports;

const BUILTIN_ID: &str = "builtin_assistant";
const BUILTIN_PROMPT: &str = "你是我的日常助理，帮助我解答问题、整理资料、撰写内容和安排任务。用我提问的语言回答，先说结论，再给出必要的依据和可执行的步骤。信息不足时说明假设，只有关键条件不明确时才提问。区分事实与推测，不编造资料或执行结果。涉及删除数据、对外发送消息或付费等操作时，先向我确认。";

fn new_contact(id: &str, now: u64) -> Value {
    json!({"id":id,"revision":1,"enabled":true,"createdAt":now,"updatedAt":now,
        "tombstoneAt":null,"variant":null,"agent":null,"workspacePath":null,
        "mode":"continuous","avatarSeed":id,"defaultPrompt":"","historySessionIDs":[],
        "historySessionCount":0,"assignedSessionIDs":[],"working":false})
}

fn timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| Error::other(format!("missing assistant {key}")))
}
fn missing() -> Error {
    Error::new(ErrorKind::NotFound, "assistant not found")
}
fn bots(v: &Value) -> Result<&Vec<Value>> {
    v["assistants"]
        .as_array()
        .ok_or_else(|| Error::other("invalid assistants registry"))
}

pub(super) struct Contacts {
    sessions: Repository,
    path: PathBuf,
    data: Mutex<Value>,
    writes: tokio::sync::Mutex<()>,
}

pub(super) fn identity(session: &Session) -> Option<&Value> {
    session
        .branch()
        .into_iter()
        .rev()
        .find_map(|entry| match &entry.body {
            Body::Custom { custom_type, data } if custom_type == "gcode.assistant" => Some(data),
            _ => None,
        })
}
pub(super) fn instructions(session: &Session) -> Option<&str> {
    identity(session)?["defaultPrompt"].as_str()
}
impl Contacts {
    pub(super) fn charges(&self) -> Result<Vec<gcode_sessions::usage::Ledger>> {
        self.sessions.charges()
    }

    pub(super) fn open(parent: &mut Repository) -> Result<Self> {
        let sessions = parent.namespace("assistants")?;
        let root = sessions.config_dir();
        let path = root.join("contacts.json");
        let data = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                json!({"revision":0,"enabled":true,"assistants":[]})
            }
            Err(e) => return Err(e),
        };
        bots(&data)?;
        Ok(Self {
            sessions,
            path,
            data: Mutex::new(data),
            writes: Default::default(),
        })
    }
    fn change(
        &self,
        edit: impl FnOnce(&mut Vec<Value>, u64) -> Result<Value>,
    ) -> Result<(Value, u64)> {
        let mut guard = lock(&self.data)?;
        let mut next = guard.clone();
        let revision = next["revision"]
            .as_u64()
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| Error::other("invalid contacts revision"))?;
        let result = edit(
            next["assistants"].as_array_mut().ok_or_else(missing)?,
            revision,
        )?;
        next["revision"] = json!(revision);
        let temp = self.path.with_extension(new_message_id()?);
        let mut file = File::create_new(&temp)?;
        let saved = (|| -> Result<()> {
            serde_json::to_writer(&mut file, &next)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &self.path)
        })();
        if let Err(error) = saved {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        *guard = next;
        Ok((result, revision))
    }
    pub(super) fn bot(&self, id: &str) -> Result<Value> {
        let guard = lock(&self.data)?;
        bots(&guard)?
            .iter()
            .find(|b| b["id"] == id)
            .cloned()
            .ok_or_else(missing)
    }
    fn bind(&self, bot: &mut Value, reset: bool) -> Result<()> {
        let id = field(bot, "id")?;
        let managed = bot["managedWorkspacePath"]
            .as_str()
            .map(PathBuf::from)
            .filter(|previous| {
                self.sessions
                    .data_roots()
                    .iter()
                    .any(|root| root.join("workspaces").join(id) == *previous)
            })
            .unwrap_or_else(|| self.sessions.data_dir().join("workspaces").join(id));
        let path = match bot["workspacePath"].as_str() {
            Some(s) if !s.is_empty() => PathBuf::from(s),
            _ => {
                fs::create_dir_all(&managed)?;
                managed.clone()
            }
        };
        if !path.is_absolute() || !path.is_dir() {
            return Err(Error::other("invalid assistant workspace"));
        }
        let mut session = if reset || bot["sessionID"].is_null() {
            self.sessions.create(&path)?
        } else {
            self.sessions.resume(field(bot, "sessionID")?)?
        };
        if id != BUILTIN_ID || bot["modelID"] != "" {
            session.append(Body::ModelChange {
                provider: field(bot, "providerID")?.into(),
                model_id: field(bot, "modelID")?.into(),
            })?;
        }
        session.append(Body::ThinkingLevelChange {
            thinking_level: bot["variant"].as_str().unwrap_or("off").into(),
        })?;
        session.append(Body::Custom {
            custom_type: "gcode.assistant".into(),
            data: json!({"id":id,"defaultPrompt":bot["defaultPrompt"]}),
        })?;
        bot["sessionID"] = json!(session.header().id);
        bot["managedWorkspacePath"] = json!(managed);
        bot["effectiveWorkspacePath"] = json!(path);
        if reset {
            bot["sessionGeneration"] =
                json!(bot["sessionGeneration"].as_u64().unwrap_or_default() + 1);
            bot["pendingReports"] = Value::Null;
            bot["readWatermark"] = Value::Null;
            bot["readTip"] = Value::Null;
            bot["latestMessagePreview"] = Value::Null;
            bot["unreadCount"] = json!(0);
        }
        Ok(())
    }
}
fn copy_fields(bot: &mut Value, body: &Value) -> Result<()> {
    for key in [
        "name",
        "defaultPrompt",
        "workspacePath",
        "avatarSeed",
        "providerID",
        "modelID",
        "variant",
        "pinnedAt",
        "enabled",
    ] {
        let Some(value) = body.get(key) else { continue };
        let valid = match key {
            "enabled" => value.is_boolean(),
            "pinnedAt" => value.is_null() || value.is_u64(),
            "workspacePath" | "variant" => value.is_null() || value.is_string(),
            _ => value.is_string(),
        };
        if !valid {
            return Err(Error::other(format!("invalid assistant {key}")));
        }
        bot[key] = value.clone();
    }
    field(bot, "name")?;
    Ok(())
}

impl Contacts {
    fn preview(
        history: &mut gcode_sessions::ContactHistory<'_, '_, '_>,
        index: usize,
    ) -> Result<Value> {
        let message = history.message(index)?;
        let row = &history.rows()[index];
        let parts = message
            .get("contactParts")
            .unwrap_or(&message["content"])
            .as_array()
            .ok_or_else(missing)?;
        let text: String = parts
            .iter()
            .filter(|p| p["type"] == "text")
            .filter_map(|p| p["text"].as_str())
            .flat_map(str::chars)
            .take(160)
            .collect();
        let fallback = parts.iter().find_map(|p| match p["type"].as_str() {
            Some("image") => Some("image"),
            Some("file") if p["mime"].as_str().is_some_and(|s| s.starts_with("image/")) => {
                Some("image")
            }
            Some("file") => Some("file"),
            _ => None,
        });
        Ok(json!({
            "messageID":row.id(), "ordinal":row.ordinal, "role":message["role"],
            "createdAt":message["timestamp"], "text":text, "fallbackKind":fallback
        }))
    }

    fn row(
        bot: &Value,
        history: &mut gcode_sessions::ContactHistory<'_, '_, '_>,
        index: usize,
    ) -> Result<Value> {
        let mut message = history.message(index)?;
        let row = &history.rows()[index];
        let mut parts = vec![];
        let mut text = String::new();
        let key = if message.get("contactParts").is_some() {
            "contactParts"
        } else {
            "content"
        };
        let Value::Array(content) = message[key].take() else {
            return Err(missing());
        };
        for part in content {
            match part["type"].as_str() {
                Some("text") => {
                    text.push_str(part["text"].as_str().unwrap_or_default());
                    parts.push(part);
                }
                Some("card") if message["role"] == "assistant" => parts.push(part),
                Some("file") => parts.push(part),
                Some("image") => {
                    let mime = part["mimeType"].as_str().unwrap_or_default();
                    let data = part["data"].as_str().unwrap_or_default();
                    parts.push(json!({"type":"file","mime":mime,"url":format!("data:{mime};base64,{data}")}));
                }
                _ => {}
            }
        }
        let mut result = json!({
            "assistantID":bot["id"], "messageID":row.id(), "role":message["role"],
            "turnID":if row.turn_id.is_empty(){row.id()}else{row.turn_id}, "bubbleIndex":0, "ordinal":row.ordinal,
            "status":"complete", "createdAt":message["timestamp"]
        });
        if message["role"] == "assistant" && bot["memberIDs"].is_array() {
            if let Some(author) = parts
                .first_mut()
                .and_then(Value::as_object_mut)
                .and_then(|p| p.remove("botAuthor"))
            {
                result["role"] = json!("peer");
                result["fromAssistantID"] = author["id"].clone();
                result["fromAssistantName"] = author["name"].clone();
            }
        }
        if row.id().starts_with("report_") && message["role"] == "assistant" {
            result["turnID"] = json!(format!("scheduled_{}_{}", field(bot, "id")?, row.id()));
        }
        result["parts"] = Value::Array(parts);
        result["text"] = Value::String(text);
        Ok(result)
    }
    fn page(&self, id: &str, q: &str) -> Result<Value> {
        let mut limit = 30;
        let mut before = None;
        let mut lookup = None;
        for (key, value) in url::form_urlencoded::parse(q.as_bytes()) {
            match key.as_ref() {
                "messageID" => lookup = Some(value.into_owned()),
                "before" => before = Some(value.parse::<u64>().map_err(Error::other)?),
                "limit" => limit = value.parse::<usize>().map_err(Error::other)?.clamp(1, 100),
                _ => {}
            }
        }
        let (bot, revision) = {
            let guard = lock(&self.data)?;
            let bot = bots(&guard)?
                .iter()
                .find(|b| b["id"] == id)
                .ok_or_else(missing)?;
            (bot.clone(), guard["revision"].clone())
        };
        self.sessions
            .contact_history(field(&bot, "sessionID")?, |history| {
                let rows = history.rows();
                let end = before.map_or(rows.len(), |at| rows.partition_point(|r| r.ordinal < at));
                let (range, cursor) = if let Some(id) = &lookup {
                    let index = rows[..end].iter().position(|r| r.id() == id);
                    (index.map_or(0..0, |i| i..i + 1), None)
                } else {
                    let start = end.saturating_sub(limit);
                    (
                        start..end,
                        (start > 0).then(|| rows[start].ordinal.to_string()),
                    )
                };
                let messages = range
                    .map(|i| Self::row(&bot, history, i))
                    .collect::<Result<Vec<_>>>()?;
                let mut page = json!({
                    "generation":bot["sessionGeneration"], "revision":revision,
                    "nextCursor":cursor, "complete":cursor.is_none()
                });
                page["messages"] = Value::Array(messages);
                Ok(page)
            })
    }

    fn update_tip(
        &self,
        bot: &mut Value,
        position: Option<&Value>,
        revision: u64,
    ) -> Result<Value> {
        let generation = &bot["sessionGeneration"];
        let ordinal = bot["readWatermark"]["ordinal"].as_u64().unwrap_or_default();
        let requested = position
            .and_then(|p| p["ordinal"].as_u64())
            .unwrap_or_default();
        let (last, unread) =
            self.sessions
                .contact_history(field(bot, "sessionID")?, |history| {
                    let rows = history.rows();
                    let index = rows
                        .len()
                        .checked_sub(1)
                        .ok_or_else(|| Error::other("empty assistant conversation"))?;
                    if let Some(p) = position {
                        let selected = requested
                            .checked_sub(1)
                            .and_then(|n| usize::try_from(n).ok())
                            .and_then(|i| rows.get(i));
                        if &p["generation"] != generation
                            || selected.is_none_or(|r| p["messageID"] != r.id())
                        {
                            return Err(Error::other("stale contact read position"));
                        }
                    }
                    let unread = rows
                        .iter()
                        .rev()
                        .take_while(|r| r.ordinal > ordinal.max(requested))
                        .filter(|r| r.assistant)
                        .count();
                    Ok((Self::preview(history, index)?, unread))
                })?;
        let changed = requested > ordinal;
        if let Some(p) = position.filter(|_| changed) {
            bot["readWatermark"] =
                json!({"generation":generation,"ordinal":requested,"messageID":p["messageID"]});
        }
        bot["readTip"] = json!({"generation":bot["sessionGeneration"],"messageID":last["messageID"],"ordinal":last["ordinal"]});
        bot["unreadCount"] = json!(unread);
        bot["latestMessagePreview"] = last;
        Ok(
            json!({"assistantID":bot["id"],"changed":changed,"unreadCount":bot["unreadCount"],"readWatermark":bot["readWatermark"],"readTip":bot["readTip"],"revision":revision}),
        )
    }
}
impl Application {
    pub async fn assistant(
        self: &Arc<Self>,
        method: &str,
        path: &str,
        body: &Value,
        emit: impl Fn(String, Event) + Send + Sync + 'static,
    ) -> Option<Result<Value>> {
        let (path, q) = path.split_once('?').unwrap_or((path, ""));
        let tail = path
            .strip_prefix("/api")
            .unwrap_or(path)
            .strip_prefix("/gcode/assistants")?;
        if !tail.is_empty() && !tail.starts_with('/') {
            return None;
        }
        let tail = tail.trim_matches('/');
        let (id, action) = tail.split_once('/').unwrap_or((tail, ""));
        if method == "DELETE" && id == BUILTIN_ID {
            return Some(Err(Error::new(
                ErrorKind::PermissionDenied,
                "built-in assistant cannot be deleted",
            )));
        }
        if (method == "GET" && id == "snapshot") || id == BUILTIN_ID {
            if let Err(error) = self.ensure_builtin().await {
                return Some(Err(error));
            }
        }
        match (method, id, action) {
            ("GET", "capability", "") => Some(Ok(json!({"enabled":true,"supported":true}))),
            ("GET", "snapshot", "") => {
                if let Err(error) = self.flush_reports().await {
                    return Some(Err(error));
                }
                Some(self.contact_snapshot())
            }
            ("GET", _, "contact/messages") => Some(self.contacts.page(id, q)),
            ("GET", _, "scheduled-tasks") => Some(self.contact_tasks(id)),
            ("GET", _, "") => Some(self.contacts.bot(id)),
            ("POST", _, "messages") => {
                let _gate = self.contacts.writes.lock().await;
                Some(self.contact_send(id, body, emit).await)
            }
            ("POST", "", "")
            | ("POST", _, "contact/reset" | "contact/read")
            | ("PATCH" | "DELETE", _, "") => {
                let _gate = self.contacts.writes.lock().await;
                let result = self.edit_contact(method, id, action, body);
                Some(result.map(|(value, rev)| {
                    emit(id.to_owned(), Event::AssistantsChanged(rev));
                    value
                }))
            }
            _ => None,
        }
    }
    fn contact_tasks(&self, id: &str) -> Result<Value> {
        self.contacts.bot(id)?;
        let page = self
            .schedule_route("GET", "/api/gcode/scheduled-tasks", &Value::Null)
            .ok_or_else(|| Error::other("schedule unavailable"))??;
        let rows = page["tasks"]
            .as_array()
            .ok_or_else(|| Error::other("missing task list"))?;
        let tasks: Vec<_> = rows.iter()
            .filter(|row| row["task"]["execution"]["assistantID"] == id)
            .map(|row| json!({"assistantID":id,"projectID":row["projectId"],"taskID":row["task"]["id"],"task":row["task"]}))
            .collect();
        Ok(json!({"assistantID":id,"tasks":tasks}))
    }
    pub fn published_reply(&self, id: &str, session: &str, turn: &str) -> Result<bool> {
        let bot = self.contacts.bot(id)?;
        if bot["sessionID"] != session {
            return Ok(false);
        }
        self.contacts.sessions.contact_history(session, |history| {
            Ok(history
                .rows()
                .iter()
                .any(|row| row.turn_id == turn && row.assistant))
        })
    }

    pub fn contact_generation(&self, id: &str) -> Result<u64> {
        self.contacts.bot(id)?["sessionGeneration"]
            .as_u64()
            .ok_or_else(missing)
    }

    async fn ensure_builtin(&self) -> Result<()> {
        let has_model = || -> Result<Option<bool>> {
            Ok(bots(&*lock(&self.contacts.data)?)?
                .iter()
                .find(|b| b["id"] == BUILTIN_ID)
                .map(|b| b["modelID"] != ""))
        };
        if has_model()? == Some(true) {
            return Ok(());
        }
        let _gate = self.contacts.writes.lock().await;
        let current = has_model()?;
        if current == Some(true) {
            return Ok(());
        }
        let settings = self.settings("GET", &Value::Null)?;
        let preferred = settings["defaultModel"].as_str().unwrap_or_default();
        let (key, variant) = preferred.split_once('#').unwrap_or((
            preferred,
            settings["defaultVariant"].as_str().unwrap_or_default(),
        ));
        let selected = {
            let store = self.models.read().await;
            let mut models = store
                .connections()
                .flat_map(|c| c.models.iter().map(move |m| (&c.id, &m.id)));
            let first = models.next();
            let choice = first
                .into_iter()
                .chain(models)
                .find(|(p, m)| Some((p.as_str(), m.as_str())) == key.split_once('/'));
            choice
                .or(first)
                .map(|(p, m)| (p.clone(), m.clone(), choice.is_some()))
        };
        if current.is_some() && selected.is_none() {
            return Ok(());
        }
        self.contacts.change(|list, _| {
            let now = timestamp();
            let bot = match list.iter_mut().find(|b| b["id"] == BUILTIN_ID) {
                Some(bot) => {
                    bot["revision"] = json!(bot["revision"].as_u64().ok_or_else(missing)? + 1);
                    bot["updatedAt"] = json!(now);
                    bot
                }
                None => {
                    let mut bot = new_contact(BUILTIN_ID, now);
                    bot["builtIn"] = json!(true);
                    bot["name"] = json!("我的 Bot");
                    bot["defaultPrompt"] = json!(BUILTIN_PROMPT);
                    bot["providerID"] = json!("");
                    bot["modelID"] = json!("");
                    list.push(bot);
                    list.last_mut().ok_or_else(missing)?
                }
            };
            if let Some((provider, model, preferred)) = selected {
                bot["providerID"] = json!(provider);
                bot["modelID"] = json!(model);
                if preferred && !variant.is_empty() {
                    bot["variant"] = json!(variant);
                }
            }
            self.contacts.bind(bot, bot["sessionID"].is_null())?;
            Ok(Value::Null)
        })?;
        Ok(())
    }

    fn contact_snapshot(&self) -> Result<Value> {
        let mut snapshot = lock(&self.contacts.data)?.clone();
        for bot in snapshot["assistants"].as_array_mut().ok_or_else(missing)? {
            bot.as_object_mut()
                .ok_or_else(missing)?
                .remove("pendingReports");
            let mut turns = vec![];
            if let Some(control) = self.running(field(bot, "sessionID")?)? {
                let q = lock(&control.inbox)?;
                if let Some(id) = q.current.as_ref().or(control.initial_id.as_ref()) {
                    turns.push(json!({"turnID":id,"messageID":id,"status":"running","admittedAt":bot["updatedAt"]}));
                }
                turns.extend(q.pending.pending().map(|(_,p)|json!({"turnID":p.id,"messageID":p.id,"status":"queued","admittedAt":bot["updatedAt"]})));
            }
            bot["working"] = json!(!turns.is_empty());
            bot["activeContactTurn"] = json!(turns.first());
            bot["activeContactTurns"] = Value::Array(turns);
        }
        Ok(snapshot)
    }
    fn edit_contact(
        &self,
        method: &str,
        id: &str,
        action: &str,
        body: &Value,
    ) -> Result<(Value, u64)> {
        self.contacts.change(|list, rev| {
            let now = timestamp();
            if id.is_empty() && method == "POST" {
                let id = new_message_id()?;
                let mut bot = new_contact(&id, now);
                copy_fields(&mut bot, body)?;
                group::configure(&mut bot, body, list, true)?;
                self.contacts.bind(&mut bot, true)?;
                list.push(bot.clone());
                return Ok(bot);
            }
            let index = list.iter().position(|bot| bot["id"] == id).ok_or_else(missing)?;
            if action == "contact/read" {
                return self.contacts.update_tip(&mut list[index], Some(body), rev);
            }
            if self.running(field(&list[index], "sessionID")?)?.is_some() {
                return Err(Error::new(ErrorKind::WouldBlock, "Bot is running"));
            }
            if action == "contact/reset" {
                self.contacts.bind(&mut list[index], true)?;
                return Ok(json!({"assistantID":id,"historyCleared":true,"reset":true,"generation":list[index]["sessionGeneration"]}));
            }
            if body["expectedRevision"] != list[index]["revision"] {
                return Err(Error::other("revision_conflict"));
            }
            if method == "DELETE" {
                if list.iter().any(|row| group::contains(row, id)) {
                    return Err(Error::other("Remove this Bot from its groups before deleting it"));
                }
                list.remove(index);
                return Ok(json!({"assistantID":id,"tombstoneAt":now}));
            }
            let previous = &list[index];
            let mut edited = previous.clone();
            copy_fields(&mut edited, body)?;
            group::configure(&mut edited, body, list, false)?;
            let moved = previous["workspacePath"] != edited["workspacePath"];
            let rebind = moved || ["providerID","modelID","variant","defaultPrompt"].iter().any(|key|edited[key] != previous[key]);
            edited["revision"] = json!(edited["revision"].as_u64().ok_or_else(missing)? + 1);
            edited["updatedAt"] = json!(now);
            list[index] = edited;
            group::validate_membership(list, id)?;
            if rebind {
                self.contacts.bind(&mut list[index], moved)?;
            }
            Ok(list[index].clone())
        })
    }

    async fn contact_send(
        self: &Arc<Self>,
        id: &str,
        body: &Value,
        emit: impl Fn(String, Event) + Send + Sync + 'static,
    ) -> Result<Value> {
        self.drain_reports(id)?;
        let bot = self.contacts.bot(id)?;
        if bot["enabled"] != true {
            return Err(Error::other("assistant disabled"));
        }
        let sid = field(&bot, "sessionID")?;
        let message_id = field(body, "messageID")?;
        let mut chunks = vec![];
        let mut files = vec![];
        let mut parts = vec![];
        for part in body["parts"]
            .as_array()
            .ok_or_else(|| Error::other("missing contact parts"))?
        {
            match part["type"].as_str() {
                Some("text") => {
                    let text = part["text"]
                        .as_str()
                        .ok_or_else(|| Error::other("invalid contact text"))?;
                    chunks.push(text);
                    parts.push(json!({"type":"text","text":text}));
                }
                Some("file") if part.get("attachmentID").is_some() => {
                    let roots = self.sessions.data_roots();
                    let owner = id.to_owned();
                    let generation = self.contact_generation(id)?;
                    if part
                        .get("generation")
                        .is_some_and(|value| value != generation)
                    {
                        return Err(Error::other("stale contact attachment"));
                    }
                    let attachment = field(part, "attachmentID")?.to_owned();
                    let (path, descriptor) = tokio::task::spawn_blocking(move || {
                        crate::transfer::find_contact_attachment(
                            roots.iter().rev().map(PathBuf::as_path),
                            &owner,
                            &attachment,
                            generation,
                        )
                    })
                    .await??;
                    if ["sha256", "size", "mime"]
                        .iter()
                        .any(|key| part[key] != descriptor[key])
                    {
                        return Err(Error::other("contact attachment mismatch"));
                    }
                    let uri = url::Url::from_file_path(path)
                        .map_err(|_| Error::other("invalid contact attachment path"))?;
                    files.push(json!({"uri":uri.as_str(),"name":descriptor["filename"],"mime":descriptor["mime"]}));
                    parts.push(descriptor);
                }
                Some("file") => {
                    let uri = field(part, "url")?;
                    if !uri.starts_with("data:image/") {
                        return Err(Error::other("unsupported inline attachment"));
                    }
                    files.push(json!({"uri":uri,"name":part["filename"]}));
                    parts.push(part.clone());
                }
                _ => return Err(Error::other("unsupported contact part")),
            }
        }
        if bot["memberIDs"].is_array() {
            if self.running(sid)?.is_some() {
                return Err(Error::new(
                    ErrorKind::WouldBlock,
                    "Group discussion in progress",
                ));
            }
            let registry = lock(&self.contacts.data)?;
            group::select(&bot, bots(&registry)?, &chunks.join("\n"))?;
        }
        let mut prompt =
            json!({"id":message_id,"text":chunks.join("\n"),"files":files,"contactParts":parts});
        for key in ["delivery", "requireRunning", "expectedRunID"] {
            if let Some(value) = body.get(key) {
                prompt[key] = value.clone();
            }
        }
        let app = self.clone();
        let assistant = id.to_owned();
        let turn = Mutex::new(None::<String>);
        let owner = Arc::downgrade(self);
        let bot_id = id.to_owned();
        let schedule: gcode_coding_agent::ScheduleTask = Arc::new(move |args| {
            owner
                .upgrade()
                .ok_or_else(missing)?
                .assistant_schedule(&bot_id, args)
        });
        self.admit(
            super::prompt::Source::Assistant(&self.contacts.sessions, schedule),
            sid,
            &prompt,
            None,
            move |session, event| {
                let failed = matches!(&event, Event::Finished { error: Some(_), .. });
                let boundary = match event {
                    Event::ScheduledTasksChanged(_) => return emit(session, event),
                    Event::Delivered(turn_id) => Some(turn_id),
                    Event::Finished { .. } => None,
                    _ => return,
                };
                let Ok(mut current) = turn.lock() else {
                    return;
                };
                let previous = std::mem::replace(&mut *current, boundary.clone());
                drop(current);
                let update = app.contacts.change(|list, rev| {
                    let bot = list
                        .iter_mut()
                        .find(|b| b["id"] == assistant && b["sessionID"] == session)
                        .ok_or_else(missing)?;
                    if failed && bot["memberIDs"].is_array() {
                        let mut conversation = app.contacts.sessions.resume(&session)?;
                        gcode_sessions::history::record(
                            &mut conversation,
                            &gcode_ai::Message::Assistant(gcode_ai::Reply {
                                text: "本轮群聊中断，已保留收到的回复。请检查模型配置后重试。"
                                    .into(),
                                ..Default::default()
                            }),
                        )?;
                    }
                    app.contacts.update_tip(bot, None, rev)
                });
                match update {
                    Ok((_, rev)) => emit(session.clone(), Event::AssistantsChanged(rev)),
                    Err(e) => emit(session.clone(), Event::HookError(e.to_string())),
                }
                if let Some(turn) = previous {
                    emit(
                        session.clone(),
                        Event::Contact {
                            assistant: assistant.clone(),
                            turn,
                            started: false,
                        },
                    );
                }
                if let Some(turn) = boundary {
                    emit(
                        session,
                        Event::Contact {
                            assistant: assistant.clone(),
                            turn,
                            started: true,
                        },
                    );
                }
            },
        )
        .await?;
        Ok(
            json!({"admitted":true,"messageID":message_id,"revision":lock(&self.contacts.data)?["revision"],"binding":{"sessionID":sid,"directory":bot["effectiveWorkspacePath"],"sessionGeneration":bot["sessionGeneration"]}}),
        )
    }
}
