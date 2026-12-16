use crate::sqlite::{quoted, Database};
use crate::{id, invalid, line, Body, Entry, Header, Session};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, File},
    io::{self, BufRead, BufReader, Result, Seek, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::SystemTime,
};

mod search;

const ARCHIVE: &str = "gcode.archive";

pub(super) fn archive_millis(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .filter(|v| (0..=8_640_000_000_000_000).contains(v))
}

pub(super) fn archive_time(data: &Value, timestamp: &str) -> Result<Option<i64>> {
    match data {
        Value::Bool(true) => crate::projection::millis(timestamp).map(Some),
        Value::Bool(false) => Ok(None),
        _ => archive_millis(data)
            .map(|at| (at != 0).then_some(at))
            .ok_or_else(|| invalid("invalid archive timestamp")),
    }
}

#[derive(Clone)]
pub(crate) struct Storage {
    live_replies: Arc<Mutex<HashMap<String, String>>>,
    pub(super) authority: PathBuf,
    roots: Arc<RwLock<Arc<[PathBuf]>>>,
    namespace: Option<&'static str>,
}
// Read snapshots (including cached pages) must not infer execution from missing results.
#[must_use]
pub struct LiveReply {
    storage: Option<Storage>,
    session: String,
    reply: String,
}

impl Drop for LiveReply {
    fn drop(&mut self) {
        if let Some(storage) = &self.storage {
            let mut replies = storage
                .live_replies
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if replies.get(&self.session) == Some(&self.reply) {
                replies.remove(&self.session);
            }
        }
    }
}

impl Session {
    pub fn track_tool_reply(&self, id: &str) -> LiveReply {
        let session = self.header.id.clone();
        if let Some(storage) = &self.storage {
            storage
                .live_replies
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(session.clone(), id.to_owned());
        }
        LiveReply {
            storage: self.storage.clone(),
            session,
            reply: id.to_owned(),
        }
    }

    pub(super) fn tool_reply_running(&self, id: &str) -> bool {
        self.storage.as_ref().is_some_and(|storage| {
            storage
                .live_replies
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&self.header.id)
                .is_some_and(|current| current == id)
        })
    }
}

impl Storage {
    fn scoped(&self, roots: Arc<[PathBuf]>) -> Arc<[PathBuf]> {
        match self.namespace {
            None => roots,
            Some(name) => roots.iter().map(|dir| dir.join(name)).collect(),
        }
    }

    pub(crate) fn directory(&self) -> Result<PathBuf> {
        let roots = self.roots()?;
        let directory = sessions(&roots[roots.len() - 1]);
        if self.namespace.is_some() && !directory.is_dir() {
            fs::create_dir_all(&directory)?;
        }
        Ok(directory)
    }

