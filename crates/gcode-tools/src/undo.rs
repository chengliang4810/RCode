use crate::{
    check, dispatch,
    files::{current, prepare, publish, write_checked, MUTATIONS},
    invalid,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

#[derive(Debug, Clone)]
pub struct TurnChanges {
    directory: PathBuf,
}
pub struct FileChange {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    before: Option<String>,
    after: String,
}
impl Snapshot {
    fn changed(&self) -> bool {
        self.before.as_ref() != Some(&self.after)
    }
}
#[derive(Serialize, Deserialize)]
struct Pending {
    path: PathBuf,
    prior: Option<String>,
}
#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum Phase {
    #[default]
    Recording,
    Writing(Pending),
    Undoing,
    Undone,
}

#[derive(Serialize, Deserialize, Default)]
struct Record {
    phase: Phase,
    files: BTreeMap<PathBuf, Snapshot>,
}

impl Record {
    fn paths(&self) -> Vec<PathBuf> {
        if matches!(self.phase, Phase::Undone) {
            return Vec::new();
        }
        self.files
            .iter()
            .filter(|(_, item)| item.changed())
            .map(|(path, _)| path.clone())
            .collect()
    }
}

fn conflict(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::WouldBlock,
        format!("file changed outside this turn: {}", path.display()),
    )
}

fn require_contents(path: &Path, expected: Option<&str>) -> io::Result<()> {
    let found = current(path)?;
    if expected
        .map(|s| STANDARD.decode(s))
        .transpose()
        .map_err(invalid)?
        != found
    {
        return Err(conflict(path));
    }
    Ok(())
}

fn restore(path: &Path, expected: Option<&str>, contents: Option<&str>) -> io::Result<()> {
    match contents {
        Some(value) => write_checked(
            path,
            &STANDARD.decode(value).map_err(invalid)?,
            &AtomicBool::new(false),
            expected.is_some(),
            || require_contents(path, expected),
        ),
        None => {
            require_contents(path, expected)?;
            let bytes = STANDARD
                .decode(expected.ok_or_else(|| conflict(path))?)
                .map_err(invalid)?;
            crate::staged::remove_checked(path, &bytes)
        }
    }
}

