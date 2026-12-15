mod catalog;
pub mod compaction;
pub mod history;
mod native;
mod navigation;
mod paging;
pub use paging::{ContactHistory, ContactRow};
pub mod projection;
mod recovery;
mod repository;
pub mod retention;
mod sqlite;
pub mod usage;
pub use repository::{Page, Repository, SessionSummary};

use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, Result, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn id() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}

pub fn new_run_id() -> Result<String> {
    Ok(format!("run_{}", id()?))
}

pub fn new_message_id() -> Result<String> {
    Ok(format!("msg_{}", id()?))
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    #[serde(rename = "type")]
    kind: String,
    version: u8,
    pub id: String,
    pub cwd: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project_root: Option<PathBuf>,
    pub timestamp: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_session: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    segment: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub parent_id: Option<String>,
    pub timestamp: String,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Body {
    Message {
        message: Value,
    },
    ThinkingLevelChange {
        thinking_level: String,
    },
    ModelChange {
        provider: String,
        model_id: String,
    },
    SessionInfo {
        #[serde(default)]
        name: String,
    },
    Label {
        target_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    Compaction {
        summary: String,
        first_kept_entry_id: String,
        tokens_before: u64,
        #[serde(flatten)]
        extra: serde_json::Map<String, Value>,
    },
    Custom {
        custom_type: String,
        #[serde(default)]
        data: Value,
    },
}

const CURSOR: &str = "gcode.cursor";

#[derive(Default)]
struct Tree {
    staged: Option<String>,
    control_time: Option<String>,
    entries: Vec<Entry>,
    positions: HashMap<String, usize>,
    labels: HashMap<String, (usize, usize)>,
    leaf: Option<usize>,
}

impl Tree {
    fn position(&self, id: &str) -> Result<usize> {
        self.positions
            .get(id)
            .copied()
            .ok_or_else(|| invalid("unknown session entry"))
    }

    fn lookup(&self, id: Option<&str>) -> Result<Option<usize>> {
        id.map(|key| self.position(key)).transpose()
    }

    fn reply_end(&self, index: usize) -> usize {
        let reply = &self.entries[index];
        if !matches!(&reply.body, Body::Message { message } if message["role"] == "assistant") {
            return index;
        }
        let Some(charge) = self.entries.get(index + 1) else {
            return index;
        };
        if charge.parent_id.as_ref() != Some(&reply.id)
            || !matches!(&charge.body, Body::Custom { custom_type, data }
                if custom_type == "gcode.usage" && data["entry"] == reply.id)
        {
            return index;
        }
        let mut end = index + 1;
        if self.entries.get(index + 2).is_some_and(|next| {
            next.parent_id.as_ref() == Some(&charge.id)
                && matches!(&next.body, Body::Custom { custom_type, data }
                    if custom_type == "gcode.progress" && data.get("cancelledBy").is_none())
        }) {
            end += 1;
        }
        if self.entries.get(end + 1).is_some_and(|next| {
            next.parent_id.as_ref() == Some(&self.entries[end].id)
                && matches!(&next.body, Body::Custom { custom_type, data }
                    if custom_type == "gcode.goal" && data["status"].is_string())
        }) {
            end += 1;
        }
        end
    }

    fn check(&self, entry: &Entry) -> Result<()> {
        if entry.id.is_empty() || self.positions.contains_key(&entry.id) {
            return Err(invalid("empty or duplicate session entry ID"));
        }
        let parent = self.lookup(entry.parent_id.as_deref())?;
        match &entry.body {
            Body::Message { message } if message["role"].as_str().is_none() => {
                Err(invalid("missing message role"))
            }
            Body::Compaction {
                first_kept_entry_id,
                extra,
                ..
            } => {
                if extra.keys().any(|k| {
                    matches!(
                        k.as_str(),
                        "type"
                            | "id"
                            | "parentId"
                            | "timestamp"
                            | "summary"
                            | "tokensBefore"
                            | "firstKeptEntryId"
                    )
                }) {
                    return Err(invalid("reserved compaction field"));
                }
                if first_kept_entry_id != &entry.id
                    && !self
                        .path(parent)
                        .iter()
                        .any(|e| &e.id == first_kept_entry_id)
                {
                    return Err(invalid("compaction references another branch"));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn insert(&mut self, entry: Entry) {
        self.control_time = None;
        let index = self.entries.len();
        if let Body::Label { target_id, label } = &entry.body {
            if label.as_ref().is_some_and(|value| !value.is_empty()) {
                self.labels
                    .entry(target_id.clone())
                    .or_insert((index, index))
                    .1 = index;
            } else {
                self.labels.remove(target_id);
            }
        }
        self.positions.insert(entry.id.clone(), index);
        self.entries.push(entry);
        self.leaf = Some(index);
    }

    fn path(&self, leaf: Option<usize>) -> Vec<&Entry> {
        let mut entries: Vec<_> = std::iter::successors(leaf, |&i| {
            self.entries[i]
                .parent_id
                .as_ref()
                .map(|key| self.positions[key])
        })
        .map(|i| &self.entries[i])
        .collect();
        entries.reverse();
        entries
    }
}

pub struct Session {
    lock: Option<File>,
    first_path: PathBuf,
    storage: Option<repository::Storage>,
    file: File,
    path: PathBuf,
    header: Header,
    tree: Tree,
    length: u64,
}

fn line(writer: &mut impl Write, value: &impl Serialize) -> Result<()> {
    serde_json::to_writer(&mut *writer, value)?;
    writer.write_all(b"\n")
}

pub fn resolved_project(cwd: &Path) -> Result<PathBuf> {
    let root = cwd.canonicalize()?;
    #[cfg(windows)]
    if let Some(path) = root.to_str() {
        // Shells and project tools expect ordinary drive or UNC paths.
        let ordinary = if let Some(tail) = path.strip_prefix(r"\\?\UNC\") {
            Some(PathBuf::from(format!(r"\\{tail}")))
        } else {
            path.strip_prefix(r"\\?\")
                .filter(|s| s.as_bytes().get(1) == Some(&b':'))
                .map(PathBuf::from)
        };
        if let Some(path) = ordinary.filter(|p| p.canonicalize().is_ok_and(|p| p == root)) {
            return Ok(path);
        }
    }
    Ok(root)
}

impl Session {
    pub fn create(directory: &Path, cwd: &Path) -> Result<Self> {
        Self::write_new(directory, cwd, None, None)
    }

    fn write_new(
        directory: &Path,
        cwd: &Path,
        source: Option<(&Session, Option<usize>)>,
        client_id: Option<&str>,
    ) -> Result<Self> {
        fs::create_dir_all(directory)?;
        let project_root = match source {
            Some((session, _)) => session.project_root()?,
            None => resolved_project(cwd)?,
        };
        let header = Header {
            kind: "session".into(),
            version: 3,
            id: match client_id {
                Some(id) => id.to_owned(),
                None => format!("ses_{}", id()?),
            },
            cwd: cwd.to_owned(),
            project_root: (project_root != cwd).then_some(project_root),
            timestamp: now(),
            parent_session: source.map(|(session, _)| session.first_path.clone()),
            segment: None,
        };
        let path = directory.join(format!(
            "{}_{}.jsonl",
            header.timestamp.replace([':', '.'], "-"),
            header.id
        ));
        let staging = path.with_extension("partial");
        let mut file = File::create_new(&staging)?;
        let result = (|| {
            let mut output = io::BufWriter::new(&mut file);
            line(&mut output, &header)?;
            if let Some((session, leaf)) = source {
                session.write_branch(&mut output, leaf)?;
            }
            output.flush()?;
            drop(output);
            file.sync_all()?;
            drop(file);
            fs::rename(&staging, &path)
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(staging);
            return Err(error);
        }
        Self::open(&path)
    }

    pub fn open(path: &Path) -> Result<Self> {
        Self::open_parts(&[path.to_owned()], true)
    }

    fn open_parts(paths: &[PathBuf], writable: bool) -> Result<Self> {
        Self::read_parts(paths, writable, None, paging::metadata)
    }

    fn read_parts(
        paths: &[PathBuf],
        writable: bool,
        mut offsets: Option<&mut Vec<(usize, u64)>>,
        metadata: fn(&str) -> serde_json::Result<Entry>,
    ) -> Result<Self> {
        let first = paths
            .first()
            .ok_or_else(|| invalid("empty session chain"))?;
        let lock = if writable {
            let file = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(first.with_extension("lock"))?;
            file.try_lock()?;
            Some(file)
        } else {
            None
        };
        repository::check_tail(first, paths.len())?;
        let mut tree = Tree::default();
        let mut root: Option<Header> = None;
        for (index, path) in paths.iter().enumerate() {
            let last = index + 1 == paths.len();
            let mut file = File::options()
                .read(true)
                .write(last && writable)
                .open(path)?;
            let (header, newline) = Self::load(
                &mut file,
                &mut tree,
                index,
                offsets.as_deref_mut(),
                metadata,
            )?;
            if header.segment != (index > 0).then_some(index)
                || root.as_ref().is_some_and(|h| {
                    h.id != header.id
                        || h.cwd != header.cwd
                        || h.project_root != header.project_root
                        || h.timestamp != header.timestamp
                })
            {
                return Err(invalid("invalid session segment chain"));
            }
            if !last {
                root = Some(header);
                continue;
            }
            if !newline && writable {
                file.write_all(b"\n")?;
                file.sync_data()?;
            }
            let length = file.stream_position()?;
            return Ok(Self {
                lock,
                first_path: first.clone(),
                storage: None,
                file,
                path: path.clone(),
                header,
                tree,
                length,
            });
        }
        Err(invalid("empty session chain"))
    }

    fn load(
        file: &mut File,
        tree: &mut Tree,
        part: usize,
        mut offsets: Option<&mut Vec<(usize, u64)>>,
        metadata: fn(&str) -> serde_json::Result<Entry>,
    ) -> Result<(Header, bool)> {
        let mut input = BufReader::with_capacity(64 * 1024, file);
        let mut buffer = String::new();
        input.read_line(&mut buffer)?;
        let header: Header = serde_json::from_str(&buffer)?;
        if header.kind != "session" || header.version != 3 || header.id.is_empty() {
            return Err(invalid("unsupported session header"));
        }
        let mut newline = buffer.ends_with('\n');
        let mut number = 1;
        let mut offset = 0;
        loop {
            offset += buffer.len() as u64;
            buffer.clear();
            if input.read_line(&mut buffer)? == 0 {
                break;
            }
            number += 1;
            newline = buffer.ends_with('\n');
            let entry: Entry = if offsets.is_some() {
                metadata(&buffer)
            } else {
                serde_json::from_str(&buffer)
            }
            .map_err(|e| invalid(format!("session line {number}: {e}")))?;
            tree.check(&entry)?;
            if matches!(&entry.body, Body::Custom { custom_type, .. } if custom_type == CURSOR) {
                tree.leaf = tree.lookup(entry.parent_id.as_deref())?;
                tree.staged = None;
                tree.control_time = Some(entry.timestamp);
                continue;
            }
            if let Body::Custom { custom_type, data } = &entry.body {
                if custom_type == "gcode.revert" {
                    tree.staged = serde_json::from_value(data.clone())?;
                    tree.control_time = Some(entry.timestamp);
                    continue;
                }
            }
            if let Some(list) = offsets.as_deref_mut() {
                list.push((part, offset));
            }
            tree.insert(entry);
        }
        Ok((header, newline))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn header(&self) -> &Header {
        &self.header
    }
    pub fn project_root(&self) -> Result<PathBuf> {
        let root = resolved_project(&self.header.cwd)?;
        let bound = self
            .header
            .project_root
            .as_ref()
            .unwrap_or(&self.header.cwd);
        if root != *bound {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "session project directory has been redirected",
            ));
        }
        Ok(root)
    }
    pub fn entries(&self) -> &[Entry] {
        &self.tree.entries
    }
    pub fn branch(&self) -> Vec<&Entry> {
        self.tree.path(self.tree.leaf)
    }
    pub fn leaf(&self) -> Option<&Entry> {
        self.tree.leaf.map(|i| &self.tree.entries[i])
    }
    pub fn require_committed_history(&self) -> Result<()> {
        if self.tree.staged.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "session revert pending",
            ));
        }
        Ok(())
    }

    fn persist(&mut self, entry: &Entry) -> Result<()> {
        if self.lock.is_none() {
            return Err(invalid("read-only session snapshot"));
        }
        self.tree.check(entry)?;
        let storage = self.storage.clone();
        let directory = storage.as_ref().map(|s| s.directory()).transpose()?;
        if let Some(dir) = directory.as_deref() {
            if self.path.parent() != Some(dir) {
                self.rotate(dir)?;
            }
        }
        let mut bytes = Vec::new();
        line(&mut bytes, entry)?;
        if self.file.seek(SeekFrom::End(0))? != self.length {
            return Err(invalid("session changed externally"));
        }
        if let Err(error) = self
            .file
            .write_all(&bytes)
            .and_then(|_| self.file.sync_data())
        {
            self.file
                .set_len(self.length)
                .and_then(|_| self.file.sync_data())
                .map_err(|rollback| {
                    io::Error::other(format!(
                        "write failed: {error}, rollback failed: {rollback}"
                    ))
                })?;
            return Err(error);
        }
        self.length += bytes.len() as u64;
        Ok(())
    }

    fn persist_control(&mut self, entry: Entry) -> Result<()> {
        self.persist(&entry)?;
        self.tree.control_time = Some(entry.timestamp);
        Ok(())
    }

    pub fn append(&mut self, body: Body) -> Result<String> {
        self.append_with_id(body, id()?)
    }

    fn append_with_id(&mut self, body: Body, id: String) -> Result<String> {
        if matches!(&body, Body::Custom { custom_type, .. } if custom_type == CURSOR || custom_type=="gcode.revert")
        {
            return Err(invalid("reserved session cursor"));
        }
        let entry = Entry {
            id: id.clone(),
            parent_id: self.leaf().map(|e| e.id.clone()),
            timestamp: now(),
            body,
        };
        self.persist(&entry)?;
        self.tree.insert(entry);
        Ok(id)
    }

    pub fn append_message(&mut self, message: Value) -> Result<String> {
        self.append(Body::Message { message })
    }

    pub fn switch_to(&mut self, target: Option<&str>) -> Result<()> {
        let leaf = self.tree.lookup(target)?;
        if self.tree.leaf == leaf && self.tree.staged.is_none() {
            return Ok(());
        }
        self.persist_control(Entry {
            id: id()?,
            parent_id: target.map(str::to_owned),
            timestamp: now(),
            body: Body::Custom {
                custom_type: CURSOR.into(),
                data: Value::Null,
            },
        })?;
        self.tree.leaf = leaf;
        self.tree.staged = None;
        Ok(())
    }

    fn user_turn(&self, id: &str) -> Result<(Option<usize>, &Value)> {
        let entry = &self.tree.entries[self.tree.position(id)?];
        let Body::Message { message } = &entry.body else {
            return Err(invalid("expected a user message"));
        };
        if message["role"] != "user" {
            return Err(invalid("expected a user message"));
        }
        Ok((self.tree.lookup(entry.parent_id.as_deref())?, message))
    }

    fn active_user_turn(&self, id: &str) -> Result<(Option<usize>, &Value)> {
        let turn = self.user_turn(id)?;
        if !self.branch().iter().any(|e| e.id == id) {
            return Err(invalid("message outside current branch"));
        }
        Ok(turn)
    }

    pub fn revert_to(&mut self, id: &str) -> Result<Value> {
        let (parent, draft) = self.active_user_turn(id)?;
        let draft = draft.clone();
        let target = parent.map(|i| self.tree.entries[i].id.clone());
        self.switch_to(target.as_deref())?;
        Ok(draft)
    }

    fn write_branch(&self, writer: &mut impl Write, leaf: Option<usize>) -> Result<()> {
        use std::borrow::Cow;
        let path = self.tree.path(leaf);
        let current = self.metadata();
        let inherited = Self::inherited_project(current, &path)?;
        if let Some(entry) = &inherited {
            line(writer, entry)?;
        }
        let mut parent = inherited.as_ref().map(|entry| entry.id.as_str());
        let mut pending = Vec::new();
        let mut replacements = HashMap::new();
        let mut resolved = Vec::new();
        for entry in path {
            if matches!(entry.body, Body::Label { .. })
                || matches!(&entry.body, Body::Custom { custom_type, .. } if matches!(custom_type.as_str(), "gcode.archive" | "gcode.parent"))
            {
                pending.push(entry.id.as_str());
                continue;
            }
            for removed in pending.drain(..) {
                replacements.insert(removed, entry.id.as_str());
            }
            let mut item = Cow::Borrowed(entry);
            Self::detach_metadata(current, &mut item)?;
            if entry.parent_id.as_deref() != parent {
                item.to_mut().parent_id = parent.map(str::to_owned);
            }
            if matches!(entry.body, Body::Compaction { .. }) && !replacements.is_empty() {
                if let Body::Compaction {
                    first_kept_entry_id,
                    ..
                } = &mut item.to_mut().body
                {
                    if let Some(replacement) = replacements.get(first_kept_entry_id.as_str()) {
                        *first_kept_entry_id = (*replacement).to_owned();
                    }
                }
            }
            if let Some(label) = self.tree.labels.get(&entry.id) {
                resolved.push(*label);
            }
            parent = Some(entry.id.as_str());
            line(writer, item.as_ref())?;
        }
        let mut previous = parent.map(str::to_owned);
        resolved.sort_unstable();
        for (_, index) in resolved {
            let mut item = self.tree.entries[index].clone();
            item.id = id()?;
            item.parent_id = previous.replace(item.id.clone());
            line(writer, &item)?;
        }
        Ok(())
    }

    fn copy_path(&self, leaf: Option<usize>) -> Result<Self> {
        self.validate_tool_boundary(leaf)?;
        let _guard = self.storage.as_ref().map(|s| s.retention_guard()).transpose()?;
        if !self.path.try_exists()? {
            return Err(invalid("source session no longer exists"));
        }
        let original = self
            .path
            .parent()
            .ok_or_else(|| invalid("session directory missing"))?;
        let directory = self.storage.as_ref().map(|s| s.directory()).transpose()?;
        let mut copy = Self::write_new(
            directory.as_deref().unwrap_or(original),
            &self.header.cwd,
            Some((self, leaf)),
            None,
        )?;
        copy.storage = self.storage.clone();
        Ok(copy)
    }

    pub fn fork(&self, id: &str) -> Result<(Self, Value)> {
        let (parent, draft) = self.user_turn(id)?;
        Ok((self.copy_path(parent)?, draft.clone()))
    }

    pub fn fork_at(&self, id: &str) -> Result<Self> {
        let leaf = Some(self.tree.reply_end(self.tree.position(id)?));
        self.copy_path(leaf)
    }

    pub fn clone_branch(&self) -> Result<Self> {
        let leaf = match self.tree.staged.as_deref() {
            Some(id) => self.active_user_turn(id)?.0,
            None => self.tree.leaf,
        };
        let leaf = leaf.ok_or_else(|| invalid("nothing to clone"))?;
        self.copy_path(Some(leaf))
    }
}