    pub(crate) fn roots(&self) -> Result<Arc<[PathBuf]>> {
        self.roots
            .read()
            .map(|p| self.scoped(p.clone()))
            .map_err(|_| io::Error::other("session path unavailable"))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub created_at: String,
    pub agent: String,
    pub model: Value,
    pub metadata: Value,
    pub parent_id: Option<String>,
    pub id: String,
    pub cwd: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_root: Option<PathBuf>,
    pub name: String,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<i64>,
    pub updated_at: String,
    pub path: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct Page {
    pub items: Vec<SessionSummary>,
    pub total: usize,
    pub errors: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Cached {
    charges: Vec<crate::usage::Charge>,
    #[serde(default)]
    invalid_usage: bool,
    files: Vec<(PathBuf, u64, SystemTime)>,
    #[serde(rename = "bound_branch_summary")]
    summary: SessionSummary,
}

pub struct Repository {
    pub(super) database: PathBuf,
    config: PathBuf,
    namespaces: Vec<&'static str>,
    pub(super) storage: Storage,
    index: Mutex<HashMap<String, Cached>>,
    search: Mutex<search::Documents>,
    pub(super) pages: Mutex<Option<Arc<crate::paging::Index>>>,
}

fn sessions(dir: &Path) -> PathBuf {
    dir.join("sessions")
}
fn initialize(root: &Path) -> Result<()> {
    let directory = sessions(root);
    fs::create_dir_all(&directory)?;
    probe_directory(&directory)
}

fn probe_directory(directory: &Path) -> Result<()> {
    let probe = directory.join(format!(".{}.check", id()?));
    drop(File::create_new(&probe)?);
    fs::remove_file(probe)
}

fn prepare_directory(path: &Path, private: bool) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(false);
    match builder.create(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        result => result?,
    }
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() {
        return Err(invalid("invalid data directory"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid("linked data directory"));
        }
    }
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o022 != 0 {
            return Err(invalid("unsafe data directory permissions"));
        }
    }
    #[cfg(not(unix))]
    let _ = private;
    probe_directory(path)
}

fn prepare_data(root: &Path, namespaces: &[&str]) -> Result<()> {
    prepare_directory(root, true)?;
    for name in [
        "sessions",
        "logs",
        "cache",
        "snapshots",
        "worktrees",
        "workspaces",
        "prompt-attachments",
        "temporary-prompt-attachments",
        "contact-attachments",
    ] {
        prepare_directory(&root.join(name), name == "logs")?;
    }
    for name in namespaces {
        let namespace = root.join(name);
        prepare_directory(&namespace, false)?;
        prepare_directory(&sessions(&namespace), false)?;
    }
    Ok(())
}

fn unique_roots(roots: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut positions = HashMap::new();
    let mut result = Vec::new();
    for root in roots {
        // Keep the original spelling for existing references and the last selection's order.
        let key = root.canonicalize().unwrap_or_else(|_| root.clone());
        let position = positions.entry(key).or_insert_with(|| result.len());
        let path = result
            .get_mut(*position)
            .and_then(Option::take)
            .unwrap_or(root);
        *position = result.len();
        result.push(Some(path));
    }
    result.into_iter().flatten().collect()
}

pub(super) fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let temp = path.with_extension(format!("{}.partial", id()?));
    let mut file = File::create_new(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[derive(Default)]
struct Segments {
    paths: BTreeMap<usize, PathBuf>,
    fingerprints: Vec<(PathBuf, u64, SystemTime)>,
    has_tail: bool,
}

pub(super) fn key(path: &Path) -> Option<(&str, usize)> {
    let stem = path.file_stem()?.to_str()?;
    let suffix = stem.split_once('_')?.1;
    let (id, n) = match suffix.split_once('.') {
        Some((id, s)) => (id, s.parse().ok()?),
        None => (suffix, 0),
    };
    valid_id(id).then_some((id, n))
}

pub(super) fn valid_id(id: &str) -> bool {
    (id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        || id.strip_prefix("ses_").is_some_and(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
}

impl Repository {
    pub fn open(config_dir: &Path) -> Result<Self> {
        let default = std::path::absolute(config_dir)?;
        let config = default.join("session-roots.json");
        let roots: Vec<PathBuf> = match fs::read(&config) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => vec![default],
            Err(e) => return Err(e),
        };
        let root = roots.last().ok_or_else(|| invalid("missing data root"))?;
        if roots.iter().any(|dir| !dir.is_absolute()) {
            return Err(invalid("relative data root"));
        }
        initialize(root)?;
        let database = config.with_file_name("session-index.sqlite3");
        let db = Database::open(&database)?;
        let mut cache = HashMap::new();
        for row in db.exec("SELECT value FROM summaries")? {
            if let Ok(cached) = serde_json::from_slice::<Cached>(&row) {
                if cached.summary.archived != cached.summary.archived_at.is_some() {
                    continue;
                }
                cache.insert(cached.summary.id.clone(), cached);
            }
        }
        let roots: Arc<[PathBuf]> = unique_roots(roots).into();
        let repository = Self {
            database,
            config: config.clone(),
            namespaces: Vec::new(),
            storage: Storage {
                live_replies: Default::default(),
                authority: config.with_file_name("session-retention-authority.lock"),
                roots: Arc::new(RwLock::new(roots)),
                namespace: None,
            },
            index: Mutex::new(cache),
            search: Mutex::default(),
            pages: Mutex::default(),
        };
        // A blocked recovery only disables retention. Unrelated sessions remain accessible.
        let _ = repository.recover_retention();
        Ok(repository)
    }

    pub fn config_dir(&self) -> &Path {
        self.config
            .parent()
            .expect("session-roots.json has a parent")
    }

    pub fn namespace(&mut self, name: &'static str) -> Result<Self> {
        if self.storage.namespace.is_some()
            || name.is_empty()
            || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err(invalid("invalid session namespace"));
        }
        let mut child = Self::open(&self.config_dir().join(name))?;
        child.storage = Storage {
            live_replies: Default::default(),
            authority: self.storage.authority.clone(),
            roots: self.storage.roots.clone(),
            namespace: Some(name),
        };
        initialize(&child.data_dir())?;
        if !self.namespaces.contains(&name) {
            self.namespaces.push(name);
        }
        Ok(child)
    }

    pub fn data_roots(&self) -> Arc<[PathBuf]> {
        let roots = self
            .storage
            .roots
            .read()
            .unwrap_or_else(|err| err.into_inner())
            .clone();
        self.storage.scoped(roots)
    }

    pub fn data_dir(&self) -> PathBuf {
        let roots = self.data_roots();
        roots[roots.len() - 1].clone()
    }

    pub fn set_data_dir(&self, dir: &Path) -> Result<()> {
        if self.storage.namespace.is_some() || !dir.is_absolute() {
            return Err(invalid("relative data root"));
        }
        let _guard = self.storage.retention_change()?;
        let dir = std::path::absolute(dir)?;
        fs::create_dir_all(&dir)?;
        dir.canonicalize()?;
        let mut current = self
            .storage
            .roots
            .write()
            .map_err(|_| io::Error::other("session path unavailable"))?;
        let roots = unique_roots(current.iter().cloned().chain([dir]));
        prepare_data(
            roots.last().ok_or_else(|| invalid("missing data root"))?,
            &self.namespaces,
        )?;
        if current.as_ref() == roots.as_slice() {
            return Ok(());
        }
        save(&self.config, &serde_json::to_vec(&roots)?)?;
        *current = roots.into();
        Ok(())
    }

    pub fn charges(&self) -> Result<Vec<crate::usage::Ledger>> {
        let page = self.list(None, false, "", 0, 0)?;
        if let Some(error) = page.errors.first() {
            return Err(invalid(error.clone()));
        }
        let index = self
            .index
            .lock()
            .map_err(|_| io::Error::other("session index unavailable"))?;
        if index.values().any(|row| row.invalid_usage) {
            return Err(invalid("invalid session usage data"));
        }
        Ok(index
            .values()
            .filter(|row| !row.charges.is_empty())
            .map(|row| crate::usage::Ledger {
                id: row.summary.id.clone(),
                created: row.summary.created_at.clone(),
                project: row.summary.cwd.to_string_lossy().into_owned(),
                charges: row.charges.clone(),
            })
            .collect())
    }

    pub fn create(&self, cwd: &Path) -> Result<Session> {
        let _guard = self.storage.retention_guard()?;
        if !cwd.is_dir() {
            return Err(invalid("missing project directory"));
        }
        let mut session = Session::create(&sessions(&self.data_dir()), &std::path::absolute(cwd)?)?;
        session.storage = Some(self.storage.clone());
        Ok(session)
    }

    fn discover(&self, selected: Option<&str>) -> (BTreeMap<String, Segments>, Vec<String>) {
        let mut found: BTreeMap<String, Segments> = BTreeMap::new();
        let mut errors = Vec::new();
        for root in self.data_roots().iter() {
            let entries = match fs::read_dir(sessions(root)) {
                Ok(entries) => entries,
                Err(e)
                    if self.storage.namespace.is_some() && e.kind() == io::ErrorKind::NotFound =>
                {
                    continue
                }
                Err(e) => {
                    errors.push(format!("{}: {e}", root.display()));
                    continue;
                }
            };
            for entry in entries {
                let item = match entry {
                    Ok(item) => item,
                    Err(e) => {
                        errors.push(e.to_string());
                        continue;
                    }
                };
                let path = item.path();
                if path.extension().is_some_and(|e| e == "segments") {
                    if let Some((id, _)) =
                        key(&path).filter(|(id, _)| selected.is_none_or(|s| s == *id))
                    {
                        found.entry(id.to_owned()).or_default().has_tail = true;
                    }
                    continue;
                }
                if path.extension().is_none_or(|e| e != "jsonl") {
                    continue;
                }
                if !item.file_type().is_ok_and(|t| t.is_file()) {
                    errors.push(format!("invalid session file {}", path.display()));
                    continue;
                }
                let Some((id, n)) = key(&path) else {
                    errors.push(format!("invalid session path {}", path.display()));
                    continue;
                };
                if selected.is_some_and(|s| s != id) {
                    continue;
                }
                let parts = found.entry(id.to_owned()).or_default();
                if selected.is_none() {
                    match item.metadata().and_then(|m| Ok((m.len(), m.modified()?))) {
                        Ok((size, time)) => parts.fingerprints.push((path.clone(), size, time)),
                        Err(e) => {
                            errors.push(format!("{id}: {e}"));
                            parts.paths.insert(usize::MAX, PathBuf::new());
                            continue;
                        }
                    }
                }
                if parts.paths.insert(n, path.clone()).is_some() {
                    errors.push(format!("duplicate segment {id}"));
                    parts.paths.insert(usize::MAX, PathBuf::new());
                }
            }
        }
        (found, errors)
    }

    pub(super) fn parts(&self, id: &str) -> Result<Vec<PathBuf>> {
        let (mut found, errors) = self.discover(Some(id));
        let parts = found.remove(id).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                errors
                    .first()
                    .map_or("session not found", String::as_str)
                    .to_owned(),
            )
        })?;
        validate(&parts)?;
        Ok(parts.paths.into_values().collect())
    }
    pub fn resolve(&self, id: &str) -> Result<PathBuf> {
        self.parts(id)?
            .pop()
            .ok_or_else(|| invalid("missing session"))
    }
    pub fn resume(&self, id: &str) -> Result<Session> {
        let mut session = self.load_session(id, true)?;
        self.recover_execution(&mut session)?;
        Ok(session)
    }
    pub(super) fn load_session(&self, id: &str, writable: bool) -> Result<Session> {
        self.load_paths(id, &self.parts(id)?, writable)
    }
    pub(super) fn load_paths(
        &self,
        id: &str,
        paths: &[PathBuf],
        writable: bool,
    ) -> Result<Session> {
        let mut session = Session::open_parts(paths, writable)?;
        if session.header.id != id {
            return Err(invalid("session ID mismatch"));
        }
        session.storage = Some(self.storage.clone());
        Ok(session)
    }
    pub fn rename(&self, id: &str, name: &str) -> Result<()> {
        self.resume(id)?.rename(name)
    }
    pub(super) fn retention_files(
        &self,
        row: &SessionSummary,
    ) -> Result<Vec<crate::retention::Stamp>> {
        let index = self
            .index
            .lock()
            .map_err(|_| invalid("session index unavailable"))?;
        let cached = index
            .get(&row.id)
            .filter(|c| c.summary == *row)
            .ok_or_else(|| invalid("session changed during retention scan"))?;
        let mut files = cached.files.clone();
        files.sort_unstable_by_key(|f| key(&f.0).map(|(_, n)| n));
        Ok(files)
    }
    pub(super) fn forget_deleted(&self, id: &str) -> Result<()> {
        self.search
            .lock()
            .map_err(|_| invalid("search cache unavailable"))?
            .forget(id);
        self.pages
            .lock()
            .map_err(|_| invalid("page cache unavailable"))?
            .take();
        let mut index = self
            .index
            .lock()
            .map_err(|_| invalid("session index unavailable"))?;
        let key = quoted(id);
        Database::open(&self.database)?.exec(&format!(
            "BEGIN IMMEDIATE;DELETE FROM flags WHERE id={key};DELETE FROM summaries WHERE id={key};COMMIT;"
        ))?;
        index.remove(id);
        Ok(())
    }

    pub fn archive(&self, id: &str, archived: bool) -> Result<()> {
        self.resume(id)?.archive(archived)
    }

    pub fn list(
        &self,
        cwd: Option<&Path>,
        archived: bool,
        query: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page> {
        self.list_by_parent(
            cwd,
            archived,
            query,
            offset..offset.saturating_add(limit),
            None,
        )
    }
    pub(super) fn list_by_parent(
        &self,
        cwd: Option<&Path>,
        archived: impl Into<Option<bool>>,
        query: &str,
        range: std::ops::Range<usize>,
        parent: Option<&str>,
    ) -> Result<Page> {
        let archived = archived.into();
        let offset = range.start;
        let limit = range.len();
        let (found, mut errors) = self.discover(None);
        let mut index = self
            .index
            .lock()
            .map_err(|_| io::Error::other("session index unavailable"))?;
        let mut updates = String::new();
        if errors.is_empty() {
            index.retain(|id, _| {
                if found.contains_key(id) {
                    return true;
                }
                updates.push_str(&format!("DELETE FROM summaries WHERE id={};", quoted(id)));
                false
            });
        }
        let mut items = Vec::new();
        let query = query.trim().to_lowercase();
        let cwd = cwd.map(std::path::absolute).transpose()?;
        for (id, parts) in found {
            let inspected = inspect(&id, parts, &query, &mut index, &mut updates);
            match inspected {
                Ok(Some(row))
                    if archived.is_none_or(|wanted| row.archived == wanted)
                        && parent
                            .is_none_or(|p| row.parent_id.as_deref().unwrap_or("null") == p)
                        && cwd.as_ref().is_none_or(|dir| dir == &row.cwd) =>
                {
                    items.push(row)
                }
                Ok(_) => {}
                Err(e) => errors.push(format!("{id}: {e}")),
            }
        }
        if !updates.is_empty() {
            if let Err(e) = Database::open(&self.database)
                .and_then(|db| db.exec(&format!("BEGIN IMMEDIATE;{updates}COMMIT;")))
            {
                index.clear();
                errors.push(e.to_string());
            }
        }
        drop(index);
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
        let total = items.len();
        Ok(Page {
            items: items.into_iter().skip(offset).take(limit).collect(),
            total,
            errors,
        })
    }
}