impl TurnChanges {
    pub fn find(roots: &[PathBuf], session_id: &str, turn_id: &str) -> io::Result<Option<Self>> {
        if session_id.is_empty()
            || !session_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(invalid("invalid session id"));
        }
        let relative = Self::directory(&Path::new("snapshots").join(session_id), turn_id)?;
        let mut found: Option<Self> = None;
        for root in roots.iter().rev() {
            let directory = root.join(&relative);
            match fs::symlink_metadata(directory.join("changes.json")) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
                Ok(meta) if !meta.is_file() => return Err(invalid("invalid snapshot file")),
                Ok(_) => {}
            }
            let directory = directory.canonicalize()?;
            if directory != root.canonicalize()?.join(&relative) {
                return Err(invalid("invalid snapshot directory"));
            }
            if found
                .as_ref()
                .is_some_and(|prior| prior.directory != directory)
            {
                return Err(invalid("ambiguous turn snapshots across data roots"));
            }
            found = Some(Self { directory });
        }
        Ok(found)
    }

    fn directory(root: &Path, turn_id: &str) -> io::Result<PathBuf> {
        if turn_id.is_empty()
            || turn_id.len() > 180
            || !turn_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return Err(invalid("invalid turn id"));
        }
        Ok(root.join(format!("turn-{turn_id}-changes")))
    }

    pub fn open(root: &Path, turn_id: &str) -> io::Result<Self> {
        let directory = Self::directory(root, turn_id)?;
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(&directory)?;
        if directory.is_symlink() {
            return Err(invalid("snapshot directory cannot be a symbolic link"));
        }
        Ok(Self {
            directory: directory.canonicalize()?,
        })
    }

    pub fn execute(
        &self,
        cwd: &Path,
        name: &str,
        args: &Value,
        cancelled: &AtomicBool,
        output: impl FnMut(&[u8]),
    ) -> Result<Value, String> {
        dispatch(cwd, name, args, cancelled, output, Some(self))
    }

    fn save_snapshot(&self, name: &str, content: &[u8], phase: &Phase) -> io::Result<()> {
        let dest = self.directory.join(name);
        let stop = AtomicBool::new(false);
        let context = |action: &str, e: io::Error| {
            let state = match phase {
                Phase::Recording => "recording",
                Phase::Writing(_) => "writing",
                Phase::Undoing => "undoing",
                Phase::Undone => "undone",
            };
            io::Error::new(e.kind(), format!("snapshot {state}: {action} {name}: {e}"))
        };
        let replace = dest.try_exists().map_err(|e| context("inspect", e))?;
        let staged = prepare(&dest, content, &stop, replace).map_err(|e| context("prepare", e))?;
        #[cfg(windows)]
        if replace && name == "changes.json" {
            return staged
                .replace_snapshot(&dest)
                .map_err(|e| context("replace", e));
        }
        publish(staged, &dest, content, &stop, replace, || Ok(()))
            .map_err(|e| context("publish", e))
    }

    fn pending_preview(&self) -> io::Result<bool> {
        match fs::symlink_metadata(self.directory.join("paths.pending")) {
            Ok(meta) if meta.is_file() => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
            Ok(_) => Err(invalid("invalid preview marker")),
        }
    }

    fn refresh_preview(&self, record: &Record) -> io::Result<()> {
        self.save_snapshot(
            "paths.json",
            &serde_json::to_vec(&record.paths())?,
            &record.phase,
        )?;
        fs::remove_file(self.directory.join("paths.pending"))
    }

    fn save(&self, record: &Record) -> io::Result<()> {
        if !self.pending_preview()? {
            File::create_new(self.directory.join("paths.pending"))?;
        }
        self.save_snapshot("changes.json", &serde_json::to_vec(record)?, &record.phase)?;
        if matches!(record.phase, Phase::Recording | Phase::Undone) {
            // The journal is committed. Keep the marker for a later reader if publication fails.
            let _ = self.refresh_preview(record);
        }
        Ok(())
    }

    pub fn preview(root: &Path, turn_id: &str) -> io::Result<Vec<PathBuf>> {
        let directory = Self::directory(root, turn_id)?;
        if directory.is_symlink() {
            return Err(invalid("invalid snapshot directory"));
        }
        Self { directory }.preview_paths()
    }

    pub fn preview_paths(&self) -> io::Result<Vec<PathBuf>> {
        if !self.pending_preview()? {
            if let Some(bytes) = current(&self.directory.join("paths.json"))? {
                return Ok(serde_json::from_slice(&bytes)?);
            }
            if !self.directory.join("changes.json").try_exists()? {
                return Ok(Vec::new());
            }
        }
        let (_guard, record) = self.load()?;
        if matches!(record.phase, Phase::Recording | Phase::Undone)
            && (self.pending_preview()? || !self.directory.join("paths.json").try_exists()?)
        {
            let _ = self.refresh_preview(&record);
        }
        Ok(record.paths())
    }

    pub fn contents(&self) -> io::Result<Vec<FileChange>> {
        let (_guard, record) = self.load()?;
        if matches!(record.phase, Phase::Undone) {
            return Ok(Vec::new());
        }
        record
            .files
            .into_iter()
            .filter(|(_, item)| item.changed())
            .map(|(path, item)| {
                let before = item
                    .before
                    .map(|s| STANDARD.decode(s))
                    .transpose()
                    .map_err(invalid)?;
                let after = STANDARD.decode(item.after).map_err(invalid)?;
                Ok(FileChange {
                    path,
                    before,
                    after,
                })
            })
            .collect()
    }

    fn load(&self) -> io::Result<(File, Record)> {
        let guard = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join("lock"))?;
        guard.lock()?;
        let mut record: Record = match current(&self.directory.join("changes.json"))? {
            Some(bytes) => serde_json::from_slice(&bytes)?,
            None => Record::default(),
        };
        if matches!(record.phase, Phase::Undone) {
            return Ok((guard, record));
        }
        for (path, item) in &record.files {
            if !item.changed() && !matches!(&record.phase, Phase::Writing(p) if p.path == *path) {
                continue;
            }
            if !path.is_absolute()
                || path.starts_with(&self.directory)
                || path.parent().and_then(|p| p.canonicalize().ok()).as_deref() != path.parent()
            {
                return Err(conflict(path));
            }
        }
        // A crash between replacing a file and publishing its new snapshot has two valid outcomes.
        if let Phase::Writing(pending) = &record.phase {
            let snapshot = record
                .files
                .get_mut(&pending.path)
                .ok_or_else(|| invalid("missing pending snapshot"))?;
            let actual = current(&pending.path)?.map(|bytes| STANDARD.encode(bytes));
            if actual.as_ref() != Some(&snapshot.after) {
                if actual != pending.prior {
                    return Err(conflict(&pending.path));
                }
                if snapshot.before == actual {
                    record.files.remove(&pending.path);
                } else {
                    snapshot.after = actual.ok_or_else(|| conflict(&pending.path))?;
                }
            }
            record.phase = Phase::Recording;
            self.save(&record)?;
        }
        Ok((guard, record))
    }

    pub fn paths(&self) -> io::Result<Vec<PathBuf>> {
        let (_guard, record) = self.load()?;
        Ok(record.paths())
    }

    pub(crate) fn apply(
        &self,
        path: &Path,
        before: Option<Vec<u8>>,
        after: &[u8],
        stop: &AtomicBool,
    ) -> io::Result<()> {
        if path.starts_with(&self.directory) {
            return Err(invalid("cannot overwrite turn metadata"));
        }
        let staged = (before.as_deref() != Some(after))
            .then(|| prepare(path, after, stop, before.is_some()))
            .transpose()?;
        let prior = before.map(|bytes| STANDARD.encode(bytes));
        let next = STANDARD.encode(after);
        // Keep only the recoverable publication under the turn's journal lock.
        let (_guard, mut record) = self.load()?;
        if !matches!(record.phase, Phase::Recording) {
            return Err(invalid("turn closed for edits"));
        }
        if let Some(last) = record.files.get(path) {
            if Some(&last.after) != prior.as_ref() {
                return Err(conflict(path));
            }
        }
        let Some(staged) = staged else {
            return Ok(());
        };
        let snapshot = record
            .files
            .entry(path.to_owned())
            .or_insert_with(|| Snapshot {
                before: prior.clone(),
                after: String::new(),
            });
        snapshot.after = next;
        record.phase = Phase::Writing(Pending {
            path: path.to_owned(),
            prior: prior.clone(),
        });
        check(stop)?;
        self.save(&record)?;
        publish(staged, path, after, stop, prior.is_some(), || {
            require_contents(path, prior.as_deref())
        })?;
        record.phase = Phase::Recording;
        self.save(&record).map_err(|e| {
            io::Error::other(format!(
                "file written but snapshot finalization failed: {e}"
            ))
        })
    }

    pub fn undo(&self) -> io::Result<Vec<PathBuf>> {
        let _exclusive = MUTATIONS
            .write()
            .map_err(|_| io::Error::other("writer unavailable"))?;
        let (_guard, mut record) = self.load()?;
        if matches!(record.phase, Phase::Undone) {
            return Ok(Vec::new());
        }
        record.files.retain(|_, item| item.changed());
        let mut pending = Vec::new();
        for (path, snapshot) in &record.files {
            let actual = current(path)?.map(|bytes| STANDARD.encode(bytes));
            if matches!(record.phase, Phase::Undoing) && actual == snapshot.before {
                continue;
            }
            if actual.as_ref() != Some(&snapshot.after) {
                return Err(conflict(path));
            }
            if let Some(before) = &snapshot.before {
                STANDARD.decode(before).map_err(invalid)?;
            }
            pending.push(path.clone());
        }
        if record.files.is_empty() {
            return Ok(Vec::new());
        }
        record.phase = Phase::Undoing;
        self.save(&record)?;
        for (i, path) in pending.iter().enumerate() {
            let item = &record.files[path];
            let result = restore(path, Some(&item.after), item.before.as_deref());
            if let Err(e) = result {
                let mut errors = vec![format!("undo failed for {}: {e}", path.display())];
                for previous in pending[..i].iter().rev() {
                    let saved = &record.files[previous];
                    if let Err(e) = restore(previous, saved.before.as_deref(), Some(&saved.after)) {
                        errors.push(format!("rollback failed for {}: {e}", previous.display()));
                    }
                }
                return Err(io::Error::other(errors.join("\n")));
            }
        }
        record.phase = Phase::Undone;
        self.save(&record)?;
        Ok(record.files.into_keys().collect())
    }
}
