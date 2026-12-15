use super::{check, invalid, Edit};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc, LazyLock, Mutex, RwLock, Weak},
};

pub enum Change {
    Write(String),
    Edit(Vec<Edit>),
}

pub(crate) static MUTATIONS: RwLock<()> = RwLock::new(());

fn writer(path: &Path) -> io::Result<Arc<Mutex<()>>> {
    type Writers = HashMap<PathBuf, Weak<Mutex<()>>>;
    static WRITES: LazyLock<Mutex<Writers>> = LazyLock::new(Mutex::default);
    let key = crate::paths::comparison_key(path.to_owned());
    let mut writers = WRITES
        .lock()
        .map_err(|_| io::Error::other("writer unavailable"))?;
    if let Some(lock) = writers.get(&key).and_then(Weak::upgrade) {
        return Ok(lock);
    }
    writers.retain(|_, lock| lock.strong_count() > 0);
    let lock = Arc::new(Mutex::new(()));
    writers.insert(key, Arc::downgrade(&lock));
    Ok(lock)
}

pub fn update(
    path: PathBuf,
    change: Change,
    stop: &AtomicBool,
    turn: Option<&crate::TurnChanges>,
) -> io::Result<Value> {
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
    let writer = writer(&dest)?;
    let _guard = writer
        .lock()
        .map_err(|_| io::Error::other("writer unavailable"))?;
    check(stop)?;
    let prior = current(&dest)?;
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
        write_checked(&dest, content.as_bytes(), stop, prior.is_some(), || {
            if current(&dest)? != prior {
                return Err(io::Error::other("file changed during write"));
            }
            Ok(())
        })?;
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

pub(crate) fn write_checked(
    dest: &Path,
    content: &[u8],
    stop: &AtomicBool,
    replace: bool,
    validate: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let staged = prepare(dest, content, stop, replace)?;
    publish(staged, dest, content, stop, replace, validate)
}

pub(crate) fn prepare(
    dest: &Path,
    content: &[u8],
    stop: &AtomicBool,
    replace: bool,
) -> io::Result<crate::StagedFile> {
    let parent = dest.parent().ok_or_else(|| invalid("invalid path"))?;
    use std::hash::{BuildHasher, RandomState};
    let nonce = RandomState::new().hash_one(dest);
    let temp = parent.join(format!(".gcode-{nonce:016x}.tmp"));
    let mut staged = crate::StagedFile::create(&temp)?;
    if replace {
        let metadata = dest.symlink_metadata()?;
        if !metadata.is_file() {
            return Err(invalid("invalid destination"));
        }
        #[cfg(windows)]
        if metadata.permissions().readonly() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        staged.file().set_permissions(metadata.permissions())?;
    }
    staged.file().write_all(content)?;
    staged.file().sync_data()?;
    check(stop)?;
    Ok(staged)
}

pub(crate) fn publish(
    staged: crate::StagedFile,
    dest: &Path,
    content: &[u8],
    stop: &AtomicBool,
    replace: bool,
    validate: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    staged.publish(
        dest,
        replace,
        |file| crate::staged::verify(file, content),
        || {
            validate()?;
            check(stop)
        },
    )
}

fn fold(c: char) -> char {
    match c {
        '\u{2018}'..='\u{201b}' => '\'',
        '\u{201c}'..='\u{201f}' => '"',
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{ff01}'..='\u{ff5e}' => (c as u32 - 0xfee0) as u8 as char,
        c if super::paths::unicode_space(c) => ' ',
        _ => c,
    }
}

fn folded_chars(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut pos = 0;
    text.split_inclusive('\n').flat_map(move |line| {
        let start = pos;
        pos += line.len();
        let end = line.trim_end().len();
        line.char_indices()
            .filter(move |(i, c)| *i < end || *c == '\n')
            .map(move |(i, c)| (start + i, fold(c)))
    })
}

fn fragment(c: char, buffer: &mut [u8; 4]) -> &str {
    match c {
        'ﬀ' => "ff",
        'ﬁ' => "fi",
        'ﬂ' => "fl",
        'ﬃ' => "ffi",
        'ﬄ' => "ffl",
        'ﬅ' | 'ﬆ' => "st",
        _ => c.encode_utf8(buffer),
    }
}

fn folded(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for (_, c) in folded_chars(text) {
        result.push_str(fragment(c, &mut [0; 4]));
    }
    result
}

fn unique(text: &str, pattern: &str) -> io::Result<Option<usize>> {
    let start = text.find(pattern);
    if start.is_some() && start != text.rfind(pattern) {
        return Err(invalid("oldText is not unique"));
    }
    Ok(start)
}

fn locate(content: &str, old: &str, cache: &mut Option<String>) -> io::Result<(usize, usize)> {
    let exact = unique(content, old)?;
    let pattern = folded(old);
    if pattern.trim().is_empty() {
        return exact
            .map(|start| (start, start + old.len()))
            .ok_or_else(|| invalid("oldText not found"));
    }
    let normalized = cache.get_or_insert_with(|| folded(content));
    let fuzzy = unique(normalized, &pattern)?;
    if let Some(start) = exact {
        return Ok((start, start + old.len()));
    }
    let start = fuzzy.ok_or_else(|| invalid("oldText not found"))?;
    // Locate original byte boundaries so normalization never rewrites unrelated text.
    let mut pos = 0;
    let mut from = None;
    for (index, c) in folded_chars(content) {
        if pos == start {
            from = Some(index);
        }
        pos += fragment(c, &mut [0; 4]).len();
        if from.is_none() && pos > start || pos > start + pattern.len() {
            return Err(invalid("invalid edit span"));
        }
        if pos == start + pattern.len() {
            let end = index + content[index..].chars().next().unwrap().len_utf8();
            return Ok((from.ok_or_else(|| invalid("invalid edit span"))?, end));
        }
    }
    Err(invalid("invalid edit span"))
}

fn normalize_lines(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\r') {
        return text.into();
    }
    let mut result = String::with_capacity(text.len());
    let mut source = text.split_inclusive('\r').peekable();
    while let Some(piece) = source.next() {
        if let Some(prefix) = piece.strip_suffix('\r') {
            result.push_str(prefix);
            if !source.peek().is_some_and(|next| next.starts_with('\n')) {
                result.push('\n');
            }
        } else {
            result.push_str(piece);
        }
    }
    result.into()
}