fn validate(parts: &Segments) -> Result<()> {
    if parts.paths.is_empty() || !parts.paths.keys().copied().eq(0..parts.paths.len()) {
        return Err(invalid("missing or duplicate session segment"));
    }
    if parts.has_tail {
        check_tail(&parts.paths[&0], parts.paths.len())?;
    }
    Ok(())
}

pub(super) fn check_tail(first: &Path, count: usize) -> Result<()> {
    let bytes = match fs::read(first.with_extension("segments")) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if serde_json::from_slice::<usize>(&bytes)? > count {
        return Err(invalid("latest session segment unavailable"));
    }
    Ok(())
}

pub(super) fn message_text(message: &Value) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    match &message["content"] {
        Value::String(text) => Cow::Borrowed(text),
        Value::Array(blocks) => {
            let mut texts = blocks
                .iter()
                .filter(|b| b["type"] == "text")
                .filter_map(|b| b["text"].as_str());
            let mut text = Cow::Borrowed(texts.next().unwrap_or_default());
            for part in texts {
                text.to_mut().push_str(part);
            }
            text
        }
        _ => Cow::Borrowed(""),
    }
}

#[derive(Default, Copy, Clone)]
struct BranchState {
    model: usize,
    title: usize,
    matched: bool,
}

fn inspect(
    id: &str,
    parts: Segments,
    query: &str,
    index: &mut HashMap<String, Cached>,
    updates: &mut String,
) -> Result<Option<SessionSummary>> {
    validate(&parts)?;
    let mut files = parts.fingerprints;
    files.sort_unstable();
    if let Some(cached) = index.get(id).filter(|item| item.files == files) {
        if query.is_empty() || cached.summary.name.to_lowercase().contains(query) {
            return Ok(Some(cached.summary.clone()));
        }
    }
    let mut row = None;
    let mut charges = Vec::new();
    let mut invalid_usage = false;
    let mut states = HashMap::<String, BranchState>::new();
    let mut selections = vec![Value::Null];
    let mut titles = vec![String::new()];
    let mut branch = BranchState::default();
    for (&i, path) in &parts.paths {
        let mut lines = BufReader::new(File::open(path)?).lines();
        let h: Header = serde_json::from_str(
            &lines
                .next()
                .ok_or_else(|| invalid("missing session header"))??,
        )?;
        if h.kind != "session" || h.version != 3 || h.id != id || h.segment != (i > 0).then_some(i)
        {
            return Err(invalid("invalid session header"));
        }
        let summary = row.get_or_insert_with(|| SessionSummary {
            created_at: h.timestamp.clone(),
            agent: String::new(),
            model: Value::Null,
            metadata: Value::Null,
            parent_id: None,
            id: id.into(),
            cwd: h.cwd.clone(),
            project_root: h.project_root.clone(),
            name: String::new(),
            archived: false,
            archived_at: None,
            updated_at: h.timestamp,
            path: path.clone(),
        });
        if summary.cwd != h.cwd || summary.project_root != h.project_root {
            return Err(invalid("project changed across segments"));
        }
        summary.path = path.clone();
        for line in lines {
            let entry: Entry = serde_json::from_str(&line?)?;
            summary.updated_at = entry.timestamp;
            let previous = entry
                .parent_id
                .as_ref()
                .and_then(|key| states.get(key))
                .copied()
                .unwrap_or_default();
            if branch.model != previous.model {
                summary.model.clone_from(&selections[previous.model]);
            }
            branch = previous;
            if matches!(
                entry.body,
                Body::ModelChange { .. } | Body::ThinkingLevelChange { .. }
            ) {
                crate::projection::update_selection(&mut summary.model, &entry.body);
                branch.model = selections.len();
                selections.push(summary.model.clone());
            }
            if let Body::Message { message } = &entry.body {
                let needs_title = branch.title == 0 && message["role"] == "user";
                let search = !query.is_empty()
                    && !branch.matched
                    && matches!(message["role"].as_str(), Some("user" | "assistant"));
                if needs_title || search {
                    let text = message_text(message);
                    if needs_title && !text.trim().is_empty() {
                        branch.title = titles.len();
                        titles.push(text.trim().chars().take(120).collect());
                    }
                    if search {
                        branch.matched = text.to_lowercase().contains(query);
                    }
                }
            }
            states.insert(entry.id.clone(), branch);
            match entry.body {
                Body::SessionInfo { name } => summary.name = name,
                Body::Custom { custom_type, data } if custom_type == "gcode.usage" => {
                    match crate::usage::Charge::read(
                        entry.id,
                        &summary.updated_at,
                        &summary.model,
                        data,
                    ) {
                        Ok(charge) => charges.push(charge),
                        Err(_) => invalid_usage = true,
                    }
                }
                Body::Custom { custom_type, data } if custom_type == "gcode.metadata" => {
                    summary.metadata = data
                }
                Body::Custom { custom_type, data }
                    if custom_type == "gcode.parent" && data["child"] == id =>
                {
                    summary.parent_id = data["parent"].as_str().map(str::to_owned);
                    summary.agent = data["agent"].as_str().unwrap_or_default().to_owned();
                }
                Body::Custom { custom_type, data } if custom_type == ARCHIVE => {
                    summary.archived_at = archive_time(&data, &summary.updated_at)?;
                    summary.archived = summary.archived_at.is_some();
                }
                _ => {}
            }
        }
    }
    let mut summary = row.ok_or_else(|| invalid("missing session"))?;
    if summary.updated_at < summary.created_at {
        summary.updated_at.clone_from(&summary.created_at);
    }
    if summary.name.is_empty() {
        summary.name = titles.swap_remove(branch.title);
    }
    let matches = query.is_empty() || branch.matched || summary.name.to_lowercase().contains(query);
    let cached = Cached {
        charges,
        invalid_usage,
        files,
        summary: summary.clone(),
    };
    if index.get(id).is_none_or(|item| item.files != cached.files) {
        updates.push_str(&format!(
            "INSERT OR REPLACE INTO summaries(id,value) VALUES({},{});",
            quoted(id),
            quoted(&serde_json::to_string(&cached)?)
        ));
        index.insert(id.into(), cached);
    }
    Ok(matches.then_some(summary))
}

