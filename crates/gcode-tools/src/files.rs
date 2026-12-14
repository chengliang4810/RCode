use super::{check, invalid, picture, Edit, MAX_BYTES};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex, RwLock,
    },
};

pub fn read(path: &Path, offset: usize, limit: usize, stop: &AtomicBool) -> io::Result<Value> {
    if offset == 0 || limit == 0 {
        return Err(invalid("offset and limit start at 1"));
    }
    let mut reader = BufReader::new(File::open(path)?);
    if picture::is_image(reader.fill_buf()?) {
        return picture::read(reader, stop);
    }
    for i in 1..offset {
        check(stop)?;
        if reader.skip_until(b'\n')? == 0 {
            return Err(invalid(format!("offset exceeds file length ({i})")));
        }
    }
    let mut bytes = Vec::new();
    let mut count = 0;
    let mut split = false;
    while count < limit {
        check(stop)?;
        let size = reader
            .by_ref()
            .take((MAX_BYTES + 1 - bytes.len()) as u64)
            .read_until(b'\n', &mut bytes)?;
        if size == 0 {
            break;
        }
        if bytes.len() > MAX_BYTES {
            bytes.truncate(bytes.len() - size);
            if count == 0 {
                return Err(invalid(
                    "line exceeds 50 KiB; read a slice with the command tool",
                ));
            }
            split = true;
            break;
        }
        count += 1;
    }
    if offset > 1 && count == 0 {
        return Err(invalid("offset exceeds file length"));
    }
    if bytes.contains(&0) {
        return Err(invalid("binary file"));
    }
    let mut text = String::from_utf8(bytes).map_err(invalid)?;
    let more = split || !reader.fill_buf()?.is_empty();
    if more {
        text.push_str(&format!("\n[Continue with offset={}]", offset + count))
    }
    Ok(json!({"text":text,"details":{"truncated":more,"lines":count}}))
}

pub enum Change {
    Write(String),
    Edit(Vec<Edit>),
}

pub(crate) static MUTATIONS: RwLock<()> = RwLock::new(());

pub fn update(
    path: PathBuf,
    change: Change,
    stop: &AtomicBool,
    turn: Option<&crate::TurnChanges>,
) -> io::Result<Value> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    static WRITES: [Mutex<()>; 256] = [const { Mutex::new(()) }; 256];
    check(stop)?;
    let _running = MUTATIONS
        .read()
        .map_err(|_| io::Error::other("writer unavailable"))?;
    if matches!(change, Change::Write(_)) {
        fs::create_dir_all(path.parent().ok_or_else(|| invalid("invalid path"))?)?;
    }
    let dest = match path.canonicalize() {
        Ok(path) => path,
        Err(err) if err.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            let name = path
                .file_name()
                .ok_or_else(|| invalid("invalid file name"))?;
            path.parent()
                .ok_or_else(|| invalid("invalid path"))?
                .canonicalize()?
                .join(name)
        }
        Err(err) => return Err(err),
    };
    let mut key = DefaultHasher::new();
    dest.to_string_lossy().to_lowercase().hash(&mut key);
    let _guard = WRITES[key.finish() as usize % WRITES.len()]
        .lock()
        .map_err(|_| io::Error::other("writer unavailable"))?;
    check(stop)?;
    let prior = if turn.is_some() || matches!(change, Change::Edit(_)) {
        current(&dest)?
    } else {
        None
    };
    let (content, details) = match change {
        Change::Write(text) => (text, json!({})),
        Change::Edit(edits) => replace(
            String::from_utf8(
                prior
                    .clone()
                    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing file"))?,
            )
            .map_err(invalid)?,
            edits,
        )?,
    };
    if let Some(changes) = turn {
        changes.apply(&dest, prior, content.as_bytes(), stop)?;
    } else {
        write_atomic(&dest, content.as_bytes(), stop)?;
    }
    Ok(
        json!({"text":format!("Wrote {} bytes to {}",content.len(),dest.display()),"details":details}),
    )
}

pub(crate) fn current(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => fs::read(path).map(Some),
        Ok(_) => Err(invalid(format!("not a regular file: {}", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn write_atomic(dest: &Path, content: &[u8], stop: &AtomicBool) -> io::Result<()> {
    write_checked(dest, content, stop, || Ok(()))
}

pub(crate) fn write_checked(
    dest: &Path,
    content: &[u8],
    stop: &AtomicBool,
    validate: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let parent = dest.parent().ok_or_else(|| invalid("invalid path"))?;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let temp = parent.join(format!(
        ".gcode-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut staged = File::create_new(&temp)?;
    let result = (|| {
        if let Ok(metadata) = dest.metadata() {
            staged.set_permissions(metadata.permissions())?;
        }
        staged.write_all(content)?;
        staged.sync_data()?;
        drop(staged);
        validate()?;
        check(stop)?;
        fs::rename(&temp, dest)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    Ok(())
}

fn replace(mut content: String, edits: Vec<Edit>) -> io::Result<(String, Value)> {
    if edits.is_empty() {
        return Err(invalid("empty edits"));
    }
    let mut changes = Vec::new();
    let mut details = Vec::new();
    for e in edits {
        let normalize = |s: &str| {
            let lf = s.replace("\r\n", "\n");
            if content.contains("\r\n") {
                lf.replace('\n', "\r\n")
            } else {
                lf
            }
        };
        let old = normalize(&e.old_text);
        let new = normalize(&e.new_text);
        if old.is_empty() || old == new {
            return Err(invalid("empty or unchanged edit"));
        }
        let start = content
            .find(&old)
            .ok_or_else(|| invalid("oldText not found"))?;
        if content.rfind(&old) != Some(start) {
            return Err(invalid("oldText is not unique"));
        }
        let line = content[..start].bytes().filter(|b| *b == b'\n').count() + 1;
        details.push(json!({"line":line,"oldText":old,"newText":new}));
        changes.push((start, start + old.len(), new));
    }
    changes.sort_unstable_by_key(|c| c.0);
    if changes.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return Err(invalid("overlapping edits"));
    }
    for (start, end, new) in changes.into_iter().rev() {
        content.replace_range(start..end, &new)
    }
    Ok((content, json!({"edits":details})))
}
