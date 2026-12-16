use crate::{history::decode, invalid, Body, Entry, Session, SessionSummary};
use chrono::DateTime;
use gcode_ai::{Message, Usage};
use gcode_tools::TurnChanges;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use std::{collections::HashMap, io::Result};

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn turn_changes(session: &Session, turn: &str) -> Result<Option<TurnChanges>> {
    let Some(storage) = &session.storage else {
        return Ok(None);
    };
    TurnChanges::find(&storage.roots()?, &session.header().id, turn)
}

pub(super) fn diff(session: &Session, message_id: &str) -> Result<Value> {
    let turn = session.code_turn(message_id)?;
    let Some(changes) = turn_changes(session, turn)? else {
        return Ok(json!([]));
    };
    let contents = changes.contents()?;
    if contents.is_empty() {
        return Ok(json!([]));
    }
    let project = session.header().cwd.canonicalize()?;
    let mut files = Vec::new();
    for item in contents {
        let file = relative(&project, &item.path);
        let status = if item.before.is_none() {
            "added"
        } else {
            "modified"
        };
        let before = item.before.as_deref().unwrap_or_default();
        let pair = (
            std::str::from_utf8(before),
            std::str::from_utf8(&item.after),
        );
        let (Ok(before), Ok(after)) = pair else {
            files.push(json!({"file":file,"status":status,"isBinary":true}));
            continue;
        };
        let prefix = before
            .lines()
            .zip(after.lines())
            .take_while(|(a, b)| a == b)
            .count();
        let suffix = before
            .lines()
            .rev()
            .zip(after.lines().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let old = before.lines().count();
        let new = after.lines().count();
        let common = (prefix + suffix).min(old.min(new));
        files.push(json!({"file":file,"status":status,"before":before,"after":after,"additions":new-common,"deletions":old-common}));
    }
    Ok(Value::Array(files))
}

fn snapshot(session: &Session, turn: &str, info: &mut Value) -> Result<()> {
    let Some(changes) = turn_changes(session, turn)? else {
        return Ok(());
    };
    let paths = changes.preview_paths()?;
    if paths.is_empty() {
        return Ok(());
    }
    let cwd = &session.header().cwd;
    let project = cwd.canonicalize().unwrap_or_else(|_| cwd.clone());
    let files: Vec<_> = paths.iter().map(|path| relative(&project, path)).collect();
    info["snapshot"] =
        json!({"start":format!("{turn}-before"),"end":format!("{turn}-after"),"files":files});
    Ok(())
}

pub(crate) fn millis(timestamp: &str) -> Result<i64> {
    DateTime::parse_from_rfc3339(timestamp)
        .map(|t| t.timestamp_millis())
        .map_err(|_| invalid("invalid timestamp"))
}

pub fn summary(row: &SessionSummary) -> Result<Value> {
    let updated = millis(&row.updated_at)?;
    let mut time = json!({"updated":updated,"created":millis(&row.created_at)?});
    if let Some(archived) = row.archived_at {
        time["archived"] = archived.into();
    }
    let mut info = json!({"id":row.id,"parentID":row.parent_id,"title":row.name,"directory":row.cwd,"location":{"directory":row.cwd},"time":time,"metadata":row.metadata,"model":row.model});
    if !row.agent.is_empty() && row.parent_id.is_some() {
        info["agent"] = row.agent.as_str().into();
    }
    Ok(info)
}

pub(super) fn update_selection(model: &mut Value, body: &Body) {
    match body {
        Body::ModelChange { provider, model_id } => {
            model["providerID"] = provider.as_str().into();
            model["id"] = model_id.as_str().into();
            model["modelID"] = model_id.as_str().into();
        }
        Body::ThinkingLevelChange { thinking_level } => {
            if thinking_level == "off" {
                if let Some(selection) = model.as_object_mut() {
                    selection.remove("variant");
                }
            } else {
                model["variant"] = thinking_level.as_str().into();
            }
        }
        _ => {}
    }
}

fn selection(entries: &[&Entry]) -> Value {
    let mut model = Value::Null;
    for entry in entries {
        update_selection(&mut model, &entry.body);
    }
    model
}

fn user_files(images: Vec<gcode_ai::Image>) -> impl Iterator<Item = Value> {
    images.into_iter().map(|image| {
        let mut file = json!({"type":"file","mime":image.media_type});
        file["url"] = format!("data:{};base64,{}", image.media_type, image.data).into();
        file
    })
}

pub(super) struct UserDraft {
    text: String,
    files: Vec<Value>,
}

impl UserDraft {
    pub(super) fn read(message: &Value) -> Result<Self> {
        let Message::User { text, images } = decode(message)? else {
            return Err(invalid("invalid user content"));
        };
        let mut missing = String::new();
        for skill in message["gcodeSkills"].as_array().into_iter().flatten() {
            let name = skill
                .as_str()
                .ok_or_else(|| invalid("invalid skill reference"))?;
            let tag = format!("[skill:{name}]");
            if !text.contains(&tag)
                && text
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.strip_prefix("/skill:"))
                    != Some(name)
            {
                missing.push_str(&tag);
                missing.push(' ');
            }
        }
        Ok(Self {
            text: if missing.is_empty() {
                text
            } else {
                missing + &text
            },
            files: user_files(images).collect(),
        })
    }

    pub(super) fn attach(self, info: &mut Value, text: &str, files: &str) {
        info[text] = self.text.into();
        if !self.files.is_empty() {
            info[files] = Value::Array(self.files);
        }
    }
}

