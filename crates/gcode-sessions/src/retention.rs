use crate::{
    invalid,
    projection::{millis, session_info},
    repository::{key, save, Storage},
    sqlite::Database,
    Repository, SessionSummary,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, ErrorKind, Read, Result, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

mod snapshots;

const DAY: i64 = 86_400_000;
const KEEP: usize = 5;
pub(super) type Stamp = (PathBuf, u64, SystemTime);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Archive,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub action: Action,
    pub days: u16,
}

impl Policy {
    fn cutoff(self, now: i64) -> Result<i64> {
        if !(1..=365).contains(&self.days) || now <= 0 {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "invalid retention policy",
            ));
        }
        Ok(now - i64::from(self.days) * DAY)
    }
}

pub struct Plan {
    policy: Policy,
    database: PathBuf,
    revision: Vec<u8>,
    recent: Vec<Stamp>,
    parents: HashMap<String, String>,
    children: HashMap<String, Vec<(String, PathBuf)>>,
    rows: Vec<SessionSummary>,
    proofs: HashMap<String, (usize, Vec<Stamp>)>,
}

impl Plan {
    pub fn candidates(&self) -> &[SessionSummary] {
        &self.rows
    }

    pub fn family_matches(
        &self,
        root: &SessionSummary,
        check: &(impl Fn(&str, &Path) -> bool + ?Sized),
    ) -> bool {
        if check(&root.id, &root.cwd) {
            return true;
        }
        let Some(first) = self.children.get(&root.id) else {
            return false;
        };
        let mut stack = first.iter().collect::<Vec<_>>();
        let mut seen = HashSet::new();
        while let Some((id, cwd)) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            if check(id, cwd) {
                return true;
            }
            if let Some(children) = self.children.get(id) {
                stack.extend(children);
            }
        }
        false
    }

    fn protects(&self, target: &str, protected: &HashSet<String>) -> bool {
        protected.iter().any(|id| {
            let mut seen = HashSet::new();
            let mut current = id;
            loop {
                if current == target {
                    return true;
                }
                if !seen.insert(current) {
                    return false;
                }
                let Some(parent) = self.parents.get(current) else {
                    return false;
                };
                current = parent;
            }
        })
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Status {
    Completed,
    Skipped,
    Failed,
    Uncertain,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    id: String,
    directory: PathBuf,
    action: Action,
    status: Status,
    #[serde(rename = "archivedAt", skip_serializing_if = "Option::is_none")]
    archived_at: Option<i64>,
    #[serde(rename = "indexCleaned", skip_serializing_if = "Option::is_none")]
    index_cleaned: Option<bool>,
}

impl Receipt {
    pub fn archived_at(&self) -> Option<i64> {
        self.archived_at
    }

    pub fn value(&self) -> Value {
        let mut row = json!({"id":self.id,"directory":self.directory,"action":self.action,"status":self.status});
        if self.index_cleaned == Some(false) {
            row["indexCleaned"] = false.into();
        }
        row
    }

    fn persist(mut self, path: &Path, status: Status) -> Result<Self> {
        self.status = status;
        save(path, &serde_json::to_vec(&self)?)?;
        Ok(self)
    }
}

fn system_owned(metadata: &Value) -> bool {
    let g = &metadata["gcode"];
    let nonempty = |v: &Value| v.as_str().is_some_and(|s| !s.is_empty());
    nonempty(&g["worker"]["parentSessionID"])
        || (g["assigned"]["from"] != "contact"
            && (nonempty(&g["assistant"]["assistantID"])
                || nonempty(&g["scheduledTask"]["taskID"])
                || nonempty(&g["smallModel"]["purpose"])
                || nonempty(&g["llm"]["purpose"])))
}

fn visible(row: &SessionSummary) -> bool {
    !row.archived
        && row.parent_id.is_none()
        && !system_owned(&row.metadata)
        && row.name != "smartfetch-secondary"
        && !["[Scheduled]", "[Assistant]", "[gcode-llm]"]
            .iter()
            .any(|s| row.name.starts_with(s))
}

fn shared(metadata: &Value) -> bool {
    [&metadata["share"], &metadata["gcode"]["share"]]
        .iter()
        .any(|s| !s.is_null() && **s != false && **s != "")
}

impl Storage {
    fn guard(&self) -> Result<File> {
        File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.authority)
    }

    pub(super) fn retention_guard(&self) -> Result<File> {
        let file = self.guard()?;
        file.lock()?;
        Ok(file)
    }

    // A child may attach to a different file from its parent. A writer lock on the parent alone cannot fence that change.
    pub(super) fn retention_change(&self) -> Result<File> {
        let mut file = self.retention_guard()?;
        file.write_all(crate::id()?.as_bytes())?;
        file.sync_data()?;
        Ok(file)
    }

    fn retention_read(&self) -> Result<(File, Vec<u8>)> {
        let mut file = self.guard()?;
        file.try_lock()?;
        let mut revision = Vec::new();
        file.read_to_end(&mut revision)?;
        Ok((file, revision))
    }
}

