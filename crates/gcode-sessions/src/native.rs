use super::{
    id, invalid, now, projection::*, repository::valid_id, Body, Entry, Repository, Session,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{self, Result},
    path::Path,
};

impl Session {
    pub fn agent(&self) -> &str {
        self.entries()
            .iter()
            .rev()
            .find_map(|entry| match &entry.body {
                Body::Custom { custom_type, data }
                    if custom_type == "gcode.parent" && data["child"] == self.header.id =>
                {
                    data["agent"].as_str()
                }
                _ => None,
            })
            .unwrap_or_default()
    }
}

fn merge(value: &mut Value, patch: &Value) {
    let Some(fields) = patch.as_object() else {
        *value = patch.clone();
        return;
    };
    if !value.is_object() {
        *value = json!({});
    }
    for (name, v) in fields {
        merge(&mut value[name], v);
    }
}

impl Session {
    fn notify(&self, emit: &impl Fn(&str, Value), kind: &str, mut properties: Value) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let created = chrono::Utc::now().timestamp_millis();
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let directory = self.header.cwd.to_string_lossy();
        properties["sessionID"] = self.header.id.as_str().into();
        if kind == "gcode:session-index-changed" {
            properties["directory"] = directory.as_ref().into();
            properties["occurredAt"] = created.into();
        }
        emit(
            &directory,
            json!({"id":format!("evt_history_{created}_{sequence}"),
            "created":created,"type":kind,"properties":properties}),
        );
    }

    fn fork_before(&self, target: &str) -> Result<Self> {
        let boundary = self
            .branch()
            .into_iter()
            .find(|entry| entry.id == target && visible(entry))
            .ok_or_else(|| invalid("fork boundary outside visible history"))?;
        let leaf = self.tree.lookup(boundary.parent_id.as_deref())?;
        self.copy_path(leaf)
    }

    fn copy_request(&self, action: &str, body: &Value) -> Result<(Self, Option<UserDraft>)> {
        let bad = || io::Error::new(io::ErrorKind::InvalidInput, "invalid fork boundary");
        if !(body.is_null() || body.is_object()) {
            return Err(bad());
        }
        let mut boundaries = ["entryID", "entryId", "before", "messageID"]
            .into_iter()
            .filter_map(|name| body.get(name).map(|value| (name, value)));
        let position = body.get("position");
        let Some((name, target)) = boundaries.next() else {
            if position.is_some() {
                return Err(bad());
            }
            return Ok((self.clone_branch()?, None));
        };
        if action != "fork" || boundaries.next().is_some() {
            return Err(bad());
        }
        let id = target.as_str().filter(|s| !s.is_empty()).ok_or_else(bad)?;
        let position = position.map_or(Ok("before"), |v| v.as_str().ok_or_else(bad))?;
        if matches!(name, "before" | "messageID") {
            if position != "before" {
                return Err(bad());
            }
            return Ok((self.fork_before(id)?, None));
        }
        match position {
            "at" => Ok((self.fork_at(id)?, None)),
            "before" => {
                let (leaf, draft) = self.user_turn(id)?;
                let draft = UserDraft::read(draft)?;
                Ok((self.copy_path(leaf)?, Some(draft)))
            }
            _ => Err(bad()),
        }
    }

    pub fn set_parent(&mut self, parent: &str, agent: &str) -> Result<()> {
        if !valid_id(parent)
            || parent == self.header.id
            || agent.trim() != agent
            || agent.chars().any(char::is_control)
        {
            return Err(invalid("invalid parent session"));
        }
        let _guard = self
            .storage
            .as_ref()
            .map(|s| s.retention_change())
            .transpose()?;
        self.append(Body::Custom {
            custom_type: "gcode.parent".into(),
            data: json!({"parent":parent,"child":self.header.id,"agent":agent}),
        })?;
        Ok(())
    }
    pub(super) fn metadata(&self) -> Option<&Value> {
        self.entries().iter().rev().find_map(|e| match &e.body {
            Body::Custom { custom_type, data } if custom_type == "gcode.metadata" => Some(data),
            _ => None,
        })
    }
    pub(super) fn inherited_project(
        current: Option<&Value>,
        path: &[&Entry],
    ) -> Result<Option<Entry>> {
        let Some(current) = current else {
            return Ok(None);
        };
        if path.iter().any(|entry| matches!(&entry.body, Body::Custom { custom_type, .. } if custom_type == "gcode.metadata")) {
            return Ok(None);
        }
        let data = Self::copy_metadata(Some(current), json!({}));
        if data.get("gcode").is_none() {
            return Ok(None);
        }
        Ok(Some(Entry {
            id: id()?,
            parent_id: None,
            timestamp: now(),
            body: Body::Custom {
                custom_type: "gcode.metadata".into(),
                data,
            },
        }))
    }

    pub(super) fn detach_metadata(
        current: Option<&Value>,
        item: &mut std::borrow::Cow<'_, Entry>,
    ) -> Result<()> {
        if !matches!(&item.body, Body::Custom { custom_type, .. } if matches!(custom_type.as_str(), "gcode.metadata" | "gcode.child.start" | "gcode.child.end" | crate::recovery::INTERRUPTED))
        {
            return Ok(());
        }
        let Body::Custom { custom_type, data } = &mut item.to_mut().body else {
            return Err(invalid("expected custom session entry"));
        };
        if custom_type == "gcode.metadata" {
            *data = Self::copy_metadata(current, data.take());
        } else if let Some(fields) = data.as_object_mut() {
            fields.remove("sessionId");
            fields.remove("parent");
        }
        Ok(())
    }

    fn copy_metadata(current: Option<&Value>, mut metadata: Value) -> Value {
        if let Some(fields) = metadata.get_mut("gcode").and_then(Value::as_object_mut) {
            for key in [
                "worker",
                "assistant",
                "assigned",
                "scheduledTask",
                "smallModel",
                "llm",
                "sessionStatus",
                "workspaceId",
                "worktree",
            ] {
                fields.remove(key);
            }
        }
        if let Some(current) = current.filter(|_| {
            metadata.is_object() && (metadata["gcode"].is_object() || metadata["gcode"].is_null())
        }) {
            for key in ["workspaceId", "worktree"] {
                if let Some(value) = current["gcode"].get(key) {
                    metadata["gcode"][key] = value.clone();
                }
            }
        }
        metadata
    }
    fn update_metadata(&mut self, patch: &Value) -> Result<Value> {
        if !patch.is_object() {
            return Err(invalid("invalid metadata"));
        }
        let mut data = self.metadata().cloned().unwrap_or(Value::Null);
        merge(&mut data, patch);
        self.append(Body::Custom {
            custom_type: "gcode.metadata".into(),
            data: data.clone(),
        })?;
        Ok(json!({"metadata":data}))
    }
    fn check_revert(&self, body: &Value) -> Result<()> {
        let expected = match body.get("expectedMessageID") {
            None => return Ok(()),
            Some(Value::Null) => None,
            Some(Value::String(id)) if !id.trim().is_empty() => Some(id.as_str()),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid expectedMessageID",
                ))
            }
        };
        if self.tree.staged.as_deref() != expected {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "session revert changed",
            ));
        }
        Ok(())
    }

    fn stage(&mut self, target: Option<&str>) -> Result<Value> {
        if let Some(target) = target {
            self.user_turn(target)?;
            if !self.branch().iter().any(|e| e.id == target) {
                return Err(invalid("message outside branch"));
            }
        }
        self.persist_control(Entry {
            id: id()?,
            timestamp: now(),
            parent_id: self.leaf().map(|e| e.id.clone()),
            body: Body::Custom {
                custom_type: "gcode.revert".into(),
                data: json!(target),
            },
        })?;
        self.tree.staged = target.map(str::to_owned);
        Ok(target.map_or(Value::Null, |id| json!({"messageID":id,"files":[]})))
    }
}