pub fn session_info(session: &Session) -> Result<Value> {
    let header = session.header();
    let mut title = String::new();
    let mut archived = None;
    let mut parent = Value::Null;
    for entry in session.entries() {
        match &entry.body {
            Body::SessionInfo { name } => title = name.clone(),
            Body::Custom { custom_type, data }
                if custom_type == "gcode.parent" && data["child"] == header.id =>
            {
                parent = data["parent"].clone()
            }
            Body::Custom { custom_type, data } if custom_type == "gcode.archive" => {
                archived = crate::repository::archive_time(data, &entry.timestamp)?;
            }
            _ => {}
        }
    }
    let branch = session.branch();
    if title.is_empty() {
        for entry in &branch {
            if let Body::Message { message } = &entry.body {
                if message["role"] == "user" {
                    title = crate::repository::message_text(message)
                        .trim()
                        .chars()
                        .take(120)
                        .collect();
                    if !title.is_empty() {
                        break;
                    }
                }
            }
        }
    }
    let updated = session
        .tree
        .control_time
        .as_ref()
        .or_else(|| session.entries().last().map(|entry| &entry.timestamp))
        .unwrap_or(&header.timestamp);
    let created = millis(&header.timestamp)?;
    let mut time = json!({"created":created,"updated":millis(updated)?.max(created)});
    if let Some(archived) = archived {
        time["archived"] = archived.into();
    }
    let mut info = json!({"id":header.id,"title":title,"time":time,"directory":header.cwd,
        "location":{"directory":header.cwd},"model":selection(&branch)});
    if let Some(id) = &session.tree.staged {
        info["revert"] = json!({"messageID":id,"files":[]});
    }
    info["parentID"] = parent;
    let agent = session.agent();
    if !agent.is_empty() {
        info["agent"] = agent.into();
    }
    if let Some(metadata) = session.metadata() {
        info["metadata"] = metadata.clone();
    }
    Ok(info)
}

fn tasks(data: &Value) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    for (key, field, flag) in [("todos", "id", "done"), ("steps", "step", "completed")] {
        let Some(entries) = data.get(key) else {
            continue;
        };
        for item in entries
            .as_array()
            .ok_or_else(|| invalid("invalid task list"))?
        {
            let id = item[field]
                .as_u64()
                .ok_or_else(|| invalid("invalid task ID"))?;
            let done = item[flag]
                .as_bool()
                .ok_or_else(|| invalid("invalid task status"))?;
            let content = item["text"]
                .as_str()
                .ok_or_else(|| invalid("invalid task text"))?;
            rows.push(json!({"id":format!("{key}-{id}"),"content":content,"priority":"medium","status":if done{"completed"}else{"pending"}}));
        }
    }
    Ok(rows)
}