fn unchanged((path, size, time): &Stamp) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|m| m.is_file() && m.len() == *size && m.modified().ok() == Some(*time))
}

fn available(path: &Path) -> Result<bool> {
    match File::options()
        .read(true)
        .write(true)
        .open(path.with_extension("lock"))
    {
        Ok(file) => match file.try_lock() {
            Ok(()) => Ok(true),
            Err(fs::TryLockError::WouldBlock) => Ok(false),
            Err(e) => Err(e.into()),
        },
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

fn protect(ids: &mut HashSet<String>, parents: &HashMap<String, String>) {
    for id in ids.clone() {
        let mut current = &id;
        while let Some(parent) = parents.get(current) {
            if !ids.insert(parent.clone()) {
                break;
            }
            current = parent;
        }
    }
}

impl Repository {
    fn pinned_sessions(&self) -> Result<HashSet<String>> {
        Database::open(&self.database)?
            .exec("SELECT id FROM flags WHERE pinned>0")?
            .into_iter()
            .map(|raw| String::from_utf8(raw).map_err(|_| invalid("invalid pinned session")))
            .collect()
    }

    pub fn retention_plan(
        &self,
        policy: Policy,
        now: i64,
        protected: &HashSet<String>,
    ) -> Result<Plan> {
        let cutoff = policy.cutoff(now)?;
        let revision = self.retention_ready()?.1;
        let catalog = self.list_by_parent(None, None, "", 0..usize::MAX, None)?;
        if !catalog.errors.is_empty() || catalog.items.len() != catalog.total {
            return Err(invalid("incomplete session catalog"));
        }
        if cfg!(windows) && policy.action == Action::Delete {
            let mut ids = HashSet::new();
            if catalog
                .items
                .iter()
                .any(|row| !ids.insert(row.id.to_ascii_lowercase()))
            {
                return Err(invalid("ambiguous session snapshot owner"));
            }
        }
        let mut excluded = protected.clone();
        excluded.extend(self.pinned_sessions()?);
        let mut parents = HashMap::new();
        let mut children = HashMap::<String, Vec<_>>::new();
        let mut items = Vec::new();
        for row in catalog.items {
            if let Some(parent) = &row.parent_id {
                if policy.action == Action::Delete {
                    excluded.insert(parent.clone());
                } else {
                    children
                        .entry(parent.clone())
                        .or_default()
                        .push((row.id.clone(), row.cwd.clone()));
                }
                parents.insert(row.id.clone(), parent.clone());
            }
            if !visible(&row) && row.parent_id.is_none() {
                continue;
            }
            let updated = millis(&row.updated_at)?;
            if (updated < cutoff || row.parent_id.is_some())
                && !available(&self.retention_first(&row)?)?
            {
                excluded.insert(row.id.clone());
            }
            if row.parent_id.is_none() {
                items.push((updated, row))
            }
        }
        protect(&mut excluded, &parents);
        items.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
        let mut plan = Plan {
            policy,
            database: self.database.clone(),
            revision,
            recent: Vec::new(),
            parents,
            children,
            rows: Vec::new(),
            proofs: HashMap::new(),
        };
        for (index, (time, row)) in items.into_iter().enumerate() {
            if index < KEEP {
                plan.recent.extend(self.retention_files(&row)?);
            } else if time > 0
                && time < cutoff
                && !excluded.contains(&row.id)
                && !shared(&row.metadata)
            {
                let files = self.retention_files(&row)?;
                plan.proofs.insert(row.id.clone(), (plan.rows.len(), files));
                plan.rows.push(row);
            }
        }
        if self.retention_ready()?.1 != plan.revision {
            return Err(invalid("session protection changed during scan"));
        }
        Ok(plan)
    }

    fn retention_first(&self, row: &SessionSummary) -> Result<PathBuf> {
        self.retention_files(row)?
            .into_iter()
            .next()
            .map(|f| f.0)
            .ok_or_else(|| invalid("missing session path"))
    }
    fn receipt_path(&self, op: &str) -> Result<PathBuf> {
        if op.len() != 64
            || !op
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "invalid retention operation",
            ));
        }
        Ok(self
            .config_dir()
            .join("session-retention")
            .join(format!("{op}.json")))
    }

    pub fn retention_receipt(&self, op: &str) -> Result<Option<Receipt>> {
        let path = self.receipt_path(op)?;
        match fs::read(path) {
            Ok(raw) => Ok(Some(serde_json::from_slice(&raw)?)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn apply_retention(
        &self,
        op: &str,
        plan: &Plan,
        candidate: &SessionSummary,
        now: i64,
        protected: &HashSet<String>,
    ) -> Result<Receipt> {
        let path = self.receipt_path(op)?;
        let (_guard, revision) = self.retention_ready()?;
        let action = plan.policy.action;
        if let Some(receipt) = self.retention_receipt(op)? {
            if receipt.id != candidate.id
                || receipt.action != action
                || receipt.directory != candidate.cwd
            {
                return Err(invalid("retention operation conflict"));
            }
            return Ok(receipt);
        }
        if self.database != plan.database {
            return Err(invalid("retention repository mismatch"));
        }
        let (position, files) = plan
            .proofs
            .get(&candidate.id)
            .ok_or_else(|| invalid("unknown retention candidate"))?;
        if &plan.rows[*position] != candidate {
            return Err(invalid("retention candidate changed"));
        }
        fs::create_dir_all(path.parent().unwrap())?;
        let receipt = Receipt {
            id: candidate.id.clone(),
            directory: candidate.cwd.clone(),
            action,
            status: Status::Uncertain,
            archived_at: None,
            index_cleaned: None,
        };
        if revision != plan.revision
            || plan.protects(&candidate.id, protected)
            || plan.protects(&candidate.id, &self.pinned_sessions()?)
            || millis(&candidate.updated_at)? >= plan.policy.cutoff(now)?
            || !plan.recent.iter().all(unchanged)
            || !files.iter().all(unchanged)
        {
            return receipt.persist(&path, Status::Skipped);
        }
        let roots = self.data_roots();
        let mut paths = Vec::new();
        for (i, (file, _, _)) in files.iter().enumerate() {
            if key(file) != Some((candidate.id.as_str(), i))
                || file.extension().is_none_or(|ext| ext != "jsonl")
                || !roots
                    .iter()
                    .any(|root| file.parent() == Some(&root.join("sessions")))
            {
                return Err(invalid("invalid retention segment"));
            }
            paths.push(file.clone());
        }
        let mut session = match self.load_paths(&candidate.id, &paths, true) {
            Ok(s) => s,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::NotFound) => {
                return receipt.persist(&path, Status::Skipped)
            }
            Err(_) => return receipt.persist(&path, Status::Failed),
        };
        let info = session_info(&session)?;
        if !files.iter().all(unchanged)
            || session.header().cwd != candidate.cwd
            || info["time"]["updated"] != millis(&candidate.updated_at)?
            || !info["time"]["archived"].is_null()
            || !info["parentID"].is_null()
            || !info["revert"].is_null()
            || info["metadata"] != candidate.metadata
            || info["title"] != candidate.name
        {
            return receipt.persist(&path, Status::Skipped);
        }
        let mut intent = receipt.persist(&path, Status::Uncertain)?;
        if action == Action::Delete {
            return self.remove_session(op, &paths, intent);
        }
        if session.archive_at(now, Some(0)).is_err() {
            return Ok(intent);
        }
        intent.archived_at = Some(now);
        intent.persist(&path, Status::Completed)
    }

    fn retention_ready(&self) -> Result<(File, Vec<u8>)> {
        let authority = self.storage.retention_read()?;
        if self.pending_removal().try_exists()? {
            return Err(invalid("unresolved session removal"));
        }
        Ok(authority)
    }

    pub(super) fn ensure_new_owner(&self, id: &str) -> Result<()> {
        snapshots::vacant(&self.data_roots(), id)?;
        let pending = self.pending_removal();
        if pending.try_exists()? {
            let removal: Removal = serde_json::from_slice(&fs::read(pending)?)?;
            if removal
                .paths
                .iter()
                .any(|p| key(p).is_some_and(|(other, _)| other.eq_ignore_ascii_case(id)))
            {
                return Err(invalid("session removal unresolved"));
            }
        }
        Ok(())
    }

    fn pending_removal(&self) -> PathBuf {
        self.config_dir().join("session-retention/removal.json")
    }

    pub fn delete_local(&self, sid: &str, directory: &Path) -> Result<bool> {
        if !directory.is_absolute() {
            return Err(invalid("missing session directory"));
        }
        let (_guard, _) = self.retention_ready()?;
        let paths = self.parts(sid)?;
        let page = self.list_by_parent(None, None, "", 0..usize::MAX, None)?;
        if !page.errors.is_empty()
            || page
                .items
                .iter()
                .any(|r| r.id != sid && r.id.eq_ignore_ascii_case(sid))
        {
            return Err(invalid("ambiguous session snapshot owner"));
        }
        if page
            .items
            .iter()
            .any(|r| r.parent_id.as_deref() == Some(sid))
        {
            return Err(io::Error::new(
                ErrorKind::WouldBlock,
                "session still has children",
            ));
        }
        let session = self.load_paths(sid, &paths, true)?;
        if session.header().cwd != directory {
            return Err(invalid("session directory mismatch"));
        }
        let op = format!("{}{}", crate::id()?, crate::id()?);
        let path = self.receipt_path(&op)?;
        fs::create_dir_all(path.parent().unwrap())?;
        let intent = Receipt {
            id: sid.to_owned(),
            directory: directory.to_owned(),
            action: Action::Delete,
            status: Status::Uncertain,
            archived_at: None,
            index_cleaned: None,
        }
        .persist(&path, Status::Uncertain)?;
        let receipt = self.remove_session(&op, &paths, intent)?;
        if receipt.status != Status::Completed {
            return Err(io::Error::other("session removal failed"));
        }
        Ok(fs::remove_file(path).is_ok() && receipt.index_cleaned == Some(true))
    }

    pub fn finish_retention_deletions(
        &self,
        deleted: &mut HashSet<String>,
        index_failures: &mut HashSet<String>,
        cleanup: impl FnOnce(&HashSet<String>) -> Result<()>,
    ) -> Result<()> {
        self.with_session_catalog(|sessions| {
            // A restored receipt must never clear state belonging to a reused client ID.
            for row in sessions {
                deleted.remove(&row.id);
            }
            index_failures.retain(|id| deleted.contains(id) && self.forget_deleted(id).is_err());
            cleanup(deleted)
        })
    }

    pub fn with_session_catalog<T>(
        &self,
        work: impl FnOnce(&[SessionSummary]) -> Result<T>,
    ) -> Result<T> {
        let (_guard, _) = self.retention_ready()?;
        let page = self.list_by_parent(None, None, "", 0..usize::MAX, None)?;
        if !page.errors.is_empty() || page.items.len() != page.total {
            return Err(invalid("incomplete session catalog"));
        }
        work(&page.items)
    }

    fn remove_session(&self, op: &str, paths: &[PathBuf], intent: Receipt) -> Result<Receipt> {
        let pending = self.pending_removal();
        let removal = Removal {
            op: op.to_owned(),
            paths: paths.to_vec(),
            snapshots: match snapshots::prepare(&self.data_roots(), &intent.id, op) {
                Ok(paths) => paths,
                Err(_) => return intent.persist(&self.receipt_path(op)?, Status::Failed),
            },
        };
        for path in paths {
            if removal.staging(path).try_exists()? {
                return Err(invalid("unexpected session staging file"));
            }
        }
        save(&pending, &serde_json::to_vec(&removal)?)?;
        if snapshots::stage(&removal.snapshots, op).is_err() {
            return removal.finish(self, intent);
        }
        // Rename the head last. Until then the segment count prevents readers from loading an incomplete chain.
        for file in paths.iter().rev() {
            if fs::rename(file, removal.staging(file)).is_err() {
                break;
            }
        }
        removal.finish(self, intent)
    }

    pub(super) fn recover_retention(&self) -> Result<()> {
        let pending = self.pending_removal();
        if !pending.try_exists()? {
            return Ok(());
        }
        let (_guard, _) = self.storage.retention_read()?;
        if !pending.try_exists()? {
            return Ok(());
        }
        let removal: Removal = serde_json::from_slice(&fs::read(pending)?)?;
        let receipt = self
            .retention_receipt(&removal.op)?
            .ok_or_else(|| invalid("missing removal intent"))?;
        if receipt.action != Action::Delete || removal.paths.is_empty() {
            return Err(invalid("invalid removal intent"));
        }
        let roots = self.data_roots();
        for (i, file) in removal.paths.iter().enumerate() {
            if key(file) != Some((receipt.id.as_str(), i))
                || file.extension().is_none_or(|e| e != "jsonl")
                || !roots.iter().any(|root| {
                    file.parent() == Some(&root.join("sessions")) && root.join("sessions").is_dir()
                })
            {
                return Err(invalid("unavailable removal segment"));
            }
        }
        let lock = File::options()
            .write(true)
            .read(true)
            .open(removal.paths[0].with_extension("lock"))?;
        lock.try_lock()?;
        removal.finish(self, receipt)?;
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Removal {
    op: String,
    paths: Vec<PathBuf>,
    snapshots: Vec<PathBuf>,
}

impl Removal {
    fn staging(&self, path: &Path) -> PathBuf {
        path.with_extension(format!("{}.retiring", self.op))
    }

    fn finish(&self, repo: &Repository, mut intent: Receipt) -> Result<Receipt> {
        let first = &self.paths[0];
        let committed = !first.try_exists()?;
        let status = if committed {
            for path in &self.paths[1..] {
                if path.try_exists()? {
                    return Err(invalid("session segment reappeared"));
                }
            }
            snapshots::finish(
                &repo.data_roots(),
                &intent.id,
                &self.snapshots,
                &self.op,
                true,
            )?;
            for path in self.paths.iter().rev() {
                let staged = self.staging(path);
                if staged.try_exists()? {
                    fs::remove_file(staged)?;
                }
            }
            let tail = first.with_extension("segments");
            if self.paths.len() > 1 && tail.try_exists()? {
                fs::remove_file(tail)?;
            }
            intent.index_cleaned = Some(repo.forget_deleted(&intent.id).is_ok());
            Status::Completed
        } else {
            for path in &self.paths {
                let staged = self.staging(path);
                if staged.try_exists()? {
                    if path.try_exists()? {
                        return Err(invalid("conflicting session segment"));
                    }
                    fs::rename(staged, path)?;
                } else if !path.try_exists()? {
                    return Err(invalid("missing session segment"));
                }
            }
            snapshots::finish(
                &repo.data_roots(),
                &intent.id,
                &self.snapshots,
                &self.op,
                false,
            )?;
            Status::Failed
        };
        let receipt = intent.persist(&repo.receipt_path(&self.op)?, status)?;
        fs::remove_file(repo.pending_removal())?;
        Ok(receipt)
    }
}
