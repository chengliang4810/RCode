use super::{invalid, Workspace};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};

const EDIT_LIMIT: usize = 8 * 1024 * 1024;
static SAVES: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    Lf,
    Crlf,
    Cr,
    Mixed,
    None,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub path: PathBuf,
    pub content: String,
    pub revision: String,
    pub line_ending: LineEnding,
    pub bom: bool,
}

fn revision(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            write!(&mut out, "{b:02x}").unwrap();
            out
        })
}

fn bounded_read(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(EDIT_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn decode(path: PathBuf, bytes: Vec<u8>) -> io::Result<Document> {
    decode_version(path, bytes, None)
}

fn decode_version(path: PathBuf, bytes: Vec<u8>, expected: Option<&str>) -> io::Result<Document> {
    if bytes.len() > EDIT_LIMIT {
        if expected.is_some() {
            return Err(conflict());
        }
        return Err(invalid("file exceeds editor size limit; use read_range"));
    }
    let revision = revision(&bytes);
    if expected.is_some_and(|value| value != revision) {
        return Err(conflict());
    }
    if bytes.contains(&0) {
        return Err(invalid("binary file"));
    }
    let mut content = String::from_utf8(bytes).map_err(invalid)?;
    let bom = content.starts_with('\u{feff}');
    if bom {
        content.drain(..3);
    }
    let crlf = content.contains("\r\n");
    let rest = content.replace("\r\n", "");
    let line_ending = match (crlf, rest.contains('\n'), rest.contains('\r')) {
        (true, false, false) => LineEnding::Crlf,
        (false, true, false) => LineEnding::Lf,
        (false, false, true) => LineEnding::Cr,
        (false, false, false) => LineEnding::None,
        _ => LineEnding::Mixed,
    };
    Ok(Document {
        path,
        content,
        revision,
        line_ending,
        bom,
    })
}

fn encode(original: &Document, content: &str) -> String {
    let mut out = if original.bom {
        String::from("\u{feff}")
    } else {
        String::new()
    };
    if matches!(original.line_ending, LineEnding::Mixed | LineEnding::None) {
        out.push_str(content);
        return out;
    }
    let lf = content.replace("\r\n", "\n").replace('\r', "\n");
    match original.line_ending {
        LineEnding::Crlf => out.push_str(&lf.replace('\n', "\r\n")),
        LineEnding::Cr => out.push_str(&lf.replace('\n', "\r")),
        _ => out.push_str(&lf),
    }
    out
}

enum Published {
    Linked,
    Renamed,
}

fn conflict() -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, "file was modified externally")
}

fn map_missing(error: io::Error) -> io::Error {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => conflict(),
        _ => error,
    }
}

fn stage(
    path: &Path,
    bytes: &[u8],
    publish: impl FnOnce(&Path) -> io::Result<Published>,
) -> io::Result<()> {
    static ID: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_file_name(format!(
        ".gcode-editor-{}-{}.tmp",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = File::create_new(&tmp)?;
    let result = (|| {
        if let Ok(metadata) = fs::metadata(path) {
            file.set_permissions(metadata.permissions())?
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        publish(&tmp)
    })();
    if matches!(result, Ok(Published::Renamed)) {
        return Ok(());
    }
    match fs::remove_file(&tmp) {
        Err(e) if e.kind() != io::ErrorKind::NotFound && result.is_ok() => Err(io::Error::other(
            format!("file saved, staging cleanup failed: {e}"),
        )),
        _ => result.map(|_| ()),
    }
}

impl Workspace {
    pub fn read(&self, path: &Path) -> io::Result<Document> {
        let target = self.file(path)?;
        decode(self.relative(&target)?, bounded_read(&target)?)
    }

    pub fn save(
        &self,
        path: &Path,
        content: &str,
        expected_revision: &str,
    ) -> io::Result<Document> {
        self.save_existing(path, content, expected_revision, false)
    }

    pub(crate) fn save_editor(
        &self,
        path: &Path,
        content: &str,
        expected_revision: &str,
    ) -> io::Result<Document> {
        if expected_revision.len() != 64
            || !expected_revision.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid("invalid revision"));
        }
        if content.len() > EDIT_LIMIT || content.contains('\0') {
            return Err(invalid("invalid editor content"));
        }
        self.save_existing(path, content, &expected_revision.to_ascii_lowercase(), true)
    }

    fn save_existing(
        &self,
        path: &Path,
        content: &str,
        expected_revision: &str,
        editor: bool,
    ) -> io::Result<Document> {
        let _guard = SAVES
            .lock()
            .map_err(|_| io::Error::other("editor lock unavailable"))?;
        let target_path = || {
            if !editor {
                return self.file(path);
            }
            let target = self.resolve(path).map_err(map_missing)?;
            let source = self.root().join(path);
            if !fs::symlink_metadata(source).map_err(map_missing)?.is_file() {
                return Err(conflict());
            }
            Ok(target)
        };
        let target = target_path()?;
        let original = if editor {
            let bytes = bounded_read(&target).map_err(map_missing)?;
            decode_version(self.relative(&target)?, bytes, Some(expected_revision))?
        } else {
            let original = self.read(&target)?;
            if original.revision != expected_revision {
                return Err(conflict());
            }
            original
        };
        if original.content == content {
            return Ok(original);
        }
        let text = encode(&original, content);
        let saved = decode(original.path, text.as_bytes().to_vec())?;
        stage(&target, text.as_bytes(), |tmp| {
            if target_path()? != target {
                return Err(conflict());
            }
            let bytes =
                bounded_read(&target).map_err(|e| if editor { map_missing(e) } else { e })?;
            if revision(&bytes) != expected_revision {
                return Err(conflict());
            }
            fs::rename(tmp, &target).map(|()| Published::Renamed)
        })?;
        Ok(saved)
    }

    pub fn save_as(&self, path: &Path, content: &str) -> io::Result<Document> {
        let target = self.new_target(path)?;
        if target.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "destination exists",
            ));
        }
        let saved = decode(self.relative(&target)?, content.as_bytes().to_vec())?;
        stage(&target, content.as_bytes(), |tmp| {
            if self.new_target(path)? != target {
                return Err(invalid("target directory changed"));
            }
            fs::hard_link(tmp, &target).map(|()| Published::Linked)
        })?;
        Ok(saved)
    }
}
