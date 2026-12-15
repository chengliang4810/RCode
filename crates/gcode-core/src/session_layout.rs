use super::{lock, settings, Application};
use gcode_sessions::{Body, Session};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{Error, ErrorKind, Result},
    path::Path,
    sync::Mutex,
};

static WRITES: Mutex<()> = Mutex::new(());
const MAX_SAFE: u64 = 9_007_199_254_740_991;
const UNREAD: &str = "/api/gcode/session-unread";

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidInput, "invalid session layout")
}

fn open(path: &Path, initial: Value, valid: fn(&Value) -> bool) -> Result<Value> {
    if !path.try_exists()? {
        return Ok(initial);
    }
    let value = Value::Object(settings::read(path)?);
    if !valid(&value) {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "invalid saved session layout",
        ));
    }
    Ok(value)
}

fn save(path: &Path, value: &Value) -> Result<()> {
    settings::write(path, value.as_object().ok_or_else(invalid)?)
}

fn number(v: &Value) -> Option<u64> {
    v.as_u64().filter(|n| *n <= MAX_SAFE)
}

fn key(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.len() < 512)
}

fn ids(v: &Value) -> bool {
    v.as_array()
        .is_some_and(|a| a.len() <= 10_000 && a.iter().all(key))
}

fn activity(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|map| map.len() <= 10_000 && map.values().all(Value::is_number))
}

fn order_valid(v: &Value) -> bool {
    number(&v["revision"]).is_some()
        && v["sessionOrderByScope"]
            .as_object()
            .is_some_and(|map| map.values().all(ids))
        && v["sessionOrderActivityByScope"]
            .as_object()
            .is_some_and(|map| map.values().all(activity))
}

fn unread_valid(v: &Value) -> bool {
    let Some(watermark) = number(&v["revision"]) else {
        return false;
    };
    v["sessions"].as_object().is_some_and(|rows| {
        rows.values().all(|row| {
            number(&row["revision"]).is_some_and(|n| n <= watermark)
                && number(&row["unreadCount"]).is_some()
                && row["directory"].is_string()
                && row["manual"].is_boolean()
                && row["hasError"].is_boolean()
        })
    })
}

fn increment(v: &Value) -> Result<u64> {
    number(v)
        .filter(|n| *n < MAX_SAFE)
        .map(|n| n + 1)
        .ok_or_else(invalid)
}

fn worktrees(path: &Path, method: &str, query: &str, body: &Value) -> Result<Value> {
    let project = match method {
        "GET" => {
            let mut params = url::form_urlencoded::parse(query.as_bytes());
            let (key, value) = params.next().ok_or_else(invalid)?;
            if key != "projectDirectory" || params.next().is_some() {
                return Err(invalid());
            }
            value.into_owned()
        }
        "PUT" if query.is_empty() => body["projectDirectory"]
            .as_str()
            .ok_or_else(invalid)?
            .to_owned(),
        _ => return Err(invalid()),
    };
    if project.trim().is_empty() || project.len() > 32768 {
        return Err(invalid());
    }
    let mut orders = open(path, json!({}), |v| {
        v.as_object().is_some_and(|map| {
            map.iter().all(|(key, row)| {
                row["projectDirectory"] == *key
                    && number(&row["revision"]).is_some()
                    && ids(&row["orderedPaths"])
            })
        })
    })?;
    let current = orders
        .get(&project)
        .cloned()
        .unwrap_or_else(|| json!({"projectDirectory":project,"revision":0,"orderedPaths":[]}));
    if method == "GET" {
        return Ok(current);
    }
    if !key(&body["requestID"]) || !ids(&body["orderedPaths"]) {
        return Err(invalid());
    }
    let paths = body["orderedPaths"].as_array().ok_or_else(invalid)?;
    if paths.iter().collect::<HashSet<_>>().len() != paths.len() {
        return Err(invalid());
    }
    let expected = number(&body["expectedRevision"]).ok_or_else(invalid)?;
    if current["requestID"] == body["requestID"]
        && current["orderedPaths"] == body["orderedPaths"]
        && current["revision"] == expected + 1
    {
        return Ok(current);
    }
    if current["revision"] != expected {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let next = json!({"projectDirectory":project,"revision":increment(&current["revision"])?,"requestID":body["requestID"],"orderedPaths":paths});
    orders[project] = next.clone();
    save(path, &orders)?;
    Ok(next)
}

fn order(path: &Path, method: &str, body: &Value) -> Result<Value> {
    let mut state = open(
        path,
        json!({"revision":0,"sessionOrderByScope":{},"sessionOrderActivityByScope":{}}),
        order_valid,
    )?;
    if method == "GET" {
        return Ok(state);
    }
    let scope = body["scopeKey"]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 4096)
        .ok_or_else(invalid)?;
    if !ids(&body["order"])
        || !activity(&body["activity"])
        || body.get("onlyIfAbsent").is_some_and(|v| !v.is_boolean())
    {
        return Err(invalid());
    }
    if body["onlyIfAbsent"] == true && state["sessionOrderByScope"].get(scope).is_some() {
        return Ok(state);
    }
    let mut seen = HashSet::new();
    let ordered: Vec<_> = body["order"]
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .filter(|id| seen.insert(id.as_str()))
        .collect();
    state["revision"] = json!(increment(&state["revision"])?);
    state["sessionOrderByScope"][scope] = json!(ordered);
    state["sessionOrderActivityByScope"][scope] = body["activity"].clone();
    save(path, &state)?;
    Ok(state)
}

enum Mutation {
    Mark(bool, Option<u64>),
    Running,
    Finished(bool),
}