impl Repository {
    pub fn snapshot(&self, id: &str) -> Result<Session> {
        let snapshot = self.load_session(id, false)?;
        self.recovered_snapshot(snapshot)
    }

    fn create_native(&self, body: &Value, directory: Option<&str>) -> Result<Value> {
        if body.get("agent").is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "only delegated sessions have agents",
            ));
        }
        if let Some(parent) = body["parentID"].as_str() {
            self.resolve(parent)?;
        }
        let cwd = Path::new(
            body["location"]["directory"]
                .as_str()
                .or(directory)
                .ok_or_else(|| invalid("missing directory"))?,
        );
        let guard;
        let mut s = if let Some(client) = body["id"].as_str() {
            if !valid_id(client) || !cwd.is_dir() {
                return Err(invalid("invalid session ID or directory"));
            }
            let _authority = self.storage.retention_guard()?;
            let dir = self.storage.directory()?;
            guard = std::fs::File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(dir.join(".create.lock"))?;
            guard.try_lock()?;
            let cwd = std::path::absolute(cwd)?;
            match self.snapshot(client) {
                Ok(s) if s.header.cwd == cwd => return session_info(&s),
                Ok(_) => return Err(invalid("session directory mismatch")),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            self.ensure_new_owner(client)?;
            Session::write_new(&dir, &cwd, None, Some(client))?
        } else {
            if body.get("id").is_some() {
                return Err(invalid("invalid session ID"));
            }
            self.create(cwd)?
        };
        let m = &body["model"];
        if let Some(parent) = body["parentID"].as_str() {
            s.storage = Some(self.storage.clone());
            s.set_parent(parent, "")?;
        }
        if !body["metadata"].is_null() {
            s.update_metadata(&body["metadata"])?;
        }
        if let (Some(provider), Some(model)) = (m["providerID"].as_str(), m["id"].as_str()) {
            s.append(Body::ModelChange {
                provider: provider.into(),
                model_id: model.into(),
            })?;
            if let Some(level) = m["variant"].as_str() {
                s.append(Body::ThinkingLevelChange {
                    thinking_level: level.into(),
                })?;
            }
        }
        if let Some(title) = body["title"].as_str() {
            s.rename(title)?;
        }
        session_info(&s)
    }

    pub fn route(&self, method: &str, path: &str, body: &Value) -> Option<Result<Value>> {
        self.route_with_events(method, path, body, |_, _| {})
    }

    pub fn route_with_events(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        emit: impl Fn(&str, Value),
    ) -> Option<Result<Value>> {
        let (path, q) = path.split_once('?').unwrap_or((path, ""));
        let path = path.strip_prefix("/api").unwrap_or(path);
        if path == "/gcode/content-search" && method == "GET" {
            return Some(self.content_search(q));
        }
        if let Some(tail) = path.strip_prefix("/gcode/session-index") {
            return self.index_route(method, tail, q);
        }
        let tail = path
            .strip_prefix("/session")
            .or_else(|| path.strip_prefix("/gcode/sessions"))?;
        if !tail.is_empty() && !tail.starts_with('/') {
            return None;
        }
        let (sid, action) = tail
            .trim_matches('/')
            .split_once('/')
            .unwrap_or((tail.trim_matches('/'), ""));
        if sid == "active" {
            return None;
        }
        let params: HashMap<_, _> = url::form_urlencoded::parse(q.as_bytes()).collect();
        let get = |key: &str| {
            params
                .get(key)
                .map(|s| s.as_ref())
                .filter(|s| !s.is_empty())
        };
        let directory = get("directory").or_else(|| get("location[directory]"));
        let limit = || {
            get("limit")
                .unwrap_or("50")
                .parse::<usize>()
                .ok()
                .filter(|n| *n > 0)
                .map(|n| n.min(1000))
                .ok_or_else(|| invalid("invalid limit"))
        };
        let cursor = get("cursor");
        let snapshot = || self.snapshot(sid);
        let field = |key: &str| body[key].as_str().ok_or_else(|| invalid("missing field"));
        let result = match (method, sid, action) {
            ("POST", "", "") => self.create_native(body, directory),
            ("GET", "", "") => (|| {
                let offset = cursor
                    .unwrap_or("0")
                    .parse::<usize>()
                    .map_err(|_| invalid("invalid cursor"))?;
                let directory = directory.map(Path::new);
                let archived = get("archived").map(|v| v == "true");
                let range = offset..offset.saturating_add(limit()?);
                let parent = get("parentID");
                let page = match get("search") {
                    Some(needle) => {
                        self.search_titles(directory, archived, needle, range, parent)?
                    }
                    None => self.list_by_parent(
                        directory,
                        archived.unwrap_or(false),
                        "",
                        range,
                        parent,
                    )?,
                };
                let mut data = page.items.iter().map(summary).collect::<Result<Vec<_>>>()?;
                self.decorate_page(&mut data)?;
                let end = offset.saturating_add(data.len());
                Ok(
                    json!({"data":data,"cursor":{"next":(end<page.total).then(||end.to_string())},"total":page.total,"errors":page.errors}),
                )
            })(),
            ("GET", _, "") => snapshot().and_then(|s| session_info(&s)),
            ("GET", _, "tree") => snapshot().and_then(|s| s.tree_page(cursor, limit()?)),
            ("POST", _, "branch") => self.resume(sid).and_then(|mut s| {
                let info = s.navigate(body)?;
                s.notify(&emit, "session.revert.committed", json!({}));
                Ok(info)
            }),
            ("POST", _, "model") => (|| {
                let model = &body["model"];
                let required = |name: &str| {
                    model[name]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| invalid("invalid model selection"))
                };
                let provider = required("providerID")?;
                let model_id = required("id")?;
                let level = match &model["variant"] {
                    Value::Null => "off",
                    _ => required("variant")?,
                };
                let mut session = self.resume(sid)?;
                session.append(Body::ModelChange {
                    provider: provider.into(),
                    model_id: model_id.into(),
                })?;
                session.append(Body::ThinkingLevelChange {
                    thinking_level: level.into(),
                })?;
                session_info(&session)
            })(),
            ("GET", _, "diff") if get("from").is_some() => {
                snapshot().and_then(|s| diff(&s, get("from").unwrap()))
            }
            ("GET", _, "message") => self.read_messages(sid, |s, reader| {
                filtered_page(s, limit()?, cursor, get("type"), reader)
            }),
            ("GET", _, action) if action.starts_with("message/") => {
                self.read_messages(sid, |s, reader| message(s, &action[8..], reader))
            }
            ("PUT", _, "metadata") => self
                .resume(sid)
                .and_then(|mut s| s.update_metadata(&body["patch"])),
            ("GET", _, "todo" | "todos") => snapshot().and_then(|s| todos(&s).map(Value::Array)),
            ("POST", _, "fork" | "clone") => snapshot().and_then(|s| {
                let (copy, selected) = s.copy_request(action, body)?;
                let mut info = session_info(&copy)?;
                if let Some(draft) = selected {
                    draft.attach(&mut info, "selectedText", "selectedFiles");
                }
                copy.notify(&emit, "gcode:session-index-changed", json!({}));
                Ok(info)
            }),
            ("POST", _, "revert/stage") => self.resume(sid).and_then(|mut s| {
                s.check_revert(body)?;
                let marker = s.stage(Some(field("messageID")?))?;
                s.notify(&emit, "session.revert.staged", json!({"revert":marker}));
                Ok(marker)
            }),
            ("DELETE", _, "revert") => self.resume(sid).and_then(|mut s| {
                s.check_revert(body)?;
                let value = s.stage(None)?;
                s.notify(&emit, "session.revert.cleared", json!({}));
                Ok(value)
            }),
            ("POST", _, "revert/commit") => self.resume(sid).and_then(|mut s| {
                s.check_revert(body)?;
                let target = s.tree.staged.clone().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::WouldBlock, "no pending revert")
                })?;
                s.revert_to(&target)?;
                s.notify(&emit, "session.revert.committed", json!({"to":target}));
                session_info(&s)
            }),
            ("PUT", _, "archive") => self.resume(sid).and_then(|mut s| {
                let cwd = &s.header().cwd;
                let mismatched = body
                    .get("directory")
                    .is_some_and(|value| value.as_str().map(Path::new) != Some(cwd.as_path()))
                    || url::form_urlencoded::parse(q.as_bytes()).any(|(key, value)| {
                        matches!(key.as_ref(), "directory" | "location[directory]")
                            && Path::new(value.as_ref()) != cwd
                    });
                if mismatched {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "session directory mismatch",
                    ));
                }
                let parse = |value: &Value| {
                    crate::repository::archive_millis(value).ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "invalid archive timestamp")
                    })
                };
                let archived_at = parse(&body["archivedAt"])?;
                s.archive_at(
                    archived_at,
                    body.get("expectedArchivedAt").map(parse).transpose()?,
                )?;
                let session = session_info(&s)?;
                let mut properties = json!({"archivedAt":archived_at});
                if archived_at == 0 {
                    properties["session"] = session.clone();
                }
                s.notify(&emit, "gcode:session-index-changed", properties);
                Ok(json!({"session":session}))
            }),
            ("PATCH" | "PUT", _, "" | "title") => self.resume(sid).and_then(|mut s| {
                s.rename(field("title")?)?;
                session_info(&s)
            }),
            _ => return None,
        };
        Some(result)
    }
}
