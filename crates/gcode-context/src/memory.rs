use crate::markdown::{invalid, read_text_file, MAX_RESOURCE_BYTES};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const PROMPT_BYTES: usize = 25_000;
const PROMPT_LINES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryScope {
    Global,
    Project,
}

#[derive(Debug, Clone)]
pub struct MemoryStore {
    root: PathBuf,
    project: PathBuf,
}

fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

#[cfg(windows)]
fn single_link(file: &File) -> io::Result<bool> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[repr(C)]
    #[derive(Default)]
    struct StandardInfo {
        allocation: i64,
        length: i64,
        links: u32,
        pending: u8,
        directory: u8,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: *mut c_void,
            class: i32,
            data: *mut c_void,
            size: u32,
        ) -> i32;
    }
    let mut info = StandardInfo::default();
    // FileStandardInfo reports the link count for the open handle on stable Rust.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            1,
            (&mut info as *mut StandardInfo).cast(),
            std::mem::size_of::<StandardInfo>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(info.links == 1)
}

#[cfg(unix)]
fn single_link(file: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink() == 1)
}

fn memory_file(path: &Path, lock: bool) -> io::Result<Option<File>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !linked(&meta) => {}
        Ok(_) => return Err(invalid("memory requires a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound && !lock => return Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut options = OpenOptions::new();
    options.read(true).write(lock).create(lock);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x00200000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || linked(&meta) || !single_link(&file)? {
        return Err(invalid("memory requires a single unlinked regular file"));
    }
    Ok(Some(file))
}

impl MemoryStore {
    pub fn open(home: &Path, project: &Path) -> io::Result<Self> {
        if home.as_os_str().is_empty() || project.as_os_str().is_empty() {
            return Err(invalid("missing memory root"));
        }
        let canonical = project.canonicalize()?;
        if !canonical.is_dir() {
            return Err(invalid("project is not a directory"));
        }
        let digest = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
        let mut key = String::with_capacity(64);
        for byte in digest {
            use std::fmt::Write;
            write!(key, "{byte:02x}").unwrap();
        }
        let root = std::path::absolute(home)?.join(".gcode");
        Ok(Self {
            project: root.join("projects").join(key).join("memory/MEMORY.md"),
            root,
        })
    }

    pub fn path(&self, scope: MemoryScope) -> PathBuf {
        match scope {
            MemoryScope::Global => self.root.join("memory/MEMORY.md"),
            MemoryScope::Project => self.project.clone(),
        }
    }

    fn checked_path(&self, scope: MemoryScope) -> io::Result<PathBuf> {
        let path = self.path(scope);
        let home = self.root.parent().unwrap();
        let mut ancestor = home.to_owned();
        for component in path.parent().unwrap().strip_prefix(home).unwrap() {
            ancestor.push(component);
            match ancestor.symlink_metadata() {
                Ok(meta) if meta.is_dir() && !linked(&meta) => {}
                Ok(_) => return Err(invalid("invalid memory directory")),
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(e) => return Err(e),
            }
        }
        Ok(path)
    }

    pub fn read(&self, scope: MemoryScope) -> io::Result<Option<String>> {
        let path = self.checked_path(scope)?;
        memory_file(&path, false)?.map(read_text_file).transpose()
    }

    fn prompt_prefix(&self, scope: MemoryScope) -> io::Result<Option<String>> {
        let path = self.checked_path(scope)?;
        let Some(file) = memory_file(&path, false)? else {
            return Ok(None);
        };
        if file.metadata()?.len() > MAX_RESOURCE_BYTES {
            return Err(invalid("memory exceeds 4 MiB"));
        }
        // Allow for a BOM, CRLF on every line and one code point beyond the budget.
        let limit = PROMPT_BYTES + PROMPT_LINES + 3 + 4;
        let mut bytes = Vec::new();
        file.take(limit as u64).read_to_end(&mut bytes)?;
        let text = match std::str::from_utf8(&bytes) {
            Ok(text) => text,
            Err(error) if bytes.len() == limit && error.error_len().is_none() => {
                std::str::from_utf8(&bytes[..error.valid_up_to()])
                    .map_err(|_| invalid("invalid UTF-8 memory index"))?
            }
            Err(_) => return Err(invalid("invalid UTF-8 memory index")),
        };
        Ok(Some(
            text.strip_prefix('\u{feff}')
                .unwrap_or(text)
                .replace("\r\n", "\n")
                .replace('\r', "\n"),
        ))
    }

    pub fn save(&self, scope: MemoryScope, expected: Option<&str>, text: &str) -> io::Result<()> {
        if text.len() as u64 > MAX_RESOURCE_BYTES {
            return Err(invalid("memory exceeds 4 MiB"));
        }
        self.update(scope, expected, Some(text))
    }

    pub fn delete(&self, scope: MemoryScope, expected: &str) -> io::Result<()> {
        self.update(scope, Some(expected), None)
    }

    fn update(
        &self,
        scope: MemoryScope,
        expected: Option<&str>,
        next: Option<&str>,
    ) -> io::Result<()> {
        let path = self.checked_path(scope)?;
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let lock_path = dir.join(".memory.lock");
        let lock = memory_file(&lock_path, true)?.ok_or_else(|| invalid("missing memory lock"))?;
        lock.lock()?;
        if self.read(scope)?.as_deref() != expected {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "memory has changed; reload before editing",
            ));
        }
        let Some(text) = next else {
            return fs::remove_file(path);
        };
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let temp = dir.join(format!(
            ".memory-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&temp)?;
        let result = (|| {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }

    pub(crate) fn prompt(&self, diagnostics: &mut Vec<crate::Diagnostic>) -> String {
        let mut prompt = String::from(
            "<memory>\nMaintain durable user preferences in the global index and project-specific \
             decisions in the project index. Use the entries below to answer questions about saved \
             preferences and decisions. Index paths are files for read, edit or write. When delegating \
             memory work, omit directory so the child inherits this workspace. \
             Read existing files before editing. Use only available \
             tools. Do not store secrets, credentials, or private user data."
        );
        for (scope, label) in [
            (MemoryScope::Global, "Global"),
            (MemoryScope::Project, "Project"),
        ] {
            let path = self.path(scope);
            let body = match self.prompt_prefix(scope) {
                Ok(body) => body,
                Err(error) => {
                    diagnostics.push(crate::Diagnostic { path, error });
                    continue;
                }
            };
            if body.is_none() {
                prompt.push_str(&format!(
                    "\n{label} index does not exist yet. To save a first entry, use write directly at the exact path below. It creates parent directories automatically."
                ));
            }
            prompt.push_str(&format!("\n{label} index: {}", path.display()));
            if let Some(body) = body {
                let mut used = 0;
                for (i, line) in body.lines().enumerate() {
                    used += line.len() + 1;
                    if i >= PROMPT_LINES || used > PROMPT_BYTES {
                        prompt.push_str("\n[Memory index truncated. Read the file for more.]");
                        break;
                    }
                    prompt.push('\n');
                    prompt.push_str(line);
                }
            }
        }
        prompt.push_str("\n</memory>");
        prompt
    }
}
