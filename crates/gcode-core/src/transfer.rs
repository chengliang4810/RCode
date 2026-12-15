use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Error, ErrorKind, Read, Result, Write},
    path::{Component, Path, PathBuf},
};
use url::form_urlencoded::{byte_serialize, parse};
mod contact;
mod version;
pub(crate) use contact::find_contact_attachment;
pub use contact::{contact_attachment, contact_owner};
pub use version::DownloadFile;

type Headers = HashMap<String, String>;
pub struct Transfer {
    project: PathBuf,
    data: PathBuf,
    history: Vec<PathBuf>,
    contact: Option<(String, u64)>,
}
pub struct Download {
    pub status: u16,
    pub headers: Headers,
    pub file: Option<DownloadFile>,
    pub offset: u64,
    pub length: u64,
}

fn invalid() -> Error {
    Error::from(ErrorKind::InvalidInput)
}
fn header<'a>(headers: &'a Headers, key: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.trim())
}
fn parts(uri: &str) -> (&str, Headers) {
    let (route, query) = uri.split_once('?').unwrap_or((uri, ""));
    (route, parse(query.as_bytes()).into_owned().collect())
}
fn validate(query: &Headers) -> Result<&Path> {
    let path = Path::new(query.get("path").ok_or_else(invalid)?);
    if path.file_name().is_none()
        || path.components().any(|c| {
            matches!(c, Component::ParentDir)
                || matches!(c,Component::Normal(n) if n.to_string_lossy().contains(':'))
        })
    {
        return Err(invalid());
    }
    Ok(path)
}
pub fn preview_path(route: &str) -> Result<PathBuf> {
    let raw = route.strip_prefix("/api/fs/serve/").ok_or_else(invalid)?;
    if raw.split('%').skip(1).any(|v| {
        !v.as_bytes()
            .get(..2)
            .is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))
    }) {
        return Err(invalid());
    }
    let encoded = format!("path=/{}", raw.replace('+', "%2B").replace('&', "%26"));
    let query: Headers = parse(encoded.as_bytes()).into_owned().collect();
    let value = &query["path"];
    if value.contains(['\\', '\u{fffd}'])
        || value.chars().any(char::is_control)
        || value.split('/').any(|s| matches!(s, "." | ".."))
    {
        return Err(invalid());
    }
    #[cfg(windows)]
    let query = Headers::from([("path".into(), value[1..].to_string())]);
    let path = validate(&query)?;
    if !path.is_absolute() {
        return Err(invalid());
    }
    Ok(path.to_owned())
}
fn display(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{unc}");
        }
        if let Some(local) = text.strip_prefix(r"\\?\") {
            return local.to_string();
        }
    }
    text.into_owned()
}
struct Pending {
    file: File,
    #[cfg(unix)]
    path: PathBuf,
    #[cfg(windows)]
    published: bool,
}

#[cfg(windows)]
mod staging {
    use super::*;
    use std::{
        ffi::c_void,
        mem::{offset_of, size_of, size_of_val},
        os::windows::{ffi::OsStrExt, io::AsRawHandle},
    };

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetFileInformationByHandle(
            handle: *mut c_void,
            class: i32,
            buffer: *mut c_void,
            length: u32,
        ) -> i32;
    }

    #[repr(C)]
    struct Rename {
        flags: u32,
        root: usize,
        bytes: u32,
        name: [u16; 1],
    }

    impl Pending {
        pub(super) fn publish(mut self, target: &Path, _expected: &str) -> Result<()> {
            let name = target.as_os_str().encode_wide().collect::<Vec<_>>();
            let bytes = size_of_val(name.as_slice());
            let length = u32::try_from(size_of::<Rename>() + bytes).map_err(|_| invalid())?;
            // Zero flags select no replacement; the source is the original open handle.
            let mut data = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
            let rename = data.as_mut_ptr().cast::<Rename>();
            let ok = unsafe {
                (*rename).bytes = bytes as u32;
                let dest = rename
                    .cast::<u8>()
                    .add(offset_of!(Rename, name))
                    .cast::<u16>();
                std::ptr::copy_nonoverlapping(name.as_ptr(), dest, name.len());
                SetFileInformationByHandle(self.file.as_raw_handle(), 3, rename.cast(), length)
            };
            if ok == 0 {
                return Err(Error::last_os_error());
            }
            self.published = true;
            Ok(())
        }
    }
    impl Drop for Pending {
        fn drop(&mut self) {
            if !self.published {
                let mut delete = 1i32;
                unsafe {
                    SetFileInformationByHandle(
                        self.file.as_raw_handle(),
                        4,
                        (&mut delete as *mut i32).cast(),
                        size_of::<i32>() as u32,
                    );
                }
            }
        }
    }
}

