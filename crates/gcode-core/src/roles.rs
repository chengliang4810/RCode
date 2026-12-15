use super::{lock, settings, Application};
use serde_json::{json, Map, Value};
mod builtin;
use builtin::BUILTINS;
use std::{
    collections::BTreeSet,
    fs,
    io::{Error, ErrorKind, Result},
    path::{Path, PathBuf},
    sync::Mutex,
};

static ROLES: Mutex<()> = Mutex::new(());
type Object = Map<String, Value>;

fn builtin(name: &str) -> Option<&'static builtin::Builtin> {
    BUILTINS.iter().find(|role| role.name == name)
}

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidInput, "invalid agent configuration")
}

fn missing() -> Error {
    Error::new(ErrorKind::NotFound, "unknown agent")
}

fn check_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 256
        || name.trim() != name
        || name == "."
        || name == ".."
        || name
            .chars()
            .any(|c| c.is_control() || "/\\:?#%".contains(c))
    {
        return Err(invalid());
    }
    Ok(())
}

fn decode(raw: &str) -> Result<String> {
    if raw.contains(['&', '/']) {
        return Err(invalid());
    }
    let encoded = format!("name={}", raw.replace('+', "%2B"));
    let name = url::form_urlencoded::parse(encoded.as_bytes())
        .next()
        .ok_or_else(invalid)?
        .1
        .into_owned();
    if name.contains('\u{fffd}') {
        return Err(invalid());
    }
    check_name(&name)?;
    Ok(name)
}

fn patch(config: &mut Object, fields: &Object) -> Result<()> {
    for (key, value) in fields {
        let key = key.as_str();
        let valid = match key {
            "description" | "color" | "prompt" => value.is_string(),
            "loadProjectAgents" => value.is_boolean(),
            "steps" => value.as_u64().is_some_and(|n| n > 0),
            "model" => value.as_str().is_some_and(|model| {
                let (id, variant) = model.split_once('#').unwrap_or((model, "default"));
                id.split_once('/')
                    .is_some_and(|(p, m)| !p.is_empty() && !m.is_empty())
                    && !variant.is_empty()
                    && !variant.contains('#')
                    && !model.chars().any(char::is_whitespace)
            }),
            _ => return Err(invalid()),
        };
        if value.is_null() || (key == "model" && value == "") {
            config.remove(key);
        } else if valid {
            config.insert(key.into(), value.clone());
        } else {
            return Err(invalid());
        }
    }
    Ok(())
}

struct Store {
    file: PathBuf,
    rows: Object,
}