impl Session {
    pub fn namespace(&self) -> Option<&'static str> {
        self.storage.as_ref().and_then(|storage| storage.namespace)
    }

    pub fn rename(&mut self, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(invalid("empty session title"));
        }
        self.append(Body::SessionInfo { name: name.into() })?;
        Ok(())
    }
    pub fn archive(&mut self, archived: bool) -> Result<()> {
        self.append_archive(Value::Bool(archived))
    }

    pub(super) fn archive_at(&mut self, at: i64, expected: Option<i64>) -> Result<()> {
        if let Some(expected) = expected {
            let current = self
                .entries()
                .iter()
                .rev()
                .find_map(|entry| match &entry.body {
                    Body::Custom { custom_type, data } if custom_type == ARCHIVE => {
                        Some(archive_time(data, &entry.timestamp))
                    }
                    _ => None,
                });
            if current.transpose()?.flatten().unwrap_or(0) != expected {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "session archive changed",
                ));
            }
        }
        self.append_archive(if at == 0 {
            Value::Bool(false)
        } else {
            at.into()
        })
    }

    fn append_archive(&mut self, data: Value) -> Result<()> {
        self.append(Body::Custom {
            custom_type: ARCHIVE.into(),
            data,
        })?;
        Ok(())
    }
    pub(crate) fn rotate(&mut self, directory: &Path) -> Result<()> {
        let n = self.header.segment.unwrap_or(0) + 1;
        let path = directory.join(format!("part_{}.{n}.jsonl", self.header.id));
        let mut header = serde_json::to_value(&self.header)?;
        header["segment"] = n.into();
        let mut bytes = Vec::new();
        line(&mut bytes, &header)?;
        let mut file = File::create_new(&path)?;
        let result = file
            .write_all(&bytes)
            .and_then(|_| file.sync_all())
            .and_then(|_| file.stream_position());
        let length = match result {
            Ok(length) => length,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&path);
                return Err(e);
            }
        };
        if let Err(error) = save(
            &self.first_path.with_extension("segments"),
            (n + 1).to_string().as_bytes(),
        ) {
            drop(file);
            fs::remove_file(&path)?;
            return Err(error);
        }
        self.file = file;
        self.path = path;
        self.header.segment = Some(n);
        self.length = length;
        Ok(())
    }
}