#[cfg(unix)]
impl Pending {
    fn owns_path(&self) -> Result<bool> {
        use std::os::unix::fs::MetadataExt;
        let current = self.path.symlink_metadata()?;
        let held = self.file.metadata()?;
        Ok(current.is_file() && current.dev() == held.dev() && current.ino() == held.ino())
    }

    fn publish(mut self, target: &Path, expected: &str) -> Result<()> {
        use std::io::Seek;
        let size = self.file.metadata()?.len();
        self.file.rewind()?;
        if stream(&mut self.file, io::sink(), size)? != expected || !self.owns_path()? {
            return Err(ErrorKind::InvalidData.into());
        }
        fs::hard_link(&self.path, target)
    }
}

#[cfg(unix)]
impl Drop for Pending {
    fn drop(&mut self) {
        if self.owns_path().unwrap_or(false) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn stage(dir: &Path) -> Result<Pending> {
    let mut options = OpenOptions::new();
    options.create_new(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x10000;
        const GENERIC_READ_WRITE: u32 = 0xc0000000;
        options
            .share_mode(1)
            .access_mode(GENERIC_READ_WRITE | DELETE);
    }
    let path = dir.join(format!(".gcode-{}.upload", gcode_sessions::new_run_id()?));
    let file = options.open(&path)?;
    Ok(Pending {
        file,
        #[cfg(unix)]
        path,
        #[cfg(windows)]
        published: false,
    })
}
fn stream_attachment(
    mut input: impl Read,
    output: impl Write,
    len: u64,
    mime: &str,
) -> Result<String> {
    if len <= gcode_tools::MAX_IMAGE_BYTES as u64 {
        return stream(input, output, len);
    }
    let too_large = || Error::new(ErrorKind::InvalidInput, "image exceeds 24 MiB");
    if mime.starts_with("image/") {
        return Err(too_large());
    }
    let mut header = [0; 32];
    input.read_exact(&mut header)?;
    if gcode_tools::is_image(&header) {
        return Err(too_large());
    }
    stream(header.as_slice().chain(input), output, len)
}

fn stream(mut input: impl Read, mut output: impl Write, len: u64) -> Result<String> {
    let mut buf = [0; 65536];
    let mut hash = Sha256::new();
    let mut remaining = len;
    while remaining > 0 {
        let n = remaining.min(buf.len() as u64) as usize;
        input.read_exact(&mut buf[..n])?;
        hash.update(&buf[..n]);
        output.write_all(&buf[..n])?;
        remaining -= n as u64;
    }
    if input.read(&mut buf[..1])? != 0 {
        return Err(invalid());
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
const TYPES: &[(&str, &str)] = &[
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("png", "image/png"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("pdf", "application/pdf"),
    ("txt", "text/plain"),
    ("mp4", "video/mp4"),
    ("mp3", "audio/mpeg"),
    ("wav", "audio/wav"),
    ("json", "application/json"),
    ("md", "text/markdown"),
    ("svg", "image/svg+xml"),
    ("html", "text/html"),
    ("htm", "text/html"),
    ("css", "text/css"),
    ("js", "application/javascript"),
    ("mjs", "application/javascript"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("wasm", "application/wasm"),
    ("ico", "image/x-icon"),
    ("avif", "image/avif"),
    ("mov", "video/quicktime"),
    ("webm", "video/webm"),
    ("heic", "image/heic"),
    ("zip", "application/zip"),
];

impl Transfer {
    pub fn new(project: &Path, data: &Path) -> Result<Self> {
        let project = project.canonicalize()?;
        if !project.is_dir() {
            return Err(invalid());
        }
        fs::create_dir_all(data)?;
        Ok(Self {
            project,
            data: data.canonicalize()?,
            history: Vec::new(),
            contact: None,
        })
    }
    pub fn with_history(mut self, previous: Vec<PathBuf>) -> Self {
        self.history = previous;
        self
    }
    fn is_attachment(&self, path: &Path) -> bool {
        let Some(parent) = path.parent() else {
            return false;
        };
        if !matches!(
            parent.file_name().and_then(|n| n.to_str()),
            Some("temporary-prompt-attachments" | "prompt-attachments")
        ) {
            return false;
        }
        let Some(root) = parent.parent() else {
            return false;
        };
        root == self.data
            || self
                .history
                .iter()
                .any(|r| r.canonicalize().is_ok_and(|p| p == root))
    }
    fn attachment_dir(&self, temporary: bool) -> PathBuf {
        self.data.join(if temporary {
            "temporary-prompt-attachments"
        } else {
            "prompt-attachments"
        })
    }
    pub fn upload(&self, uri: &str, headers: &Headers, input: impl Read) -> Result<Value> {
        self.upload_checked(uri, headers, input, || Ok(()))
    }
    pub fn upload_checked(
        &self,
        uri: &str,
        headers: &Headers,
        input: impl Read,
        check_access: impl Fn() -> Result<()>,
    ) -> Result<Value> {
        check_access()?;
        if let Some((assistant, generation)) = &self.contact {
            return contact::upload(
                &self.data,
                assistant,
                *generation,
                uri,
                headers,
                input,
                check_access,
            );
        }
        let (route, query) = parts(uri);
        let len = header(headers, "x-gcode-content-length")
            .or_else(|| header(headers, "content-length"))
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or_else(invalid)?;
        if header(headers, "content-length").is_some_and(|v| v.parse::<u64>() != Ok(len)) {
            return Err(invalid());
        }
        let expected = header(headers, "x-gcode-sha256");
        let mime = header(headers, "x-gcode-mime")
            .or_else(|| header(headers, "content-type"))
            .unwrap_or("application/octet-stream")
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let attachment = route != "/api/fs/upload";
        let path = if attachment {
            let id = route
                .strip_prefix("/api/fs/prompt-attachments/")
                .ok_or_else(invalid)?;
            if !id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                || id.len() > 128
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                || !(1..=25 * 1024 * 1024).contains(&len)
            {
                return Err(invalid());
            }
            let sha = expected
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(invalid)?;
            let dir = self.attachment_dir(query.get("storage").is_some_and(|s| s == "temporary"));
            fs::create_dir_all(&dir)?;
            if dir.canonicalize()? != dir {
                return Err(ErrorKind::PermissionDenied.into());
            }
            let ext = TYPES
                .iter()
                .find(|(_, m)| *m == mime)
                .map_or("bin", |t| t.0);
            dir.join(format!("{}.{ext}", sha.to_ascii_lowercase()))
        } else {
            let target = self.project.join(validate(&query)?);
            let parent = target.parent().ok_or_else(invalid)?.canonicalize()?;
            if !parent.starts_with(&self.project) {
                return Err(ErrorKind::PermissionDenied.into());
            }
            parent.join(target.file_name().ok_or_else(invalid)?)
        };
        let mut pending = stage(path.parent().ok_or_else(invalid)?)?;
        let sha = if attachment {
            stream_attachment(input, &mut pending.file, len, &mime)?
        } else {
            stream(input, &mut pending.file, len)?
        };
        if expected.is_some_and(|s| !s.eq_ignore_ascii_case(&sha)) {
            return Err(ErrorKind::InvalidData.into());
        }
        pending.file.sync_all()?;
        check_access()?;
        if let Err(e) = pending.publish(&path, &sha) {
            if !attachment
                || e.kind() != ErrorKind::AlreadyExists
                || !path.symlink_metadata()?.is_file()
                || stream(File::open(&path)?, io::sink(), len)? != sha
            {
                return Err(e);
            }
        }
        Ok(json!({"success":true,"path":display(&path),"size":len,"sha256":sha,"mime":mime}))
    }

    pub fn download(&self, method: &str, uri: &str, headers: &Headers) -> Result<Download> {
        if let Some((assistant, generation)) = &self.contact {
            return contact::download(self, assistant, *generation, method, uri, headers);
        }
        self.download_file(method, uri, headers, None)
    }

    fn download_file(
        &self,
        method: &str,
        uri: &str,
        headers: &Headers,
        version: Option<String>,
    ) -> Result<Download> {
        let (route, query) = parts(uri);
        if !matches!(method, "GET" | "HEAD") {
            return Err(invalid());
        }
        let path = if route == "/api/fs/raw" {
            self.project.join(validate(&query)?)
        } else {
            preview_path(route)?
        }
        .canonicalize()?;
        if !path.starts_with(&self.project) && !self.is_attachment(&path) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        if !path.is_file() {
            return Err(invalid());
        }
        let file = DownloadFile::open(&path)?;
        let size = file.size();
        let tag = version.unwrap_or_else(|| file.etag());
        let range = header(headers, "range")
            .filter(|_| method == "GET")
            .filter(|_| header(headers, "if-range").is_none_or(|value| value.trim() == tag));
        let ext = path.extension().unwrap_or_default().to_string_lossy();
        let mime = TYPES
            .iter()
            .find(|(e, _)| e.eq_ignore_ascii_case(&ext))
            .map_or("application/octet-stream", |t| t.1);
        let mut headers = Headers::from([
            (
                "Content-Type".into(),
                if matches!(mime, "text/html" | "text/css" | "application/javascript") {
                    format!("{mime}; charset=utf-8")
                } else {
                    mime.into()
                },
            ),
            ("Cache-Control".into(), "no-store".into()),
            ("ETag".into(), tag),
            ("Accept-Ranges".into(), "bytes".into()),
            ("X-Content-Type-Options".into(), "nosniff".into()),
        ]);
        if mime == "text/html" {
            headers.insert(
                "Content-Security-Policy".into(),
                "sandbox allow-scripts".into(),
            );
        }
        if mime == "image/svg+xml" {
            headers.insert(
                "Content-Security-Policy".into(),
                "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:".into(),
            );
        }
        if query.get("download").is_some_and(|s| s == "true") {
            let name = path.file_name().ok_or_else(invalid)?.to_string_lossy();
            let encoded: String = byte_serialize(name.as_bytes())
                .collect::<String>()
                .replace('+', "%20");
            let fallback: String = name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || "._-".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            headers.insert(
                "Content-Disposition".into(),
                format!("attachment; filename=\"{fallback}\"; filename*=UTF-8''{encoded}"),
            );
        }
        let (status, offset, length) = match range {
            None => (200, 0, size),
            Some(r) => match bounds(r, size) {
                Some((start, end)) => {
                    headers.insert(
                        "Content-Range".into(),
                        format!("bytes {start}-{end}/{size}"),
                    );
                    (206, start, end - start + 1)
                }
                None => {
                    headers.insert("Content-Range".into(), format!("bytes */{size}"));
                    (416, 0, 0)
                }
            },
        };
        headers.insert("Content-Length".into(), length.to_string());
        Ok(Download {
            status,
            offset,
            length,
            headers,
            file: (method == "GET" && status != 416).then_some(file),
        })
    }
}
fn bounds(range: &str, size: u64) -> Option<(u64, u64)> {
    let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
    let max = size.checked_sub(1)?;
    let number = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<u64>().ok())
            .flatten()
    };
    let (start, end) = if first.is_empty() {
        (size.saturating_sub(number(last)?), max)
    } else {
        (
            number(first)?,
            if last.is_empty() {
                max
            } else {
                number(last)?.min(max)
            },
        )
    };
    (start <= end).then_some((start, end))
}
