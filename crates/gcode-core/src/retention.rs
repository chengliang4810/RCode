use super::{lock, settings, Application};
use gcode_automation::{Scheduler, SessionPolicy, Status};
use gcode_sessions::retention::{Action, Plan, Policy};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Error, ErrorKind, Result},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

type Object = Map<String, Value>;
type Ids = HashSet<String>;
pub(super) const FIELDS: [&str; 3] = [
    "autoDeleteEnabled",
    "autoDeleteAfterDays",
    "sessionRetentionAction",
];
const DAY: i64 = 86_400_000;
const PLAN_TTL: Duration = Duration::from_secs(300);
const CLIENT_TTL: Duration = Duration::from_secs(60);

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidInput, "invalid retention request")
}
fn conflict() -> Error {
    Error::new(ErrorKind::WouldBlock, "refresh retention preview")
}
fn millis() -> Result<i64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(Error::other)?
        .as_millis() as i64)
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Preferences {
    enabled: bool,
    policy: Policy,
}

pub(super) fn preferences(data: &Object) -> Result<Preferences> {
    let enabled = match data.get("autoDeleteEnabled") {
        Some(v) => v.as_bool().ok_or_else(invalid)?,
        None => false,
    };
    let days = match data.get("autoDeleteAfterDays") {
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=365).contains(n))
            .ok_or_else(invalid)? as u16,
        None => 30,
    };
    let action = match data.get("sessionRetentionAction") {
        None => Action::Archive,
        Some(v) if v == "archive" => Action::Archive,
        Some(v) if v == "delete" => Action::Delete,
        _ => return Err(invalid()),
    };
    Ok(Preferences {
        enabled,
        policy: Policy { action, days },
    })
}

pub(super) fn stored(data: &Object) -> Result<Preferences> {
    match data.get("sessionRetention") {
        Some(value) => complete(value),
        None => preferences(&Object::new()),
    }
}

fn complete(value: &Value) -> Result<Preferences> {
    let fields = value.as_object().ok_or_else(invalid)?;
    if fields.len() != FIELDS.len() || !FIELDS.iter().all(|key| fields.contains_key(*key)) {
        return Err(invalid());
    }
    preferences(fields)
}

impl Preferences {
    pub(super) fn verify(self, expected: &Value) -> Result<()> {
        if self != complete(expected)? {
            return Err(conflict());
        }
        Ok(())
    }

    pub(super) fn expose(self, out: &mut Object) {
        out.insert("autoDeleteEnabled".into(), json!(self.enabled));
        out.insert("autoDeleteAfterDays".into(), json!(self.policy.days));
        out.insert("sessionRetentionAction".into(), json!(self.policy.action));
    }
}

struct Preview {
    id: String,
    created: Instant,
    settings: Preferences,
    plan: Plan,
    selected: Option<Ids>,
    saved_drafts: Ids,
    root: PathBuf,
}
impl Preview {
    fn includes(&self, id: &str) -> bool {
        !self.saved_drafts.contains(id) && self.selected.as_ref().is_none_or(|ids| ids.contains(id))
    }
}

type DraftCheck = dyn Fn(&str, &Path) -> bool + Send + Sync;

struct LocalDrafts {
    writes: &'static Mutex<()>,
    check: Box<DraftCheck>,
}

#[derive(Default)]
pub(super) struct State {
    local_drafts: OnceLock<LocalDrafts>,
    clients: Mutex<HashMap<String, (Instant, Ids)>>,
    previews: Mutex<HashMap<String, Preview>>,
}

fn id(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 256 && !s.contains(char::is_control))
        .ok_or_else(invalid)
}
fn ids(value: &Value) -> Result<Ids> {
    value
        .as_array()
        .filter(|a| a.len() <= 10_000)
        .ok_or_else(invalid)?
        .iter()
        .map(|v| id(v).map(str::to_owned))
        .collect()
}