pub fn todos(session: &Session) -> Result<Vec<Value>> {
    for entry in session.branch().iter().rev() {
        if let Body::Custom { custom_type, data } = &entry.body {
            if custom_type == "gcode.progress" {
                return tasks(data);
            }
        }
    }
    Ok(vec![])
}

fn tokens(usage: &Usage) -> Value {
    // The native context meter adds reasoning separately from output.
    let output = usage
        .output
        .and_then(|n| n.checked_sub(usage.reasoning.unwrap_or_default()));
    json!({"input":usage.input,"output":output,"reasoning":usage.reasoning,
        "cache":{"read":usage.cache_read,"write":usage.cache_write}})
}

pub(super) fn visible(entry: &Entry) -> bool {
    match &entry.body {
        Body::Message { message } => message["role"] != "toolResult",
        Body::Compaction { .. } => true,
        Body::Custom { custom_type, .. } => matches!(
            custom_type.as_str(),
            crate::recovery::INTERRUPTED | crate::recovery::REQUEST_END
        ),
        _ => false,
    }
}

#[derive(Default)]
struct Turn<'a> {
    parent: Option<&'a str>,
    owner: Option<&'a str>,
    explicit: bool,
    tool_use: bool,
    after_tools: bool,
}

impl<'a> Turn<'a> {
    fn observe(&mut self, entry: &'a Entry) {
        let Body::Message { message } = &entry.body else {
            return;
        };
        match message["role"].as_str() {
            Some("user") => {}
            Some("toolResult") => {
                self.after_tools = self.tool_use;
                return;
            }
            role => {
                self.tool_use = role == Some("assistant") && message["stopReason"] == "toolUse";
                self.after_tools = false;
                return;
            }
        }
        let id = entry.id.as_str();
        self.parent = Some(id);
        let link = &message["gcodeTurnId"];
        self.owner = match link.as_str() {
            None if link.is_null() => Some(id),
            Some(root) if root == id => Some(id),
            Some(root) if self.explicit && self.after_tools && self.owner == Some(root) => {
                self.owner
            }
            _ => None,
        };
        self.explicit = !link.is_null();
        self.tool_use = false;
        self.after_tools = false;
    }
}

impl Session {
    pub fn undo_code_turn(&self, message_id: &str) -> Result<&str> {
        let owner = self.code_turn(message_id)?;
        if let Some(boundary) = &self.tree.staged {
            if self.tree.position(message_id)? >= self.tree.position(boundary)?
                || self.code_turn(boundary).is_ok_and(|turn| turn == owner)
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WouldBlock,
                    "code turn hidden by pending revert",
                ));
            }
        }
        Ok(owner)
    }

    pub fn code_turn(&self, message_id: &str) -> Result<&str> {
        let mut turn = Turn::default();
        for entry in self.branch() {
            turn.observe(entry);
            if turn.parent == Some(message_id) {
                return turn
                    .owner
                    .ok_or_else(|| invalid("invalid code turn reference"));
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "expected user message on current branch",
        ))
    }
}

