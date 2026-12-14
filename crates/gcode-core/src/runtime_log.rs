use crate::checked_file::{linked, single_link};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const LIMIT: u64 = 8 * 1024 * 1024;
const AGE: Duration = Duration::from_secs(14 * 86400);
const COUNT: usize = 8;
const RECORD_PREFIX: &str = "4743400002 ";
static ACCESS: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Started,
    ManualCompleted,
    ScheduledCompleted,
    ManualFailed,
    ScheduledFailed,
    Interrupted,
    HookFailed(gcode_context::hooks::HookFailure),
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid runtime log storage")
}

fn directory(path: &Path, create: bool) -> io::Result<bool> {
    if create {
        let builder = &mut fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            result => result?,
        }
    }
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        result => result?,
    };
    if !meta.is_dir() || linked(&meta) {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o022 != 0 {
            return Err(invalid());
        }
    }
    Ok(true)
}

fn open(path: &Path, create: bool) -> io::Result<Option<File>> {
    let exists = match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() || linked(&meta) => return Err(invalid()),
        Ok(_) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound && !create => return Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let mut options = OpenOptions::new();
    options.read(true).append(create).create_new(!exists);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
        #[cfg(any(target_os = "linux", target_os = "android"))]
        options.custom_flags(0x20000);
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        options.custom_flags(0x100);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || linked(&meta) || !single_link(&file)? {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(invalid());
        }
    }
    Ok(Some(file))
}

struct Logs {
    _lock: File,
    paths: [PathBuf; COUNT],
    files: [Option<Metadata>; COUNT],
}

impl Logs {
    fn load(root: &Path, create: bool) -> io::Result<Option<Self>> {
        let dir = root.join("logs");
        if !directory(root, create)? || !directory(&dir, create)? {
            return Ok(None);
        }
        let lock_path = dir.join(".gcode-runtime-v2.lock");
        let lock = match open(&lock_path, true) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => open(&lock_path, true)?,
            result => result?,
        }
        .ok_or_else(invalid)?;
        lock.try_lock()?;
        let paths = std::array::from_fn(|index| dir.join(format!("gcode-runtime-v2-{index}.log")));
        let mut files = std::array::from_fn(|_| None);
        for (index, path) in paths.iter().enumerate() {
            let Some(mut file) = open(path, false)? else {
                continue;
            };
            let meta = file.metadata()?;
            let mut prefix = [0; RECORD_PREFIX.len()];
            file.read_exact(&mut prefix)?;
            if prefix != RECORD_PREFIX.as_bytes() {
                return Err(invalid());
            }
            files[index] = Some(meta);
        }
        Ok(Some(Self {
            _lock: lock,
            paths,
            files,
        }))
    }
}

pub fn locations(root: &Path) -> io::Result<Vec<PathBuf>> {
    let _guard = ACCESS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(logs) = Logs::load(root, false)? else {
        return Ok(Vec::new());
    };
    Ok(logs
        .paths
        .into_iter()
        .zip(logs.files)
        .filter_map(|(path, file)| file.map(|_| path))
        .collect())
}

pub fn record(root: &Path, event: Event) -> io::Result<()> {
    let _guard = ACCESS.lock().unwrap_or_else(|e| e.into_inner());
    let logs = Logs::load(root, true)?.ok_or_else(invalid)?;
    let now = SystemTime::now();
    let name = match event {
        Event::HookFailed(failure) => format!("HookFailed.{:?}.{:?}", failure.event, failure.kind),
        _ => format!("{event:?}"),
    };
    let line = format!(
        "{RECORD_PREFIX}{} {name}\n",
        now.duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_millis()
    );
    let rotate = logs.files[0]
        .as_ref()
        .is_some_and(|m| m.len() > LIMIT - line.len() as u64);
    for i in (0..COUNT).rev() {
        let Some(meta) = &logs.files[i] else { continue };
        if (i > 0
            && now
                .duration_since(meta.modified()?)
                .is_ok_and(|age| age >= AGE))
            || (rotate && i == COUNT - 1)
        {
            fs::remove_file(&logs.paths[i])?;
        } else if rotate {
            fs::rename(&logs.paths[i], &logs.paths[i + 1])?;
        }
    }
    open(&logs.paths[0], true)?
        .ok_or_else(invalid)?
        .write_all(line.as_bytes())
}
