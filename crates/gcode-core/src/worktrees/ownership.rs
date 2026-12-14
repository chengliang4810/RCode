use super::{folder, git_bytes, Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Error, ErrorKind, Result, Write},
    path::{Path, PathBuf},
};

const REGISTRY: &str = ".gcode-owners";
const MARK: &str = "gcode-worktree-owner";

fn denied() -> Error {
    ErrorKind::PermissionDenied.into()
}

pub(super) fn home(root: &Path, primary: &Path) -> Result<PathBuf> {
    let digest = Sha256::digest(primary.canonicalize()?.to_string_lossy().as_bytes());
    let mut key = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        write!(key, "{byte:02x}").unwrap();
    }
    Ok(root.join("worktrees").join(key))
}

fn ensure_dir(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => (),
        result => result?,
    }
    if path.canonicalize()? != path {
        return Err(denied());
    }
    Ok(())
}

fn read(path: &Path, limit: u64) -> Result<String> {
    let meta = fs::symlink_metadata(path).map_err(|_| denied())?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > limit {
        return Err(denied());
    }
    fs::read_to_string(path)
}

fn linked_dir(dir: &Path) -> Result<PathBuf> {
    let link = read(&dir.join(".git"), 32_768)?;
    let target = link.strip_prefix("gitdir: ").ok_or_else(denied)?;
    dir.join(target.trim_end_matches(['\r', '\n'])).canonicalize()
}

fn registration(primary: &Path, tree: &Path) -> Result<(PathBuf, PathBuf)> {
    let name = tree
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(denied)?;
    let registry = tree.parent().ok_or_else(denied)?.join(REGISTRY);
    let link = tree.join(".git");
    let directory = linked_dir(tree)?;
    let git = primary.join(".git");
    let admin = if git.is_dir() {
        git.canonicalize()?
    } else {
        linked_dir(primary)?
    };
    let expected = admin.join("worktrees");
    if directory.parent() != Some(expected.as_path()) {
        return Err(denied());
    }
    let back = read(&directory.join("gitdir"), 32_768)?;
    let back = directory.join(back.trim_end_matches(['\r', '\n']));
    if back.canonicalize()? != link.canonicalize()? {
        return Err(denied());
    }
    Ok((
        registry.join(format!("owner-{}-", folder(name)?)),
        directory.join(MARK),
    ))
}

pub(super) fn record(primary: &Path, tree: &Path) -> Result<()> {
    let (mut record, mark) = registration(primary, tree)?;
    let token = gcode_sessions::new_message_id()?;
    let mut file = File::create_new(mark)?;
    file.write_all(token.as_bytes())?;
    file.sync_all()?;
    record.as_mut_os_string().push(&token);
    let mut file = File::create_new(record)?;
    file.write_all(token.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

pub(super) fn prepare(root: &Path, primary: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let base = home(&root, primary)?;
    ensure_dir(&root.join("worktrees"))?;
    ensure_dir(&base)?;
    ensure_dir(&base.join(REGISTRY))
}

pub(super) fn verify(roots: &[PathBuf], primary: &Path, tree: &Path) -> Result<PathBuf> {
    let target = tree.canonicalize()?;
    let parent = target.parent().ok_or_else(denied)?;
    let relative = home(Path::new(""), primary)?;
    if !roots
        .iter()
        .filter_map(|r| r.canonicalize().ok())
        .any(|r| r.join(&relative) == parent)
        || tree.parent().ok_or_else(denied)?.canonicalize()? != parent
        || parent.join(REGISTRY).canonicalize().map_err(|_| denied())? != parent.join(REGISTRY)
    {
        return Err(denied());
    }
    let (mut record, mark) = registration(primary, &target)?;
    let token = read(&mark, 128)?;
    if !token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(denied());
    }
    record.as_mut_os_string().push(&token);
    if read(&record, 128)? != token {
        return Err(denied());
    }
    Ok(record)
}

pub(super) fn clean(tree: &Path) -> Result<bool> {
    let status = git_bytes(
        tree,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
            "--ignore-submodules=none",
        ],
    )?;
    if !status.is_empty() {
        return Ok(false);
    }
    // Git status can hide modified paths with assume-unchanged or skip-worktree.
    let flags = git_bytes(tree, &["ls-files", "-v", "-z"])?;
    Ok(flags
        .split(|&b| b == 0)
        .all(|entry| entry.is_empty() || entry.starts_with(b"H ")))
}
