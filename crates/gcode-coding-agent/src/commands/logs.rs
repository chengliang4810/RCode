use super::*;
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() || meta.is_symlink() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

impl ShellTasks {
    pub fn open(root: PathBuf) -> io::Result<Self> {
        private_dir(&root)?;
        let tasks = Self(Arc::new(Registry {
            root,
            history: Default::default(),
            waits: Default::default(),
            closed: Default::default(),
            changed: Default::default(),
            rows: Default::default(),
        }));
        tasks.collect_logs(true);
        Ok(tasks)
    }

    pub(super) fn log_path(&self, sid: &str, id: &str) -> io::Result<PathBuf> {
        if !safe_name(sid) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let dir = self.0.root.join(sid);
        private_dir(&dir)?;
        Ok(dir.join(format!("{id}.log")))
    }

    // Only touch files with generated run IDs. The registry lock excludes registration
    // while selecting victims. Never evict a live log or an undelivered completion.
    pub(super) fn prune_logs(&self) {
        self.collect_logs(false)
    }
    fn collect_logs(&self, restore: bool) {
        let Ok(dirs) = fs::read_dir(&self.0.root) else {
            return;
        };
        let mut files = Vec::new();
        for dir in dirs
            .flatten()
            .filter(|d| d.file_type().is_ok_and(|m| m.is_dir()))
        {
            let Ok(entries) = fs::read_dir(dir.path()) else {
                continue;
            };
            for file in entries.flatten() {
                let path = file.path();
                let Some(id) = path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_prefix("run_"))
                else {
                    continue;
                };
                if path.extension().is_none_or(|ext| ext != "log")
                    || id.len() != 32
                    || !id.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    continue;
                }
                let Ok(meta) = path.symlink_metadata() else {
                    continue;
                };
                if meta.is_file() {
                    files.push((
                        meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        meta.len(),
                        path,
                    ));
                }
            }
        }
        files.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        let mut bytes = 0;
        let rows = self.0.rows.lock().unwrap();
        for (at, size, path) in files {
            if rows.iter().any(|r| r.log == path && r.protected()) {
                continue;
            }
            bytes += size;
            if bytes > 256 * 1024 * 1024
                || at.elapsed().unwrap_or_default() > Duration::from_secs(7 * 86400)
            {
                let _ = fs::remove_file(path.with_extension("status"));
                let _ = fs::remove_file(path);
            } else if restore {
                let status = path.with_extension("status");
                if !status
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.len() < 4096)
                {
                    continue;
                }
                let Ok(data) = fs::read(status) else { continue };
                let Ok(mut v) = serde_json::from_slice::<Value>(&data) else {
                    continue;
                };
                if v["id"].as_str() != path.file_stem().and_then(|n| n.to_str())
                    || v["background"] != true
                {
                    continue;
                }
                v["logPath"] = json!(path);
                let sid = path
                    .parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_string();
                let mut history = self.0.history.lock().unwrap();
                let list = history.entry(sid).or_default();
                if list.len() < COMPLETED_LIMIT {
                    list.push(v)
                }
            }
        }
    }

    pub fn forget_session(&self, sid: &str) {
        if !safe_name(sid) {
            return;
        }
        self.0.history.lock().unwrap().remove(sid);
        self.0.rows.lock().unwrap().retain(|t| t.session != sid);
        let dir = self.0.root.join(sid);
        if !dir
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !m.is_symlink())
        {
            return;
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name
                    .to_str()
                    .and_then(|n| n.strip_prefix("run_"))
                    .and_then(|n| n.strip_suffix(".log").or_else(|| n.strip_suffix(".status")))
                    .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        let _ = fs::remove_dir(dir);
    }

    pub fn authorize_log(&self, sid: &str, path: &Path) -> io::Result<()> {
        let Ok(path) = path.canonicalize() else {
            return Ok(());
        };
        let root = self.0.root.canonicalize()?;
        if !path.starts_with(&root) {
            return Ok(());
        }
        if !path.is_file() || path.parent() != Some(root.join(sid).as_path()) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }
}

