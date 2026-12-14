use super::{field, git, invalid, read_status, run_git};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, ErrorKind, Result},
    path::{Path, PathBuf},
};

fn selection(value: &Value) -> Result<BTreeSet<&str>> {
    let mut paths = BTreeSet::new();
    for item in value.as_array().ok_or_else(|| invalid("missing paths"))? {
        let name = item.as_str().ok_or_else(|| invalid("invalid path"))?;
        if name.contains(['\0', '\n', '\r', '\\', ':'])
            || name
                .split('/')
                .any(|s| matches!(s, "" | "." | "..") || s.eq_ignore_ascii_case(".git"))
            || !paths.insert(name)
        {
            return Err(invalid("invalid or duplicate path"));
        }
    }
    if paths.is_empty() {
        return Err(invalid("empty selection"));
    }
    Ok(paths)
}

// Reserve Git's index lock throughout validation and commit. Git can refresh its private copy.
struct IndexLock(PathBuf);

impl IndexLock {
    fn acquire(root: &Path) -> Result<Self> {
        let git_dir = git(root, &["rev-parse", "--absolute-git-dir"])?;
        let dir = Path::new(git_dir.trim_end_matches(['\r', '\n']));
        let path = dir.join("index.lock");
        let mut file = File::create_new(&path)?;
        let lock = Self(path);
        let mut source = File::open(dir.join("index")).map_err(|e| match e.kind() {
            ErrorKind::NotFound => invalid("no staged files"),
            _ => e,
        })?;
        io::copy(&mut source, &mut file)?;
        Ok(lock)
    }
}
impl Drop for IndexLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(super) fn apply(dir: &Path, action: &str, body: &Value) -> Result<Value> {
    let commit = action == "commit";
    let mut selected = selection(&body[if commit { "files" } else { "paths" }])?;
    let message = if commit {
        let message = field(body, "message")?.trim();
        if message.is_empty()
            || message.contains('\0')
            || !body["stageFiles"].as_array().is_some_and(Vec::is_empty)
        {
            return Err(invalid("expected a commit message and empty stageFiles"));
        }
        Some(message)
    } else {
        None
    };
    let top = git(dir, &["rev-parse", "--show-toplevel"])?;
    let root = Path::new(top.trim_end_matches(['\r', '\n']));
    let lock = commit.then(|| IndexLock::acquire(root)).transpose()?;
    let status = read_status(root, "mode=light")?;
    let files = status["files"].as_array().ok_or(ErrorKind::InvalidData)?;
    let mut eligible = BTreeSet::new();
    let mut sources = Vec::new();
    for file in files {
        let index = field(file, "index")?;
        let name = field(file, "path")?;
        let matches = if action == "stage" {
            field(file, "working_dir")? != " "
        } else {
            !matches!(index, " " | "?" | "!")
        };
        if matches {
            eligible.insert(name);
            if action == "unstage" && index == "R" && selected.contains(name) {
                sources.push(field(file, "from")?);
            }
        }
    }
    if !selected.is_subset(&eligible) || commit && selected != eligible {
        return Err(invalid("selection no longer matches repository status"));
    }
    if let (Some(message), Some(lock)) = (message, lock) {
        run_git(root, &["commit", "-m", message], Some(&lock.0))?;
    } else {
        selected.extend(sources);
        if selected.iter().any(|name| root.join(name).is_dir()) {
            return Err(invalid("directory selection is unsupported"));
        }
        let mut args = if action == "stage" {
            vec!["add", "--"]
        } else {
            vec!["reset", "-q", "--"]
        };
        args.extend(selected);
        run_git(root, &args, None)?;
    }
    Ok(json!({"success":true}))
}