fn line_ending(content: &str, offset: usize) -> &'static str {
    let next = content[offset..].find('\n').map(|i| offset + i);
    match next.or_else(|| content[..offset].rfind('\n')) {
        Some(i) if content[..i].ends_with('\r') => "\r\n",
        None if content.contains('\r') => "\r",
        _ => "\n",
    }
}

fn append_part(output: &mut String, part: &str) {
    // A lone CR and a separate LF must not collapse into one line break after a splice.
    if output.ends_with('\r') && part.starts_with('\n') {
        output.push('\n');
    }
    output.push_str(part);
}

fn replace(source: String, edits: Vec<Edit>) -> io::Result<(String, Value)> {
    if edits.is_empty() {
        return Err(invalid("empty edits"));
    }
    let content = source.strip_prefix('\u{feff}').unwrap_or(&source);
    let bom = &source[..source.len() - content.len()];
    let mut changes = Vec::new();
    let mut details = Vec::new();
    let mut cache = None;
    let normalized = normalize_lines(content);
    let has_crlf = content.len() != normalized.len();
    for e in edits {
        let old = normalize_lines(&e.old_text);
        let new = normalize_lines(&e.new_text);
        if old.is_empty() {
            return Err(invalid("empty oldText"));
        }
        let (mut start, mut end) = locate(&normalized, &old, &mut cache)?;
        let unchanged = &normalized[start..end] == new.as_ref();
        let line = normalized[..start].bytes().filter(|b| *b == b'\n').count() + 1;
        if has_crlf {
            for (at, _) in content.match_indices("\r\n") {
                if at >= end {
                    break;
                }
                start += usize::from(at < start);
                end += 1;
            }
        }
        let matched = &content[start..end];
        let new = if unchanged {
            matched.to_owned()
        } else {
            new.replace('\n', line_ending(content, start))
        };
        details.push(json!({"line":line,"oldText":matched,"newText":new}));
        changes.push((start, end, new));
    }
    changes.sort_unstable_by_key(|c| c.0);
    if changes.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return Err(invalid("overlapping edits"));
    }
    let mut output = String::with_capacity(source.len());
    output.push_str(bom);
    let mut cursor = 0;
    for (start, end, new) in changes {
        append_part(&mut output, &content[cursor..start]);
        append_part(&mut output, &new);
        cursor = end;
    }
    append_part(&mut output, &content[cursor..]);
    if normalize_lines(&output[bom.len()..]) == normalized {
        return Err(invalid("unchanged edit"));
    }
    Ok((output, json!({"edits":details})))
}