impl Store {
    fn open(root: &Path, relative: &str) -> Result<Self> {
        if !root.is_absolute() || !root.is_dir() {
            return Err(invalid());
        }
        let file = fs::canonicalize(root)?.join(relative);
        for path in [file.parent().ok_or_else(invalid)?, file.as_path()] {
            match fs::symlink_metadata(path) {
                Ok(m) => {
                    #[cfg(windows)]
                    {
                        use std::os::windows::fs::MetadataExt;
                        if m.file_attributes() & 0x400 != 0 {
                            return Err(invalid());
                        }
                    }
                    if m.is_symlink()
                        || (path == file && !m.is_file())
                        || (path != file && !m.is_dir())
                    {
                        return Err(invalid());
                    }
                }
                Err(e) if e.kind() == ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        let mut rows = settings::read(&file)?;
        for row in rows.values_mut() {
            let config = row.as_object_mut().ok_or_else(invalid)?;
            config.remove("hidden");
            config.remove("disabled");
        }
        for (name, config) in &rows {
            check_name(name)?;
            let mut normalized = Object::new();
            patch(&mut normalized, config.as_object().ok_or_else(invalid)?)?;
            if config.as_object() != Some(&normalized) {
                return Err(invalid());
            }
        }
        Ok(Self { file, rows })
    }

    fn write(&mut self, method: &str, name: &str, mut body: Object) -> Result<Value> {
        if method == "DELETE" {
            if !body.is_empty() {
                return Err(invalid());
            }
            self.rows.remove(name).ok_or_else(missing)?;
        } else {
            let mut config = match (method, self.rows.get(name)) {
                ("POST", Some(_)) => return Err(ErrorKind::AlreadyExists.into()),
                ("POST", None) => Object::new(),
                ("PATCH", Some(config)) => config.as_object().ok_or_else(invalid)?.clone(),
                ("PATCH", None) => return Err(missing()),
                _ => return Err(invalid()),
            };
            let native = body.remove("native").ok_or_else(invalid)?;
            if !body.is_empty() {
                return Err(invalid());
            }
            patch(&mut config, native.as_object().ok_or_else(invalid)?)?;
            self.rows.insert(name.into(), Value::Object(config));
        }
        self.persist()
    }

    fn persist(&self) -> Result<Value> {
        fs::create_dir_all(self.file.parent().ok_or_else(invalid)?)?;
        settings::write(&self.file, &self.rows)?;
        Ok(json!({"success":true}))
    }
}

struct Catalog {
    user: Store,
    project: Option<Store>,
}

impl Catalog {
    fn open(home: &Path, directory: Option<&Path>) -> Result<Self> {
        Ok(Self {
            user: Store::open(home, ".gcode/roles.json")?,
            project: directory
                .map(|dir| Store::open(dir, ".agents/gcode-roles.json"))
                .transpose()?,
        })
    }

    fn detail(&self, name: &str) -> Result<Value> {
        if let Some(config) = self.project.as_ref().and_then(|p| p.rows.get(name)) {
            return Ok(json!({"scope":"project","source":"json","config":config}));
        }
        if let Some(config) = self.user.rows.get(name) {
            if let Some(role) = builtin(name) {
                if config.as_object().is_some_and(|obj| {
                    obj.keys()
                        .all(|key| matches!(key.as_str(), "model" | "loadProjectAgents"))
                }) {
                    let mut detail = role.detail();
                    detail["config"]
                        .as_object_mut()
                        .ok_or_else(invalid)?
                        .extend(config.as_object().ok_or_else(invalid)?.clone());
                    return Ok(detail);
                }
            }
            return Ok(json!({"scope":"user","source":"json","config":config}));
        }
        builtin(name).map(|role| role.detail()).ok_or_else(missing)
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        let mut names = BTreeSet::new();
        names.extend(self.user.rows.keys().map(String::as_str));
        if let Some(project) = &self.project {
            names.extend(project.rows.keys().map(String::as_str));
        }
        let builtins = BUILTINS.iter().map(|role| role.name);
        for name in builtins.clone() {
            names.remove(name);
        }
        builtins.chain(names)
    }

    fn children(&self) -> Vec<(String, String)> {
        self.names()
            .filter_map(|name| {
                let detail = self.detail(name).ok()?;
                let config = &detail["config"];
                Some((
                    name.to_owned(),
                    config["description"]
                        .as_str()
                        .or_else(|| builtin(name).map(|role| role.description))
                        .unwrap_or_default()
                        .chars()
                        .take(256)
                        .collect(),
                ))
            })
            .collect()
    }

    fn list(&self, metadata: bool) -> Result<Value> {
        let mut agents = Object::new();
        let mut active = vec![];
        for name in self.names() {
            let detail = self.detail(name)?;
            let scope = &detail["scope"];
            let config = &detail["config"];
            let mut row = json!({"id":name,"name":name,"scope":scope,"native":true});
            for key in ["description", "model", "steps", "color"] {
                if let Some(value) = config.get(key) {
                    row[key] = value.clone();
                }
            }
            if let Some(role) = builtin(name) {
                if row["description"].is_null() {
                    row["description"] = role.description.into();
                }
            }
            let meta = if scope == "builtin" {
                row["builtin"] = true.into();
                json!({"scope":"builtin","builtin":true,"sources":{}})
            } else {
                json!({"scope":scope,"sources":{"json":{"scope":scope}}})
            };
            agents.insert(name.into(), meta);
            active.push(row);
        }
        Ok(if metadata {
            json!({"agents":agents})
        } else {
            Value::Array(active)
        })
    }
}

pub(crate) fn child(
    home: &Path,
    directory: &Path,
    name: &str,
) -> Result<gcode_coding_agent::delegate::ChildRole> {
    check_name(name)?;
    let _guard = lock(&ROLES)?;
    let detail = Catalog::open(home, Some(directory))?.detail(name)?;
    let config = &detail["config"];
    Ok(gcode_coding_agent::delegate::ChildRole {
        system: config["prompt"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| builtin(name).map(|role| role.prompt))
            .unwrap_or_default()
            .into(),
        model: config["model"].as_str().map(str::to_owned),
        steps: config["steps"].as_u64(),
        load_project_agents: config["loadProjectAgents"] == true,
        tools: builtin(name)
            .and_then(|role| role.tools)
            .map(|tools| tools.iter().map(|s| (*s).to_owned()).collect()),
    })
}

impl Application {
    pub(crate) fn child_roles(&self, directory: &Path) -> Result<Vec<(String, String)>> {
        let _guard = lock(&ROLES)?;
        Ok(Catalog::open(&self.home, Some(directory))?.children())
    }

    pub fn role_request(&self, method: &str, route: &str, body: &Value) -> Option<Result<Value>> {
        let (path, query) = route.split_once('?').unwrap_or((route, ""));
        if path != "/api/agent" && !path.starts_with("/api/config/agents/") {
            return None;
        }
        Some((|| {
            let mut directory = None;
            let metadata = method == "POST"
                && path == "/api/config/agents/metadata"
                && body.get("scope").is_none();
            let listing = (method == "GET" && path == "/api/agent") || metadata;
            for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
                if matches!(key.as_ref(), "directory" | "location[directory]") {
                    if directory.is_some()
                        || (!listing && value.is_empty())
                        || value.contains('\u{fffd}')
                    {
                        return Err(invalid());
                    }
                    directory = Some(PathBuf::from(value.into_owned()));
                }
            }
            let _guard = lock(&ROLES)?;
            let directory = directory.filter(|path| !path.as_os_str().is_empty());
            let mut catalog = Catalog::open(&self.home, directory.as_deref())?;
            match (method, path) {
                ("GET", "/api/agent") => return catalog.list(false),
                _ if metadata => {
                    for name in body["names"].as_array().ok_or_else(invalid)? {
                        check_name(name.as_str().ok_or_else(invalid)?)?;
                    }
                    return catalog.list(true);
                }
                _ => (),
            }
            let tail = path
                .strip_prefix("/api/config/agents/")
                .ok_or_else(invalid)?;
            if method == "GET" {
                return catalog.detail(&decode(tail.strip_suffix("/config").ok_or_else(invalid)?)?);
            }
            let name = decode(tail)?;
            let mut fields = body.as_object().ok_or_else(invalid)?.clone();
            if body["scope"] == "builtin" {
                let native = body["native"].as_object().ok_or_else(invalid)?;
                if method != "PATCH"
                    || fields.len() != 2
                    || native.is_empty()
                    || native.iter().any(|(key, value)| match key.as_str() {
                        "model" => false,
                        "loadProjectAgents" => !value.is_boolean(),
                        _ => true,
                    })
                    || catalog.detail(&name)?["scope"] != "builtin"
                {
                    return Err(invalid());
                }
                let existing = catalog.user.rows.get(&name).and_then(Value::as_object);
                let mut preferences = existing.cloned().unwrap_or_default();
                patch(&mut preferences, native)?;
                if preferences.get("loadProjectAgents") == Some(&Value::Bool(false)) {
                    preferences.remove("loadProjectAgents");
                }
                if preferences.is_empty() {
                    return if existing.is_some() {
                        catalog.user.write("DELETE", &name, Object::new())
                    } else {
                        Ok(json!({"success":true}))
                    };
                }
                catalog
                    .user
                    .rows
                    .insert(name.to_owned(), Value::Object(preferences));
                return catalog.user.persist();
            }
            let store = match fields.remove("scope").as_ref().and_then(Value::as_str) {
                Some("user") => &mut catalog.user,
                Some("project") => catalog.project.as_mut().ok_or_else(invalid)?,
                _ => return Err(invalid()),
            };
            store.write(method, &name, fields)
        })())
    }
}