fn assistant_parts(
    session: &Session,
    entries: &[&Entry],
    reply: gcode_ai::Reply,
    info: &mut Value,
) -> Result<Vec<Value>> {
    let mut parts = Vec::new();
    if !reply.thinking.is_empty() {
        parts.push(json!({"type":"reasoning","text":reply.thinking}));
    }
    if !reply.text.is_empty() {
        parts.push(json!({"type":"text","text":reply.text}));
    }
    let mut calls = HashMap::new();
    let mut last_todo = None;
    let start = info["time"]["created"].clone();
    for call in reply.calls {
        if calls.insert(call.id.clone(), parts.len()).is_some() {
            return Err(invalid("duplicate call ID"));
        }
        parts.push(
            json!({"id":call.id,"type":"tool","name":call.name,"tool":call.name,"callID":call.id,
            "state":{"input":call.arguments,"time":{"start":start}}}),
        );
    }
    for entry in &entries[1..] {
        match &entry.body {
            Body::Message { message } => {
                let Message::ToolResult {
                    id,
                    content,
                    is_error,
                    ..
                } = decode(message)?
                else {
                    return Err(invalid("expected tool result"));
                };
                let index = calls
                    .remove(&id)
                    .ok_or_else(|| invalid("orphan tool result"))?;
                let part = &mut parts[index];
                last_todo = (part["name"] == "todo" && !is_error).then_some(index);
                let state = &mut part["state"];
                state["time"]["end"] = millis(&entry.timestamp)?.into();
                if is_error {
                    state["status"] = "error".into();
                    state["error"] = content.into();
                } else {
                    state["status"] = "completed".into();
                    state["output"] = content.into();
                }
            }
            Body::Custom { custom_type, data } if custom_type == "gcode.progress" => {
                if let Some(index) = last_todo.take() {
                    let part = &mut parts[index];
                    part["name"] = "todowrite".into();
                    part["tool"] = "todowrite".into();
                    part["state"]["input"] = json!({"todos":tasks(data)?});
                }
            }
            _ => {}
        }
    }
    if !calls.is_empty() && !reply.truncated && session.tool_reply_running(&entries[0].id) {
        for &index in calls.values() {
            parts[index]["state"]["status"] = "running".into();
        }
        info["tokens"] = tokens(&reply.usage);
        return Ok(parts);
    }
    for &index in calls.values() {
        parts[index]["state"]["status"] = "error".into();
        parts[index]["state"]["error"] = "Interrupted".into();
    }
    info["tokens"] = tokens(&reply.usage);
    info["finish"] = if reply.truncated {
        "length"
    } else if !calls.is_empty() {
        "interrupted"
    } else if parts.iter().any(|p| p["type"] == "tool") {
        "tool-calls"
    } else {
        "stop"
    }
    .into();
    let end = entries
        .iter()
        .rev()
        .find(|e| matches!(e.body, Body::Message { .. }))
        .unwrap();
    info["time"]["completed"] = millis(&end.timestamp)?.into();
    Ok(parts)
}

fn role_matches(entry: &Entry, role: Option<&str>) -> bool {
    visible(entry)
        && role.is_none_or(|r| match &entry.body {
            Body::Message { message } => message["role"] == r,
            Body::Custom { custom_type, .. } if custom_type == crate::recovery::REQUEST_END => {
                r == "assistant"
            }
            Body::Compaction { .. } => r == "compaction",
            _ => false,
        })
}

