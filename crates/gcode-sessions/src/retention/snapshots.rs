use super::{fs, invalid, ErrorKind, Path, PathBuf, Result};

// Never recurse into user-controlled paths or interpret file names from a snapshot's contents.
fn direct(path: &Path, directory: bool) -> Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(invalid("unexpected snapshot reparse point"));
        }
    }
    if !(if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    }) {
        return Err(invalid("invalid snapshot entry"));
    }
    Ok(true)
}

fn inspect(dir: &Path, purge: bool) -> Result<()> {
    for turn in fs::read_dir(dir)? {
        let turn = turn?;
        let name = turn.file_name();
        let valid = name
            .to_str()
            .and_then(|s| s.strip_prefix("turn-")?.strip_suffix("-changes"))
            .is_some_and(|s| {
                !s.is_empty()
                    && s.len() <= 180
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            });
        let path = turn.path();
        if !valid || !direct(&path, true)? {
            return Err(invalid("unexpected snapshot directory"));
        }
        for file in fs::read_dir(&path)? {
            let file = file?;
            if !matches!(
                file.file_name().to_str(),
                Some("changes.json" | "paths.json" | "paths.pending" | "lock")
            ) || !direct(&file.path(), false)?
            {
                return Err(invalid("unexpected snapshot file"));
            }
            if purge {
                fs::remove_file(file.path())?;
            }
        }
        if purge {
            fs::remove_dir(path)?;
        }
    }
    if purge {
        fs::remove_dir(dir)?;
    }
    Ok(())
}

fn folder(root: &Path, id: &str) -> Result<Option<PathBuf>> {
    let parent = root.join("snapshots");
    if !direct(&parent, true)? {
        return Ok(None);
    }
    let path = parent.join(id);
    if !direct(&path, true)? {
        return Ok(None);
    }
    if path.canonicalize()? != root.canonicalize()?.join("snapshots").join(id) {
        return Err(invalid("snapshot owner mismatch"));
    }
    Ok(Some(path))
}

pub(super) fn vacant(roots: &[PathBuf], id: &str) -> Result<()> {
    for root in roots {
        if folder(root, id)?.is_some() {
            return Err(invalid("session has existing undo snapshots"));
        }
    }
    Ok(())
}

fn staged(dir: &Path, op: &str) -> PathBuf {
    dir.with_file_name(format!(".{op}.retiring"))
}

pub(super) fn prepare(roots: &[PathBuf], id: &str, op: &str) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for root in roots {
        let Some(dir) = folder(root, id)? else {
            continue;
        };
        if direct(&staged(&dir, op), true)? {
            return Err(invalid("snapshot staging conflict"));
        }
        inspect(&dir, false)?;
        paths.push(dir);
    }
    Ok(paths)
}

pub(super) fn stage(paths: &[PathBuf], op: &str) -> Result<()> {
    for dir in paths {
        fs::rename(dir, staged(dir, op))?;
    }
    Ok(())
}

pub(super) fn finish(
    roots: &[PathBuf],
    id: &str,
    paths: &[PathBuf],
    op: &str,
    committed: bool,
) -> Result<()> {
    for dir in paths {
        let root = roots
            .iter()
            .find(|root| root.join("snapshots").join(id) == *dir)
            .ok_or_else(|| invalid("invalid snapshot owner"))?;
        if !direct(&root.join("snapshots"), true)? {
            return Err(invalid("snapshot root unavailable"));
        }
        let pending = staged(dir, op);
        if !direct(&pending, true)? {
            if !committed && !direct(dir, true)? {
                return Err(invalid("snapshot data unavailable"));
            }
            continue;
        }
        if committed {
            inspect(&pending, true)?;
        } else {
            if direct(dir, true)? {
                return Err(invalid("snapshot recovery conflict"));
            }
            fs::rename(pending, dir)?;
        }
    }
    Ok(())
}
