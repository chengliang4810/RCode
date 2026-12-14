use super::{invalid, validate, Search, SearchKind, Workspace};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    io::{self, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::UNIX_EPOCH,
};

pub struct Routes {
    workspace: Workspace,
}

struct Params(HashMap<String, String>);
impl Params {
    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
    fn number(&self, key: &str) -> io::Result<Option<usize>> {
        self.get(key)
            .map(|s| s.parse().map_err(invalid))
            .transpose()
    }
    fn flag(&self, key: &str) -> bool {
        self.get(key) == Some("true")
    }
    fn path(&self) -> io::Result<&Path> {
        self.get("path")
            .filter(|s| !s.is_empty())
            .map(Path::new)
            .ok_or_else(|| invalid("missing path"))
    }
}

fn display(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    #[cfg(windows)]
    if let Some(local) = text.strip_prefix(r"\\?\") {
        return local.to_string();
    }
    text.into_owned()
}

fn binary_prefix(file: &mut fs::File, prefix: &mut Vec<u8>) -> io::Result<bool> {
    file.by_ref().take(8192).read_to_end(prefix)?;
    if prefix.contains(&0) {
        return Ok(true);
    }
    let Err(error) = std::str::from_utf8(prefix) else {
        return Ok(false);
    };
    if error.error_len().is_some() {
        return Ok(true);
    }
    let start = error.valid_up_to();
    let width = prefix[start].leading_ones() as usize;
    let missing = width - (prefix.len() - start);
    file.by_ref().take(missing as u64).read_to_end(prefix)?;
    Ok(std::str::from_utf8(&prefix[start..]).is_err())
}

fn mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        "html" | "htm" => "text/html",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        "json" => "application/json",
        "md" => "text/markdown",
        "txt" => "text/plain",
        "wav" => "audio/wav",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

impl Routes {
    pub fn new(workspace: Workspace) -> Self {
        Self { workspace }
    }