fn project(
    session: &Session,
    branch: &[&Entry],
    offset: usize,
    end: usize,
    role: Option<&str>,
    mut reader: Option<&mut crate::paging::Reader<'_>>,
) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    let mut turn = Turn::default();
    for entry in &branch[..offset] {
        turn.observe(entry);
    }
    let mut model = selection(&branch[..offset]);
    let agent = session.agent();
    let mut i = offset;
    while i < end {
        let entry = branch[i];
        turn.observe(entry);
        update_selection(&mut model, &entry.body);
        if !role_matches(entry, role) {
            i += 1;
            continue;
        }
        let next = branch[i + 1..]
            .iter()
            .position(|e| visible(e))
            .map_or(branch.len(), |delta| delta + i + 1);
        let loaded;
        let refs;
        let segment = if let Some(reader) = reader.as_deref_mut() {
            loaded = branch[i..next]
                .iter()
                .map(|entry| reader.load(entry))
                .collect::<Result<Vec<_>>>()?;
            refs = loaded.iter().collect::<Vec<_>>();
            refs.as_slice()
        } else {
            &branch[i..next]
        };
        let entry = segment[0];
        let mut info = json!({"sessionID":session.header().id,"id":entry.id,"time":{"created":millis(&entry.timestamp)?},"model":model});
        if !agent.is_empty() {
            info["agent"] = agent.into();
        }
        let mut missing_usage = false;
        let mut parts = match &entry.body {
            Body::Custom { custom_type, data } if custom_type == crate::recovery::REQUEST_END => {
                let status = data["status"].as_str().unwrap_or_default();
                let error = match status {
                    "aborted" => {
                        json!({"name":"MessageAbortedError","type":"aborted","message":"Session interrupted by user"})
                    }
                    "error" => {
                        json!({"type":"error","message":"Request failed before a response was received"})
                    }
                    "interrupted" => {
                        json!({"type":"interrupted","message":"Session interrupted before a response was received"})
                    }
                    _ => return Err(invalid("invalid request outcome")),
                };
                info["role"] = "assistant".into();
                info["parentID"] = data["requestID"].clone();
                info["finish"] = status.into();
                info["error"] = error;
                info["time"]["completed"] = info["time"]["created"].clone();
                Vec::new()
            }
            Body::Custom { custom_type, .. } if custom_type == crate::recovery::INTERRUPTED => {
                rows.push(
                    json!({"type":"idle","id":entry.id,"sessionID":session.header().id,
                    "time":info["time"],"outcome":"interrupted"}),
                );
                i += 1;
                continue;
            }
            Body::Compaction { summary, extra, .. } => {
                info["role"] = "compaction".into();
                info["summary"] = summary.as_str().into();
                if let Some(usage) = extra.get("usage") {
                    info["tokens"] = tokens(&serde_json::from_value(usage.clone())?);
                }
                vec![json!({"type":"compaction","summary":summary})]
            }
            Body::Message { message } => match decode(message)? {
                Message::User { text, images } => {
                    info["role"] = "user".into();
                    let mut parts = vec![json!({"type":"text","text":text})];
                    for agent in message["gcodeAgents"].as_array().into_iter().flatten() {
                        let name = agent
                            .as_str()
                            .ok_or_else(|| invalid("invalid subagent reference"))?;
                        parts.push(json!({"type":"agent","name":name}));
                    }
                    parts.extend(user_files(images));
                    parts
                }
                Message::Assistant(reply) => {
                    missing_usage = message.get("usage").is_none();
                    info["role"] = "assistant".into();
                    info["parentID"] = json!(turn.parent);
                    for key in ["requestMs", "firstTokenMs"] {
                        if let Some(ms) = message["gcodeTiming"][key].as_u64() {
                            info["time"][key] = ms.into();
                        }
                    }
                    let parts = assistant_parts(session, segment, reply, &mut info)?;
                    match message["stopReason"].as_str() {
                        Some("aborted") => {
                            info["finish"] = "aborted".into();
                            info["error"] = json!({"name":"MessageAbortedError","type":"aborted","message":"Session interrupted by user"});
                        }
                        Some("error") => {
                            info["finish"] = "error".into();
                            info["error"] = json!({"type":"error","message":message["errorMessage"].as_str().unwrap_or("model stream failed")});
                        }
                        _ => {}
                    }
                    if let Some(turn) = turn.owner {
                        if info["finish"] != "tool-calls"
                            || parts
                                .iter()
                                .any(|p| matches!(p["tool"].as_str(), Some("write" | "edit")))
                        {
                            if let Err(err) = snapshot(session, turn, &mut info) {
                                info["snapshotError"] = format!("{:?}", err.kind()).into();
                            }
                        }
                    }
                    parts
                }
                Message::ToolResult { .. } => return Err(invalid("unexpected tool result")),
            },
            _ => return Err(invalid("unexpected session item")),
        };
        if turn.explicit && matches!(info["role"].as_str(), Some("user" | "assistant")) {
            if let Some(owner) = turn.owner {
                info["turnID"] = owner.into();
            } else {
                info["snapshotError"] = "invalid code turn reference".into();
            }
        }
        let mut child_usage = Vec::new();
        let mut own_cost = Some(0.0);
        let mut last_usage = None;
        for e in &segment[1..] {
            if let Body::Custom { custom_type, data } = &e.body {
                if custom_type != "gcode.usage" {
                    continue;
                }
                if data["childSessionId"].is_string() {
                    child_usage.push(data);
                } else if data["entry"] == entry.id {
                    last_usage = data.get("usage");
                    own_cost = own_cost
                        .zip(data["usd"].as_f64())
                        .map(|(sum, price)| sum + price);
                    info["cost"] = json!(own_cost);
                    info["modelID"] = data["model"].clone();
                    if let Some(provider) = data["provider"].as_str() {
                        info["providerID"] = provider.into();
                    }
                }
            }
        }
        if missing_usage {
            // Context reflects the final request only. Costs include all attempts.
            if let Some(usage) = last_usage.and_then(|v| Usage::deserialize(v).ok()) {
                info["tokens"] = tokens(&usage);
            }
        }
        if !child_usage.is_empty() {
            let total = child_usage.iter().fold(info["cost"].as_f64(), |sum, data| {
                Some(sum? + data["usd"].as_f64()?)
            });
            info["cost"] = json!(total);
            info["childUsage"] = json!(child_usage);
        }
        for (index, part) in parts.iter_mut().enumerate() {
            if part["id"].is_null() {
                part["id"] = format!("{}-{index}", entry.id).into();
            }
            part["messageID"] = entry.id.as_str().into();
            part["sessionID"] = session.header().id.as_str().into();
        }
        let mut row = Value::Null;
        for key in [
            "id",
            "time",
            "finish",
            "error",
            "sessionID",
            "parentID",
            "turnID",
            "model",
            "modelID",
            "providerID",
            "agent",
            "tokens",
            "cost",
            "snapshot",
            "snapshotError",
        ] {
            if let Some(v) = info.get(key) {
                row[key] = v.clone();
            }
        }
        row["type"] = info["role"].clone();
        row["info"] = info;
        row["parts"] = Value::Array(parts);
        rows.push(row);
        i += 1;
    }
    Ok(rows)
}

