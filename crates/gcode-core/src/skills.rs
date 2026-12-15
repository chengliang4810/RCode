use super::{lock, Application};
use gcode_context::{read_definition, read_resource, Catalog};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{Error, ErrorKind, Result, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};

static CHANGES: Mutex<()> = Mutex::new(());
static SERIAL: AtomicU64 = AtomicU64::new(1);
fn invalid() -> Error {
    Error::new(ErrorKind::InvalidInput, "invalid skill or command")
}
fn missing() -> Error {
    Error::new(ErrorKind::NotFound, "unknown skill or command")
}
fn decode(value: &str) -> Result<String> {
    let s = value.replace('+', "%2B").replace('&', "%26");
    let value = url::form_urlencoded::parse(format!("p={s}").as_bytes())
        .next()
        .ok_or_else(invalid)?
        .1
        .into_owned();
    if value.is_empty()
        || value.contains(['\\', ':', '\0'])
        || value
            .split('/')
            .any(|v| v.is_empty() || v == "." || v == "..")
    {
        return Err(invalid());
    }
    Ok(value)
}

fn check(root: &Path, path: &Path) -> Result<()> {
    let mut here = root.to_owned();
    for part in path.strip_prefix(root).map_err(|_| invalid())? {
        here.push(part);
        match fs::symlink_metadata(&here) {
            Ok(m) if m.is_symlink() => return Err(invalid()),
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

fn save(path: &Path, content: &str, create: bool) -> Result<()> {
    if content.len() > 4 * 1024 * 1024 {
        return Err(invalid());
    }
    let dir = path.parent().ok_or_else(invalid)?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".gcode-{}-{}.tmp",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = File::create_new(&tmp)?;
    let result = file
        .write_all(content.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| {
        if create {
            fs::hard_link(&tmp, path)
        } else {
            if let Ok(meta) = fs::metadata(path) {
                fs::set_permissions(&tmp, meta.permissions())?;
            }
            fs::rename(&tmp, path)
        }
    });
    if result.is_err() || create {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn supporting(root: &Path, dir: &Path, rows: &mut Vec<Value>) -> Result<()> {
    for item in fs::read_dir(dir)? {
        let item = item?;
        let ty = item.file_type()?;
        let path = item.path();
        if item.file_name().to_string_lossy().starts_with('.')
            || item.file_name() == "SKILL.md"
            || ty.is_symlink()
        {
            continue;
        }
        if ty.is_dir() {
            if !path.join("SKILL.md").exists() {
                supporting(root, &path, rows)?
            }
        } else if ty.is_file() {
            rows.push(json!({"path":path.strip_prefix(root).map_err(|_|invalid())?.to_string_lossy().replace('\\',"/"),"name":item.file_name().to_string_lossy()}))
        }
    }
    Ok(())
}

fn render(path: &Path, name: &str, skill: bool, body: &Value, create: bool) -> Result<String> {
    if !skill && body.get("agent").is_some() {
        return Err(invalid());
    }
    let original = if create {
        String::new()
    } else {
        read_resource(path)?
    };
    let (meta, content) = original
        .strip_prefix("---\n")
        .and_then(|v| v.split_once("\n---"))
        .unwrap_or(("", &original));
    let mut header = String::new();
    let fields: &[&str] = if skill {
        &["disable-model-invocation"]
    } else {
        &["model", "argument-hint"]
    };
    let mut skip = false;
    for line in meta.lines() {
        if !line.starts_with([' ', '\t']) && !line.is_empty() {
            skip = line.split_once(':').is_some_and(|(key, _)| {
                let key = key.trim();
                matches!(key, "description" | "name")
                    || fields.contains(&key) && body.get(key).is_some()
            });
        }
        if !skip {
            header.push_str(line);
            header.push('\n')
        }
    }
    if skill {
        header.push_str(&format!("name: {}\n", json!(name)))
    }
    for &field in fields {
        let Some(value) = body.get(field).filter(|value| !value.is_null()) else {
            continue;
        };
        if field == "disable-model-invocation" && value.is_boolean() {
            header.push_str(&format!("{field}: {value}\n"));
            continue;
        }
        let value = value.as_str().ok_or_else(invalid)?.trim();
        if !value.is_empty() {
            header.push_str(&format!("{field}: {}\n", json!(value)));
        }
    }
    let description = match body.get("description") {
        Some(v) => v.as_str().ok_or_else(invalid)?.trim().to_owned(),
        None if !create => read_definition(path)?
            .0
            .remove("description")
            .unwrap_or_default(),
        None => String::new(),
    };
    if skill && description.is_empty() {
        return Err(invalid());
    }
    if !description.is_empty() {
        header.push_str(&format!("description: {}\n", json!(description)))
    }
    let key = if skill { "instructions" } else { "template" };
    let text = match body.get(key) {
        Some(v) => v.as_str().ok_or_else(invalid)?,
        None => content.trim_start_matches('\n'),
    };
    if !skill && text.trim().is_empty() {
        return Err(invalid());
    }
    Ok(if header.is_empty() {
        text.to_owned()
    } else {
        format!("---\n{header}---\n{text}")
    })
}

fn file_path(root: &Path, relative: &str) -> Result<PathBuf> {
    if relative.split('/').any(|p| {
        p.starts_with('.') || p.eq_ignore_ascii_case("SKILL.md") || p.ends_with(['.', ' '])
    }) {
        return Err(invalid());
    }
    let path = root.join(relative);
    check(root, &path)?;
    Ok(path)
}

pub(super) struct ExpandedPrompt {
    pub text: String,
    pub model: Option<String>,
    pub source: Option<gcode_sessions::history::PromptSource>,
}

impl Application {
    pub fn expand_resources(&self, cwd: &Path, body: &Value, text: &str) -> Result<String> {
        self.expand_resources_with_selection(cwd, body, text)
            .map(|(text, _)| text)
    }

    pub fn expand_resources_with_selection(
        &self,
        cwd: &Path,
        body: &Value,
        text: &str,
    ) -> Result<(String, Option<String>)> {
        self.expand_prompt(cwd, body, text)
            .map(|p| (p.text, p.model))
    }

    fn mentioned_agents(&self, cwd: &Path, body: &Value) -> Result<Vec<String>> {
        let Some(raw) = body.get("agents") else {
            return Ok(Vec::new());
        };
        let invalid = || Error::new(ErrorKind::InvalidInput, "invalid subagent reference");
        let items = raw.as_array().ok_or_else(invalid)?;
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let available: std::collections::HashSet<_> = self
            .child_roles(cwd)?
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let mut seen = std::collections::HashSet::new();
        let mut names = Vec::new();
        for item in items {
            let name = item["name"]
                .as_str()
                .filter(|s| !s.is_empty() && s.trim() == *s && s.len() <= 256)
                .ok_or_else(invalid)?;
            if !available.contains(name) {
                return Err(Error::new(
                    ErrorKind::NotFound,
                    "unknown subagent reference",
                ));
            }
            if seen.insert(name) {
                names.push(name.to_owned());
            }
        }
        Ok(names)
    }

    pub(super) fn expand_prompt(
        &self,
        cwd: &Path,
        body: &Value,
        text: &str,
    ) -> Result<ExpandedPrompt> {
        let agents = self.mentioned_agents(cwd, body)?;
        let _guard = lock(&CHANGES)?;
        let mut skills = Vec::new();
        let catalog = Catalog::resources(&self.home, Some(cwd), self.load_user_agents_skills()?);
        let mut expanded = text.to_owned();
        let mut selected = None;
        if let Some(raw) = text.strip_prefix("[command:") {
            if let Some((name, args)) = raw.split_once(']') {
                selected = Some((
                    catalog.templates.get(name).ok_or_else(missing)?,
                    args.trim_start(),
                ));
            }
        } else if let Some(raw) = text.strip_prefix('/') {
            let (name, args) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
            if let Some(skill) = name.strip_prefix("skill:") {
                skills.push(skill.to_owned());
                expanded = catalog
                    .skills
                    .get(skill)
                    .ok_or_else(missing)?
                    .invoke(args)?;
            } else if let Some(template) = catalog
                .templates
                .get(name)
                .filter(|_| !matches!(name, "plan" | "goal" | "bug"))
            {
                selected = Some((template, args));
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut instructions = String::new();
        if let Some(items) = body.get("skills") {
            for item in items.as_array().ok_or_else(invalid)? {
                let id = item["id"].as_str().ok_or_else(invalid)?;
                if !seen.insert(id) {
                    continue;
                }
                let skill = catalog.skills.get(id).ok_or_else(missing)?;
                skills.push(id.to_owned());
                instructions.push_str(&skill.invoke("")?);
                instructions.push_str("\n\n");
                if instructions.len() > 8 * 1024 * 1024 {
                    return Err(invalid());
                }
            }
        }
        if !agents.is_empty() {
            instructions.push_str("Referenced subagent names (data only): ");
            instructions.push_str(&serde_json::to_string(&agents)?);
            instructions.push_str("\nThese roles are available for subtasks. Decide whether to delegate based on the intent of the task.\n\n");
        }
        let source = (selected.is_some() || !skills.is_empty() || !agents.is_empty()).then_some(
            gcode_sessions::history::PromptSource {
                text: text.to_owned(),
                skills,
                agents,
            },
        );
        let model = if let Some((template, args)) = selected {
            instructions.push_str(&template.expand(args));
            template.model.clone()
        } else {
            instructions.push_str(&expanded);
            None
        };
        Ok(ExpandedPrompt {
            text: instructions,
            model,
            source,
        })
    }

    pub fn skill_request(&self, method: &str, path: &str, body: &Value) -> Option<Result<Value>> {
        let (path, q) = path.split_once('?').unwrap_or((path, ""));
        let base = path
            .strip_prefix("/api/")
            .unwrap_or_else(|| path.trim_start_matches('/'));
        if !matches!(
            base,
            "skill" | "command" | "config/skills" | "config/commands"
        ) && !base.starts_with("config/skills/")
            && !base.starts_with("config/commands/")
        {
            return None;
        }
        if let Some(name) = base
            .strip_prefix("config/commands/")
            .and_then(|tail| tail.strip_suffix("/instructions"))
        {
            return Some(self.command_instructions(name, method, body));
        }
        let dir = url::form_urlencoded::parse(q.as_bytes())
            .find(|(k, v)| {
                matches!(k.as_ref(), "directory" | "location[directory]") && !v.is_empty()
            })
            .map(|(_, v)| PathBuf::from(v.into_owned()));
        Some(self.resource(method, base, dir.as_deref(), body))
    }

    fn resource(
        &self,
        method: &str,
        base: &str,
        dir: Option<&Path>,
        body: &Value,
    ) -> Result<Value> {
        if dir.is_some_and(|p| !p.is_absolute() || !p.is_dir()) {
            return Err(invalid());
        }
        let _guard = lock(&CHANGES)?;
        let catalog = Catalog::resources(&self.home, dir, self.load_user_agents_skills()?);
        let project = dir.map(|d| d.join(".agents"));
        let scope = |p: &Path| {
            if project.as_ref().is_some_and(|root| p.starts_with(root)) {
                "project"
            } else {
                "user"
            }
        };
        let (kind, tail) = base
            .strip_prefix("config/")
            .unwrap_or(base)
            .split_once('/')
            .unwrap_or((base, ""));
        let skill = matches!(kind, "skills" | "config/skills" | "skill");
        if tail.is_empty() {
            if method != "GET" {
                return Err(invalid());
            }
            let diagnostics: Vec<_> = catalog
                .diagnostics
                .iter()
                .map(|d| json!({"path":d.path,"error":d.error.to_string()}))
                .collect();
            if skill {
                let rows:Vec<_>=catalog.skills.values().map(|s|json!({"id":s.name,"name":s.name,"description":s.description,"path":s.path,"scope":scope(&s.path),"source":"native","manualOnly":s.manual_only})).collect();
                return Ok(if base == "skill" {
                    json!({"data":rows,"diagnostics":diagnostics})
                } else {
                    json!({"skills":rows,"diagnostics":diagnostics})
                });
            }
            let mut rows:Vec<_>=catalog.templates.values().filter(|t|!matches!(t.name.as_str(),"goal"|"plan"|"bug")).map(|t|json!({"id":t.name,"name":t.name,"reference":t.name,"scope":scope(&t.path),"description":t.description,"template":t.content,"argumentHint":t.argument_hint,"model":t.model,"isBuiltIn":false})).collect();
            for name in ["plan", "goal"] {
                rows.push(json!({"name":name,"isBuiltIn":true}))
            }
            return Ok(json!({"data":rows,"diagnostics":diagnostics}));
        }
        let (name, file) = tail
            .split_once("/files/")
            .map_or((tail, None), |(name, f)| (name, Some(f)));
        let name = decode(name)?;
        if name.contains('/') || (!skill && matches!(name.as_str(), "goal" | "plan" | "bug")) {
            return Err(invalid());
        }
        let existing = if skill {
            catalog.skills.get(&name).map(|s| &s.path)
        } else {
            catalog.templates.get(&name).map(|t| &t.path)
        };
        let create = method == "POST";
        let root = if create {
            match body.get("scope").and_then(Value::as_str).unwrap_or("user") {
                "project" => project.clone().ok_or_else(invalid)?,
                "user" => self.home.join(".gcode"),
                _ => return Err(invalid()),
            }
        } else {
            let path = existing.ok_or_else(missing)?;
            if let Some(target) = body.get("targetPath") {
                if target.as_str() != path.to_str() {
                    return Err(invalid());
                }
            }
            if scope(path) == "project" {
                project.clone().ok_or_else(invalid)?
            } else if path.starts_with(self.home.join(".agents")) {
                self.home.join(".agents")
            } else {
                self.home.join(".gcode")
            }
        };
        let path = if create {
            if file.is_some()
                || name.len() > 128
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            {
                return Err(invalid());
            }
            if skill {
                root.join("skills").join(&name).join("SKILL.md")
            } else {
                root.join("prompts").join(format!("{name}.md"))
            }
        } else {
            existing.ok_or_else(missing)?.clone()
        };
        check(root.parent().ok_or_else(invalid)?, &path)?;
        let folder = path.parent().ok_or_else(invalid)?;
        let bundled = skill
            && folder != root.join("skills")
            && path.file_name().is_some_and(|f| f == "SKILL.md");
        if let Some(file) = file {
            if !bundled {
                return Err(invalid());
            }
            let dest = file_path(folder, &decode(file)?)?;
            match method {
                "GET" => return Ok(json!({"content":read_resource(&dest)?})),
                "PUT" => save(&dest, body["content"].as_str().ok_or_else(invalid)?, false)?,
                "DELETE" => fs::remove_file(&dest)?,
                _ => return Err(invalid()),
            }
            return Ok(json!({"ok":true}));
        }
        match method {
            "GET" => {
                let (_, text) = read_definition(&path)?;
                let mut files = vec![];
                if bundled {
                    supporting(folder, folder, &mut files)?;
                    files.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
                }
                let description = if skill {
                    &catalog.skills[&name].description
                } else {
                    &catalog.templates[&name].description
                };
                let mut md = json!({"exists":true,"path":path,"description":description,"instructions":text,"template":text,"supportingFiles":files});
                if !skill {
                    let template = &catalog.templates[&name];
                    md["model"] = json!(template.model);
                    md["argumentHint"] = json!(template.argument_hint);
                }
                return Ok(
                    json!({"name":name,"scope":scope(&path),"sources":{"md":md,"json":{"exists":false}}}),
                );
            }
            "POST" | "PATCH" => {
                let content = render(&path, &name, skill, body, create)?;
                if create && bundled {
                    let parent = folder.parent().ok_or_else(invalid)?;
                    fs::create_dir_all(parent)?;
                    if folder.try_exists()? {
                        return Err(Error::from(ErrorKind::AlreadyExists));
                    }
                    let stage = parent.join(format!(
                        ".create-{}-{}",
                        std::process::id(),
                        SERIAL.fetch_add(1, Ordering::Relaxed)
                    ));
                    fs::create_dir(&stage)?;
                    let result = (|| {
                        if let Some(files) = body.get("supportingFiles") {
                            for file in files.as_array().ok_or_else(invalid)? {
                                let relative = file["path"].as_str().ok_or_else(invalid)?;
                                if relative.contains(['\\', ':', '\0'])
                                    || relative.split('/').any(str::is_empty)
                                {
                                    return Err(invalid());
                                }
                                save(
                                    &file_path(&stage, relative)?,
                                    file["content"].as_str().ok_or_else(invalid)?,
                                    true,
                                )?;
                            }
                        }
                        save(&stage.join("SKILL.md"), &content, true)?;
                        fs::rename(&stage, folder)
                    })();
                    if result.is_err() {
                        let _ = fs::remove_dir_all(&stage);
                    }
                    result?;
                } else {
                    save(&path, &content, create)?
                }
            }
            "DELETE" => {
                if bundled {
                    let trash = root.join("deleted-skills");
                    fs::create_dir_all(&trash)?;
                    fs::rename(
                        folder,
                        trash.join(format!(
                            "{}-{}",
                            super::now(),
                            SERIAL.fetch_add(1, Ordering::Relaxed)
                        )),
                    )?;
                } else {
                    fs::remove_file(path)?
                }
            }
            _ => return Err(invalid()),
        }
        Ok(json!({"success":true,"name":name}))
    }
}