fn unread(dir: &Path, session: Option<(&str, &Path, Mutation)>) -> Result<Value> {
    let _writer = lock(&WRITES)?;
    let path = dir.join("session-unread.json");
    let mut state = open(&path, json!({"revision":0,"sessions":{}}), unread_valid)?;
    let Some((id, cwd, change)) = session else {
        return Ok(state);
    };
    let old = &state["sessions"][id];
    let count = number(&old["unreadCount"]).unwrap_or(0);
    let revision = number(&old["revision"]).unwrap_or(0);
    let failed = old["hasError"] == true;
    let manual = old["manual"] == true;
    let (count, manual, failed) = match change {
        Mutation::Mark(false, expected) if expected != Some(revision) || count == 0 => {
            return Ok(state)
        }
        Mutation::Mark(false, _) => (0, false, false),
        Mutation::Mark(true, _) => (count.max(1), true, failed),
        Mutation::Running if !failed => return Ok(state),
        Mutation::Running => (count.saturating_sub(1), manual, false),
        Mutation::Finished(error) => (increment(&json!(count))?, manual, error),
    };
    let rev = increment(&state["revision"])?;
    state["revision"] = json!(rev);
    state["sessions"][id] = json!({"directory":cwd.to_string_lossy(),"unreadCount":count,"revision":rev,"manual":manual,"hasError":failed});
    save(&path, &state)?;
    Ok(state)
}

fn child(session: &Session) -> bool {
    session.entries().iter().any(|e| matches!(&e.body, Body::Custom { custom_type, data }
        if custom_type == "gcode.parent" && data["child"] == session.header().id && data["parent"].is_string()))
}

impl Application {
    pub(super) fn forget_layout(&self, sid: &str) -> Result<()> {
        self.forget_layouts(&HashSet::from([sid.to_owned()]))
    }

    pub(super) fn forget_layouts(&self, deleted: &HashSet<String>) -> Result<()> {
        if deleted.is_empty() {
            return Ok(());
        }
        let _writer = lock(&WRITES)?;
        let root = self.sessions.config_dir();
        let unread = Self::forget_unread(&root.join("session-unread.json"), deleted);
        unread.and(Self::forget_order(
            &root.join("session-order.json"),
            deleted,
        ))
    }

    fn forget_unread(path: &Path, deleted: &HashSet<String>) -> Result<()> {
        if path.try_exists()? {
            let mut state = open(path, Value::Null, unread_valid)?;
            let entries = state["sessions"].as_object_mut().ok_or_else(invalid)?;
            let before = entries.len();
            entries.retain(|id, _| !deleted.contains(id));
            if entries.len() != before {
                state["revision"] = json!(increment(&state["revision"])?);
                save(path, &state)?;
            }
        }
        Ok(())
    }

    fn forget_order(path: &Path, deleted: &HashSet<String>) -> Result<()> {
        if path.try_exists()? {
            let mut state = order(path, "GET", &Value::Null)?;
            let mut changed = false;
            for ids in state["sessionOrderByScope"]
                .as_object_mut()
                .ok_or_else(invalid)?
                .values_mut()
            {
                let ids = ids.as_array_mut().ok_or_else(invalid)?;
                let before = ids.len();
                ids.retain(|id| !id.as_str().is_some_and(|s| deleted.contains(s)));
                changed |= ids.len() != before;
            }
            for map in state["sessionOrderActivityByScope"]
                .as_object_mut()
                .ok_or_else(invalid)?
                .values_mut()
            {
                let map = map.as_object_mut().ok_or_else(invalid)?;
                let before = map.len();
                map.retain(|id, _| !deleted.contains(id));
                changed |= map.len() != before;
            }
            if changed {
                state["revision"] = json!(increment(&state["revision"])?);
                save(path, &state)?;
            }
        }
        Ok(())
    }

    pub fn session_layout(&self, method: &str, path: &str, body: &Value) -> Result<Value> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let root = self.sessions.config_dir();
        if method == "GET" && path == UNREAD {
            return unread(root, None);
        }
        if let ("PUT", Some(id)) = (method, path.strip_prefix("/api/gcode/session-unread/")) {
            let id = url::form_urlencoded::parse(
                format!("id={}", id.replace('+', "%2B").replace('&', "%26")).as_bytes(),
            )
            .next()
            .map(|(_, v)| v.into_owned())
            .ok_or_else(invalid)?;
            let mark = body["unread"].as_bool().ok_or_else(invalid)?;
            let revision = number(&body["expectedRevision"]);
            if id.is_empty() || id.len() > 512 || id.contains('/') || (!mark && revision.is_none())
            {
                return Err(invalid());
            }
            let session = self.sessions.snapshot(&id)?;
            if child(&session) {
                return Err(invalid());
            }
            return unread(
                root,
                Some((&id, &session.header().cwd, Mutation::Mark(mark, revision))),
            );
        }
        let _writer = lock(&WRITES)?;
        match (method, path) {
            (_, "/api/gcode/message-queue/worktrees/order") => {
                worktrees(&root.join("worktree-order.json"), method, query, body)
            }
            ("GET" | "POST", "/api/session-folders/order") => {
                order(&root.join("session-order.json"), method, body)
            }
            _ => Err(invalid()),
        }
    }

    pub(super) async fn observe_unread(
        &self,
        session: &Session,
        finished: Option<bool>,
    ) -> Result<()> {
        if child(session) || session.namespace().is_some() {
            return Ok(());
        }
        let dir = self.sessions.config_dir().to_owned();
        let id = session.header().id.clone();
        let project = session.header().cwd.clone();
        let change = finished.map_or(Mutation::Running, Mutation::Finished);
        tokio::task::spawn_blocking(move || unread(&dir, Some((&id, &project, change))).map(|_| ()))
            .await?
    }
}