pub fn messages(session: &Session) -> Result<Vec<Value>> {
    let branch = session.branch();
    project(session, &branch, 0, branch.len(), None, None)
}

pub fn message_page(session: &Session, limit: usize, cursor: Option<&str>) -> Result<Value> {
    filtered_page(session, limit, cursor, None, None)
}

pub(super) fn message(
    session: &Session,
    id: &str,
    reader: Option<&mut crate::paging::Reader<'_>>,
) -> Result<Value> {
    let branch = session.branch();
    let missing = || std::io::Error::new(std::io::ErrorKind::NotFound, "message not found");
    let i = branch
        .iter()
        .position(|entry| entry.id == id && visible(entry))
        .ok_or_else(missing)?;
    project(session, &branch, i, i + 1, None, reader)?
        .pop()
        .ok_or_else(missing)
}

pub(super) fn filtered_page(
    session: &Session,
    limit: usize,
    cursor: Option<&str>,
    role: Option<&str>,
    reader: Option<&mut crate::paging::Reader<'_>>,
) -> Result<Value> {
    if limit == 0 {
        return Err(invalid("invalid page size"));
    }
    let branch = session.branch();
    let end = match cursor {
        Some(id) => branch
            .iter()
            .position(|e| e.id == id && visible(e))
            .ok_or_else(|| invalid("expired message cursor"))?,
        None => branch.len(),
    };
    let mut indices = (0..end).rev().filter(|i| role_matches(branch[*i], role));
    let first = indices.by_ref().take(limit).last().unwrap_or(end);
    let next = indices.next().map(|_| &branch[first].id);
    let mut data = project(session, &branch, first, end, role, reader)?;
    data.reverse();
    let mut page = json!({"cursor":{"next":next}});
    page["data"] = Value::Array(data);
    Ok(page)
}