pub(super) fn task_name(id: &str) -> bool {
    id.strip_prefix("run_")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl ShellTasks {
    pub fn log_page(&self, sid: &str, id: &str, cursor: &str) -> io::Result<Value> {
        use std::io::{Read, Seek, SeekFrom};
        const PAGE: u64 = 64 * 1024;
        if !safe_name(sid) || !task_name(id) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let path = self.0.root.join(sid).join(format!("{id}.log"));
        if path.symlink_metadata()?.is_symlink()
            || !path.is_file()
            || path.parent().unwrap().symlink_metadata()?.is_symlink()
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.authorize_log(sid, &path)?;
        let running = self
            .find(sid, id)
            .is_some_and(|task| task.state.lock().unwrap().finished.is_none());
        let mut reader = fs::File::open(&path)?;
        let length = reader.metadata()?.len();
        let before = cursor
            .strip_prefix("before_")
            .map(|value| {
                value
                    .parse::<u64>()
                    .ok()
                    .filter(|n| *n <= length)
                    .ok_or(io::ErrorKind::InvalidInput)
            })
            .transpose()?;
        let start = if let Some(end) = before {
            end.saturating_sub(PAGE)
        } else if cursor == "tail" {
            length.saturating_sub(PAGE)
        } else {
            cursor
                .parse::<u64>()
                .ok()
                .filter(|n| *n <= length)
                .ok_or(io::ErrorKind::InvalidInput)?
        };
        reader.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        reader
            .take(PAGE.min(before.unwrap_or(length) - start))
            .read_to_end(&mut bytes)?;
        let mut skip = 0;
        if start > 0 {
            skip = bytes.iter().take_while(|b| **b & 0xc0 == 0x80).count();
        }
        let mut end = bytes.len();
        if let Err(e) = std::str::from_utf8(&bytes[skip..]) {
            if e.error_len().is_none() && (running || start + (end as u64) < length) {
                end = skip + e.valid_up_to();
            }
        }
        Ok(
            json!({"start":start+skip as u64,"next":start+end as u64,"length":length,"running":running,
            "text":String::from_utf8_lossy(&bytes[skip..end])}),
        )
    }
}

impl Task {
    pub(super) fn save_status(&self) {
        let s = self.state.lock().unwrap();
        if !s.background {
            return;
        }
        let mut status = self.snapshot(&s, false);
        drop(s);
        status.as_object_mut().unwrap().retain(|k, _| {
            matches!(
                k.as_str(),
                "id" | "callID" | "seconds" | "status" | "background" | "exitCode"
            )
        });
        if let Ok(file) = fs::File::create_new(self.log.with_extension("status")) {
            let _ = serde_json::to_writer(file, &status);
        }
    }
}

#[test]
fn pages_preserve_unicode_in_both_directions() -> io::Result<()> {
    let tasks = ShellTasks::default();
    let id = gcode_sessions::new_run_id().unwrap();
    let path = tasks.log_path("sid", &id)?;
    let text = "音".repeat(35000);
    fs::write(&path, &text)?;
    let tail = tasks.log_page("sid", &id, "tail")?;
    let prev = tasks.log_page("sid", &id, &format!("before_{}", tail["start"]))?;
    assert_eq!(
        prev["text"].as_str().unwrap().to_owned() + tail["text"].as_str().unwrap(),
        text
    );
    let first = tasks.log_page("sid", &id, "0")?;
    let next = tasks.log_page("sid", &id, &first["next"].to_string())?;
    assert_eq!(
        first["text"].as_str().unwrap().to_owned() + next["text"].as_str().unwrap(),
        text
    );
    assert!(tasks.authorize_log("other", &path).is_err());
    assert!(tasks.log_page("sid", "../bad", "0").is_err());
    tasks.forget_session("sid");
    assert!(!path.exists());
    fs::remove_dir(&tasks.0.root)
}
