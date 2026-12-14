use super::{expose, invalid, lock, read, write, Application, WRITES};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{Error, ErrorKind, Result},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const BASE: &str = "/api/gcode/workspaces";
const MAX_PATHS: usize = 24;

fn decode(raw: &str) -> Result<String> {
    if raw.is_empty()
        || raw.contains('/')
        || raw.split('%').skip(1).any(|tail| {
            tail.as_bytes()
                .get(..2)
                .is_none_or(|p| !p.iter().all(u8::is_ascii_hexdigit))
        })
    {
        return Err(invalid());
    }
    let query = format!("id={}", raw.replace('+', "%2B").replace('&', "%26"));
    url::form_urlencoded::parse(query.as_bytes())
        .next()
        .map(|(_, id)| id.into_owned())
        .filter(|id| !id.contains('\u{fffd}') && !id.chars().any(char::is_control))
        .ok_or_else(invalid)
}

fn display(path: &Path) -> Result<String> {
    let raw = path.to_str().ok_or_else(invalid)?;
    #[cfg(windows)]
    {
        if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
            return Ok(format!("//{}", unc.replace('\\', "/")));
        }
        Ok(raw.strip_prefix(r"\\?\").unwrap_or(raw).replace('\\', "/"))
    }
    #[cfg(not(windows))]
    {
        Ok(raw.into())
    }
}

fn directories(value: &Value, create: bool) -> Result<Vec<String>> {
    let entries = value
        .as_array()
        .filter(|a| a.len() <= MAX_PATHS)
        .ok_or_else(invalid)?;
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for entry in entries {
        let raw = entry
            .as_str()
            .map(str::trim)
            .filter(|s| !s.chars().any(char::is_control))
            .ok_or_else(invalid)?;
        let path = Path::new(raw);
        if !path.is_absolute() {
            return Err(invalid());
        }
        let canonical = path.canonicalize()?;
        if !canonical.is_dir() {
            return Err(invalid());
        }
        if seen.insert(canonical.clone()) {
            result.push(display(if create { &canonical } else { path })?);
        } else if !create {
            return Err(invalid());
        }
    }
    Ok(result)
}

fn backing(data: &Path, id: &str) -> Result<String> {
    let name = if id
        .strip_prefix("ws_")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        id.to_owned()
    } else {
        let digest: String = Sha256::digest(id.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("legacy-{digest}")
    };
    let root = data.canonicalize()?;
    let path = root.join("workspaces").join(name);
    for dir in [path.parent().ok_or_else(invalid)?, &path] {
        match fs::create_dir(dir) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
        if !fs::symlink_metadata(dir)?.is_dir() || dir.canonicalize()? != dir {
            return Err(invalid());
        }
    }
    display(&path)
}

impl Application {
    pub fn workspaces(&self, method: &str, path: &str, body: &Value) -> Option<Result<Value>> {
        let suffix = path.split('?').next()?.strip_prefix(BASE)?;
        match (method, suffix) {
            ("POST", "") => Some(self.save_workspace(None, body)),
            ("PATCH", tail) if tail.starts_with('/') => {
                Some(decode(&tail[1..]).and_then(|id| self.save_workspace(Some(id), body)))
            }
            _ => None,
        }
    }
    fn save_workspace(&self, id: Option<String>, body: &Value) -> Result<Value> {
        let create = id.is_none();
        let fields = body.as_object().ok_or_else(invalid)?;
        for (key, v) in fields {
            match key.as_str() {
                "paths" => (),
                "label" if create => (),
                "activate" | "prepend" if create && v.is_boolean() => (),
                "createWorkspace" if create && v == true => (),
                _ => return Err(invalid()),
            }
        }
        let paths = directories(&body["paths"], create)?;
        let settings_path = self.home.join(".gcode/settings.json");
        let _guard = lock(&WRITES)?;
        let mut data = read(&settings_path)?;
        let rows = data
            .entry("projects")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(invalid)?;
        let index = if let Some(id) = id {
            let index = rows
                .iter()
                .position(|p| p["id"] == id)
                .ok_or_else(|| Error::from(ErrorKind::NotFound))?;
            if !rows[index]["hostId"].is_null() {
                return Err(invalid());
            }
            index
        } else {
            let label = body["label"]
                .as_str()
                .map(str::trim)
                .filter(|s| {
                    !s.is_empty()
                        && s.encode_utf16().count() <= 80
                        && !s.chars().any(char::is_control)
                })
                .ok_or_else(invalid)?;
            let random = gcode_sessions::new_message_id()?;
            let id = format!("ws_{}", random.trim_start_matches("msg_"));
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            let index = if body["prepend"] == true {
                0
            } else {
                rows.len()
            };
            rows.insert(
                index,
                json!({"id":id,"label":label,"addedAt":now,"lastOpenedAt":now}),
            );
            index
        };
        let row = &mut rows[index];
        let id = row["id"].as_str().ok_or_else(invalid)?.to_owned();
        let primary = match paths.first() {
            Some(first) => first.clone(),
            None => backing(&self.sessions.data_dir(), &id)?,
        };
        row["path"] = json!(primary);
        row["paths"] = json!(paths);
        if create && body["activate"] == true {
            data.insert("activeProjectId".into(), json!(id));
        }
        let settings = expose(&data)?;
        write(&settings_path, &data)?;
        Ok(json!({"project":settings["projects"][index],"created":create,"settings":settings}))
    }
}