impl State {
    fn protect(&self, body: &Value) -> Result<Value> {
        let owner = id(&body["ownerID"])?;
        let protected = ids(&body["protectedIDs"])?;
        let mut clients = lock(&self.clients)?;
        clients.retain(|_, (at, _)| at.elapsed() < CLIENT_TTL);
        if protected.is_empty() {
            clients.remove(owner);
        } else {
            if clients.len() >= 256 && !clients.contains_key(owner) {
                return Err(conflict());
            }
            clients.insert(owner.to_owned(), (Instant::now(), protected));
        }
        Ok(json!({"ok":true}))
    }
}

impl Application {
    pub fn register_retention_drafts(
        &self,
        writes: &'static Mutex<()>,
        check: impl Fn(&str, &Path) -> bool + Send + Sync + 'static,
    ) -> Result<()> {
        self.retention
            .local_drafts
            .set(LocalDrafts {
                writes,
                check: Box::new(check),
            })
            .map_err(|_| Error::other("retention draft reader already registered"))
    }

    fn retention_preferences(&self) -> Result<Preferences> {
        stored(&settings::read(&self.home.join(".gcode/settings.json"))?)
    }

    pub fn delete_session(
        &self,
        sid: &str,
        directory: &std::path::Path,
        cleanup: bool,
        emit: impl Fn(&str, Value),
    ) -> Result<Value> {
        // An explicit deletion may end a shell-only wait. Never cancel unrelated active work.
        if self.shell.active_session_ids()?.iter().any(|id| id == sid) {
            let session = self.sessions.snapshot(sid)?;
            if !directory.is_absolute() || session.header().cwd != directory {
                return Err(ErrorKind::InvalidInput.into());
            }
            if let Some(control) = self.running(sid)? {
                if !control.waiting_shell() {
                    return Err(Error::new(ErrorKind::WouldBlock, "session is in use"));
                }
                control.stop();
            }
            self.shell.stop_session(sid);
            let start = std::time::Instant::now();
            while self.running(sid)?.is_some()
                || self.shell.active_session_ids()?.iter().any(|id| id == sid)
            {
                if start.elapsed() > std::time::Duration::from_secs(3) {
                    return Err(ErrorKind::WouldBlock.into());
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        let scheduler = lock(&self.scheduler)?;
        let indexed = self.protected(&scheduler, &Ids::new(), false, |protected| {
            if protected.contains(sid) {
                return Err(Error::new(ErrorKind::WouldBlock, "session is in use"));
            }
            self.sessions.delete_local(sid, directory)
        })?;
        drop(scheduler);
        self.shell.forget_session(sid);
        let layout = self.forget_layout(sid).is_ok() && indexed;
        let tree = if cleanup {
            super::worktrees::release_session_tree(&self.sessions, directory).unwrap_or("retained")
        } else {
            "none"
        };
        let dir = directory.to_string_lossy();
        let created = millis()?;
        emit(
            &dir,
            json!({"id":gcode_sessions::new_message_id()?,"type":"gcode:session-index-changed","created":created,
            "properties":{"sessionID":sid,"directory":dir,"occurredAt":created,"deleted":true,"worktree":tree}}),
        );
        if cleanup {
            Ok(json!({"success":true,"id":sid,"worktree":tree,"layout":layout}))
        } else {
            Ok(json!(true))
        }
    }

    fn protected<T>(
        &self,
        scheduler: &Scheduler,
        supplied: &Ids,
        protect_viewed: bool,
        work: impl FnOnce(&mut Ids) -> Result<T>,
    ) -> Result<T> {
        let active = lock(&self.active)?;
        let drafts = lock(&self.drafts)?;
        let mut clients = lock(&self.retention.clients)?;
        clients.retain(|_, (at, _)| at.elapsed() < CLIENT_TTL);
        let mut protected = supplied.clone();
        for job in scheduler.jobs().values() {
            if let SessionPolicy::Continue(id) = &job.task.session {
                protected.insert(id.clone());
            }
        }
        protected.extend(
            scheduler
                .runs()
                .iter()
                .filter(|run| matches!(run.status, Status::Running | Status::Stopping))
                .filter_map(|run| run.session_id.clone()),
        );
        protected.extend(active.keys().cloned());
        protected.extend(self.shell.active_session_ids()?);
        for run in active.values() {
            protected.extend(run.children.keys().cloned());
        }
        protected.extend(
            drafts
                .iter()
                .filter(|(_, draft)| draft.pending())
                .map(|(sid, _)| sid.clone()),
        );
        if protect_viewed {
            for (_, ids) in clients.values() {
                protected.extend(ids.iter().cloned());
            }
        }
        work(&mut protected)
    }

    fn preview_retention(
        &self,
        prefs: Preferences,
        selected: Option<Ids>,
        supplied: &Ids,
    ) -> Result<Preview> {
        let protected = self.protected(&*lock(&self.scheduler)?, supplied, true, |all| {
            Ok(all.clone())
        })?;
        let root = self.sessions.data_dir();
        let plan = self
            .sessions
            .retention_plan(prefs.policy, millis()?, &protected)?;
        let saved_drafts = if let Some(local) = self.retention.local_drafts.get() {
            plan.candidates()
                .iter()
                .filter(|item| selected.as_ref().is_none_or(|ids| ids.contains(&item.id)))
                .filter(|item| plan.family_matches(item, local.check.as_ref()))
                .map(|item| item.id.clone())
                .collect()
        } else {
            Ids::new()
        };
        Ok(Preview {
            id: gcode_sessions::new_run_id()?,
            created: Instant::now(),
            settings: prefs,
            plan,
            selected,
            saved_drafts,
            root,
        })
    }

    fn retention_lock(&self) -> Result<File> {
        let path = self.home.join(".gcode/retention.lock");
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        file.try_lock()?;
        Ok(file)
    }

    pub fn retention_request(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        emit: impl Fn(&str, Value),
    ) -> Result<Value> {
        let action = path
            .split('?')
            .next()
            .and_then(|p| p.strip_prefix("/api/session/retention/"))
            .ok_or_else(invalid)?;
        if method == "POST" && action == "protect" {
            return self.retention.protect(body);
        }
        let _guard = self.retention_lock()?;
        let journal = self.retention_journal()?;
        match (method, action) {
            ("GET", "status") => Ok(status(&journal)),
            ("POST", "preview") => {
                let supplied = ids(&body["protectedIDs"])?;
                let selected = body.get("ids").map(ids).transpose()?;
                let prefs = self.retention_preferences()?;
                if let Some(expected) = body.get("expectedRetention") {
                    prefs.verify(expected)?;
                }
                let preview = self.preview_retention(prefs, selected, &supplied)?;
                let count = preview
                    .plan
                    .candidates()
                    .iter()
                    .filter(|item| preview.includes(&item.id))
                    .count();
                let mut result = status(&journal);
                result["count"] = json!(count);
                result["planID"] = json!(preview.id);
                result["action"] = json!(prefs.policy.action);
                let mut previews = lock(&self.retention.previews)?;
                previews.retain(|_, p| p.created.elapsed() < PLAN_TTL);
                if previews.len() >= 16 {
                    let oldest = previews
                        .values()
                        .min_by_key(|p| p.created)
                        .unwrap()
                        .id
                        .clone();
                    previews.remove(&oldest);
                }
                previews.insert(preview.id.clone(), preview);
                Ok(result)
            }
            ("POST", "run") => {
                let supplied = ids(&body["protectedIDs"])?;
                let key = id(&body["planID"])?;
                if journal.get("planID").and_then(Value::as_str) == Some(key) {
                    return Ok(status(&journal));
                }
                let preview = lock(&self.retention.previews)?
                    .remove(key)
                    .ok_or_else(conflict)?;
                if preview.created.elapsed() >= PLAN_TTL {
                    return Err(conflict());
                }
                self.apply_preview(preview, &supplied, journal, false, emit)
            }
            _ => Err(invalid()),
        }
    }

    pub fn check_retention(&self, emit: impl Fn(&str, Value)) -> Result<Option<Value>> {
        lock(&self.retention.previews)?.retain(|_, p| p.created.elapsed() < PLAN_TTL);
        let prefs = self.retention_preferences()?;
        if !prefs.enabled {
            return Ok(None);
        }
        let _guard = self.retention_lock()?;
        let journal = self.retention_journal()?;
        if let Some(at) = journal.get("lastAutoAt") {
            let last = at.as_i64().filter(|n| *n > 0).ok_or_else(invalid)?;
            if millis()?.saturating_sub(last) < DAY {
                return Ok(None);
            }
        }
        let protected = Ids::new();
        let preview = self.preview_retention(prefs, None, &protected)?;
        self.apply_preview(preview, &protected, journal, true, emit)
            .map(Some)
    }

    fn retention_journal(&self) -> Result<Object> {
        let path = self.home.join(".gcode/retention-state.json");
        let mut journal = settings::read(&path)?;
        if journal.is_empty() && !path.try_exists()? {
            return Ok(journal);
        }
        let plan = id(journal.get("planID").ok_or_else(invalid)?)?.to_owned();
        journal
            .get("lastRunAt")
            .and_then(Value::as_i64)
            .filter(|v| *v > 0)
            .ok_or_else(invalid)?;
        let rows = journal
            .get_mut("results")
            .and_then(Value::as_array_mut)
            .ok_or_else(invalid)?;
        let mut recovered = Ids::new();
        for row in rows.iter_mut() {
            let session = id(&row["id"])?;
            if !row["directory"].is_string()
                || !matches!(row["action"].as_str(), Some("archive" | "delete"))
                || !matches!(
                    row["status"].as_str(),
                    Some("uncertain" | "completed" | "skipped" | "failed")
                )
            {
                return Err(invalid());
            }
            if row["status"] == "uncertain" {
                let op = operation(&plan, session);
                if let Some(receipt) = self.sessions.retention_receipt(&op)? {
                    let value = receipt.value();
                    if value["id"] != session
                        || value["action"] != row["action"]
                        || value["directory"] != row["directory"]
                    {
                        return Err(invalid());
                    }
                    if value["action"] == "delete" && value["status"] == "completed" {
                        recovered.insert(session.to_owned());
                    }
                    *row = value;
                }
            }
        }
        if !recovered.is_empty() {
            self.finish_deleted_rows(rows, recovered);
            settings::write(&path, &journal)?;
        }
        Ok(journal)
    }

    fn finish_deleted_rows(&self, rows: &mut [Value], mut deleted: Ids) {
        if deleted.is_empty() {
            return;
        }
        let mut failures = rows
            .iter()
            .filter(|row| row["indexCleaned"] == false)
            .filter_map(|row| row["id"].as_str().map(str::to_owned))
            .collect();
        let layout = self
            .sessions
            .finish_retention_deletions(&mut deleted, &mut failures, |ids| self.forget_layouts(ids))
            .is_ok();
        for row in rows {
            if row["action"] != "delete" || row["status"] != "completed" {
                continue;
            }
            let Some(sid) = row["id"].as_str() else {
                continue;
            };
            let indexed = !failures.contains(sid);
            let cleaned = layout || !deleted.contains(sid);
            if indexed && cleaned {
                if let Some(fields) = row.as_object_mut() {
                    fields.remove("indexCleaned");
                }
                continue;
            }
            row["status"] = json!("uncertain");
            row["deletionConfirmed"] = true.into();
            row["indexCleaned"] = indexed.into();
            row["layoutCleaned"] = cleaned.into();
        }
    }

    fn ensure_policy(&self, preview: &Preview) -> Result<()> {
        if self.sessions.data_dir() != preview.root
            || self.retention_preferences()? != preview.settings
        {
            return Err(conflict());
        }
        Ok(())
    }

    fn apply_preview(
        &self,
        preview: Preview,
        supplied: &Ids,
        mut journal: Object,
        automatic: bool,
        emit: impl Fn(&str, Value),
    ) -> Result<Value> {
        let path = self.home.join(".gcode/retention-state.json");
        let action = preview.settings.policy.action;
        let candidates = || {
            preview
                .plan
                .candidates()
                .iter()
                .filter(|item| preview.includes(&item.id))
        };
        let results = candidates()
            .map(|item| {
                json!({
                    "id":item.id, "directory":item.cwd, "action":action, "status":"uncertain"
                })
            })
            .collect::<Vec<_>>();
        let start = millis()?;
        journal.insert("planID".into(), json!(preview.id));
        journal.insert("lastRunAt".into(), json!(start));
        if automatic {
            journal.insert("lastAutoAt".into(), json!(start));
        }
        journal.insert("results".into(), Value::Array(results));
        {
            let _settings = lock(&settings::WRITES)?;
            self.ensure_policy(&preview)?;
            settings::write(&path, &journal)?;
        }
        let rows = journal
            .get_mut("results")
            .and_then(Value::as_array_mut)
            .ok_or_else(invalid)?;
        let mut deleted = Ids::new();
        for (item, row) in candidates().zip(rows.iter_mut()) {
            let op = operation(&preview.id, &item.id);
            let receipt = {
                let scheduler = lock(&self.scheduler)?;
                let _settings = lock(&settings::WRITES)?;
                self.ensure_policy(&preview)?;
                self.protected(&scheduler, supplied, true, |protected| {
                    let local = self.retention.local_drafts.get();
                    let _writes = local.map(|drafts| lock(drafts.writes)).transpose()?;
                    if local.is_some_and(|drafts| {
                        preview.plan.family_matches(item, drafts.check.as_ref())
                    }) {
                        protected.insert(item.id.clone());
                    }
                    self.sessions
                        .apply_retention(&op, &preview.plan, item, millis()?, protected)
                })
            };
            let receipt = match receipt {
                Ok(receipt) => receipt,
                Err(_) => match self.sessions.retention_receipt(&op) {
                    Ok(Some(receipt)) => receipt,
                    Ok(None) => {
                        row["status"] = json!("failed");
                        continue;
                    }
                    Err(_) => continue,
                },
            };
            *row = receipt.value();
            if row["status"] != "completed" {
                continue;
            }
            let directory = item.cwd.to_string_lossy();
            let created = millis()?;
            let mut properties =
                json!({"sessionID":item.id,"directory":directory,"occurredAt":created});
            match action {
                Action::Delete => {
                    properties["deleted"] = json!(true);
                    deleted.insert(item.id.clone());
                }
                Action::Archive => {
                    if let Some(at) = receipt.archived_at() {
                        properties["archivedAt"] = json!(at);
                    }
                }
            }
            emit(
                &directory,
                json!({"id":op,"type":"gcode:session-index-changed","created":created,
                "properties":properties}),
            );
        }
        self.finish_deleted_rows(rows, deleted);
        settings::write(&path, &journal)?;
        Ok(status(&journal))
    }
}

fn operation(plan: &str, session: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(plan);
    digest.update([0]);
    digest.update(session);
    let mut key = String::with_capacity(64);
    for byte in digest.finalize() {
        use std::fmt::Write;
        write!(key, "{byte:02x}").unwrap();
    }
    key
}

fn status(journal: &Object) -> Value {
    json!({"lastRunAt":journal.get("lastRunAt"),"results":journal.get("results").cloned().unwrap_or_else(|| json!([]))})
}