    pub fn handle(
        &self,
        method: &str,
        route: &str,
        body: &Value,
        stop: &AtomicBool,
    ) -> io::Result<Value> {
        if stop.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        let (endpoint, query) = route.split_once('?').unwrap_or((route, ""));
        let params = Params(
            url::form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect(),
        );
        let result = match (method, endpoint) {
            ("GET", "/api/fs/list") => self.list(&params),
            ("GET", "/api/fs/find") => self.find(&params, stop),
            ("GET", "/api/fs/stat") => self.stat(&params),
            ("GET", "/api/fs/read") if params.flag("revision") => {
                self.workspace.read(params.path()?).map(|doc| {
                    let mut value = json!({
                        "content": doc.content, "revision": doc.revision
                    });
                    if doc.bom {
                        value["bom"] = Value::Bool(true);
                    }
                    value
                })
            }
            ("GET", "/api/fs/read") => self.read(params.path()?),
            ("POST", "/api/fs/write" | "/api/fs/mkdir") => {
                let path = Path::new(
                    body["path"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| invalid("missing path"))?,
                );
                if endpoint == "/api/fs/mkdir" {
                    self.workspace.mkdir(path)?;
                    Ok(json!({"success":true,"path":display(&self.workspace.resolve(path)?)}))
                } else {
                    self.write(path, body)
                }
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "unsupported workspace route",
                ))
            }
        };
        match result {
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    && params.flag("optional")
                    && endpoint == "/api/fs/read" =>
            {
                Ok(json!(""))
            }
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    && params.flag("optional")
                    && endpoint == "/api/fs/stat" =>
            {
                Ok(json!({"path":params.get("path"),"exists":false}))
            }
            other => other,
        }
    }

    fn list(&self, q: &Params) -> io::Result<Value> {
        let path = self
            .workspace
            .resolve(Path::new(q.get("path").unwrap_or(".")))?;
        let limit = q.number("limit")?;
        if let Some(n) = limit {
            validate(n)?
        }
        let page = self.workspace.list_entries(
            &path,
            q.number("offset")?.unwrap_or(0),
            limit.unwrap_or(usize::MAX),
            true,
            !q.flag("respectGitignore"),
        )?;
        let entries=page.entries.into_iter().map(|item|json!({
            "name":item.name,"path":display(&self.workspace.root().join(item.path)),"isDirectory":item.is_directory,"isFile":item.is_file,"isSymbolicLink":item.is_symbolic_link
        })).collect::<Vec<_>>();
        Ok(
            json!({"path":display(&path),"entries":entries,"nextOffset":page.next_offset,"skipped":page.skipped}),
        )
    }

    fn find(&self, q: &Params, stop: &AtomicBool) -> io::Result<Value> {
        let dir = q
            .get("location[directory]")
            .or_else(|| q.get("directory"))
            .or_else(|| q.get("path"))
            .unwrap_or(".");
        let project = Workspace::open(&self.workspace.resolve(Path::new(dir))?)?;
        let kind = if q.flag("content") {
            SearchKind::Content
        } else {
            match q.get("type") {
                Some("directory") => SearchKind::Directory,
                Some("file") => SearchKind::Path,
                _ => SearchKind::All,
            }
        };
        let request = Search {
            kind,
            query: q.get("query").unwrap_or_default().to_string(),
            case_sensitive: q.flag("caseSensitive"),
            regex: q.flag("regex"),
            include_hidden: true,
            include_ignored: false,
            offset: q.number("offset")?.unwrap_or(0),
            limit: q.number("limit")?.unwrap_or(100).clamp(1, 1000),
        };
        let page = project.search(&request, stop)?;
        let mut result = json!({"root":display(project.root()),"nextOffset":page.next_offset,"skipped":page.skipped,"truncated":page.next_offset.is_some()});
        let mut data = vec![];
        let mut files = vec![];
        for hit in page.entries {
            let rel = hit.path.to_string_lossy().replace('\\', "/");
            if matches!(kind, SearchKind::Content) {
                files.push(json!({"path":rel,"relativePath":rel,"line":hit.line,"column":hit.column,"text":hit.snippet}));
                continue;
            }
            let ty = if hit.is_directory {
                "directory"
            } else {
                "file"
            };
            data.push(json!({"path":rel,"type":ty}));
            files.push(json!({"name":hit.path.file_name().and_then(|s|s.to_str()),"relativePath":rel,"path":display(&project.root().join(&hit.path)),"type":ty}));
        }
        if matches!(kind, SearchKind::Content) {
            result["matches"] = Value::Array(files)
        } else {
            result["count"] = json!(files.len());
            result["files"] = Value::Array(files);
            result["data"] = Value::Array(data);
        }
        Ok(result)
    }

    fn stat(&self, q: &Params) -> io::Result<Value> {
        let path = self.workspace.resolve(q.path()?)?;
        let metadata = fs::metadata(&path)?;
        if !metadata.is_file() {
            return Ok(json!({
                "path": display(&path),
                "filename": path.file_name().and_then(|s| s.to_str()),
                "isFile": false,
                "isDirectory": metadata.is_dir(),
            }));
        }
        let mut file = fs::File::open(&path)?;
        let meta = file.metadata()?;
        let mut prefix = Vec::new();
        let binary = binary_prefix(&mut file, &mut prefix)?;
        let modified = meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let mut result = json!({"path":display(&path),"filename":path.file_name().and_then(|s|s.to_str()),"size":meta.len(),"mtimeMs":modified,"isFile":true,"isBinary":binary,"mimeType":mime(&path)});
        if q.flag("fingerprint") {
            if meta.len() > 32 * 1024 * 1024 {
                return Err(invalid("file exceeds fingerprint limit"));
            }
            use sha2::{Digest, Sha256};
            let mut digest = Sha256::new();
            digest.update(prefix);
            let mut chunk = [0; 64 * 1024];
            loop {
                let n = file.read(&mut chunk)?;
                if n == 0 {
                    break;
                }
                digest.update(&chunk[..n]);
            }
            let hash = digest
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            result["sha256"] = json!(hash);
        }
        Ok(result)
    }

    fn read(&self, path: &Path) -> io::Result<Value> {
        let doc = self.workspace.read(path)?;
        Ok(Value::String(doc.content))
    }

    fn write(&self, path: &Path, body: &Value) -> io::Result<Value> {
        let content = body["content"]
            .as_str()
            .ok_or_else(|| invalid("missing file content"))?;
        match body.get("createOnly") {
            Some(Value::Bool(true)) if body.get("revision").is_some() => {
                return Err(invalid("createOnly conflicts with revision"));
            }
            Some(Value::Bool(_)) | None => {}
            _ => return Err(invalid("invalid createOnly")),
        }
        let expected = body
            .get("revision")
            .map(|v| v.as_str().ok_or_else(|| invalid("invalid revision")))
            .transpose()?;
        let doc = if let Some(revision) = expected {
            self.workspace.save_editor(path, content, revision)?
        } else {
            self.workspace.save_as(path, content)?
        };
        let result = json!({"success":true,"path":display(&self.workspace.root().join(&doc.path)),"revision":doc.revision});
        Ok(result)
    }
}
