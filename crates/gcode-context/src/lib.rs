pub mod hooks;
mod markdown;
mod memory;
mod system;
mod template;

pub use hooks::{HookEvent, HookInput, HookOutput, HookRegistry, Ponytail};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use markdown::{invalid, read_markdown, read_text};
pub use markdown::{read_markdown as read_definition, read_text as read_resource};
pub use memory::{MemoryScope, MemoryStore};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::io;
use std::path::{absolute, Path, PathBuf};
pub use system::{request_prompt, system_prompt, system_prompt_for, tool_order};
pub use template::{Template, TemplateSelection};

#[derive(Debug)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub manual_only: bool,
}

#[derive(Debug)]
pub struct Diagnostic {
    pub path: PathBuf,
    pub error: io::Error,
}

#[derive(Debug, Default)]
pub struct Catalog {
    memory_store: Option<MemoryStore>,
    pub hooks: HookRegistry,
    pub memory: String,
    pub instructions: String,
    global_instructions: String,
    pub skills: BTreeMap<String, Skill>,
    pub templates: BTreeMap<String, Template>,
    pub diagnostics: Vec<Diagnostic>,
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn instructions(
    user: &Path,
    project: &Path,
    include_project: bool,
) -> io::Result<(String, String)> {
    let global_path = user.join("AGENTS.md");
    let mut global = String::new();
    if global_path.try_exists()? {
        let text = read_text(&global_path)?;
        let text = text.trim();
        if !text.is_empty() {
            global = format!("<addendum>\n{text}\n</addendum>");
        }
    }
    let mut full = global.clone();
    if include_project {
        let mut path = project.join("AGENTS.override.md");
        if !path.try_exists()? {
            path = project.join("AGENTS.md");
        }
        if path.try_exists()?
            && (global.is_empty() || fs::canonicalize(&path)? != fs::canonicalize(global_path)?)
        {
            let text = read_text(&path)?;
            let text = text.trim();
            if !text.is_empty() {
                if !full.is_empty() {
                    full.push_str("\n\n");
                }
                let path = xml(&path.to_string_lossy());
                full.push_str(&format!(
                    "<project_context>\nProject-specific instructions and guidelines:\n\n\
                     <project_instructions path=\"{path}\">\n{text}\n</project_instructions>\n\
                     </project_context>"
                ));
            }
        }
    }
    Ok((global, full))
}

impl Skill {
    pub fn invoke(&self, args: &str) -> io::Result<String> {
        let (_, body) = read_markdown(&self.path)?;
        let directory = self
            .path
            .parent()
            .ok_or_else(|| invalid("invalid skill path"))?;
        let mut draft = format!(
            "<skill name=\"{}\" location=\"{}\">\nReferences are relative to {}.\n\n{}\n</skill>",
            xml(&self.name),
            xml(&self.path.to_string_lossy()),
            directory.display(),
            body.trim()
        );
        if !args.trim().is_empty() {
            draft.push_str("\n\n");
            draft.push_str(args.trim());
        }
        Ok(draft)
    }
}

impl Catalog {
    /// Global ~/.gcode/AGENTS.md applies to every role. In the project root,
    /// AGENTS.override.md replaces AGENTS.md even when the override is empty.
    pub fn load(home: &Path, project: &Path, load_user_agents: bool) -> io::Result<Self> {
        let mut catalog = Self::load_child(home, project, load_user_agents, true)?;
        let memory = MemoryStore::open(home, project)?;
        catalog.memory = memory.prompt(&mut catalog.diagnostics);
        catalog.memory_store = Some(memory);
        Ok(catalog)
    }

    /// Child contexts always load global instructions and never open memory indexes.
    pub fn load_child(
        home: &Path,
        project: &Path,
        load_user_agents: bool,
        include_project: bool,
    ) -> io::Result<Self> {
        if project.as_os_str().is_empty() || home.as_os_str().is_empty() {
            return Err(invalid("home and project are required"));
        }
        let project = absolute(project)?;
        if !fs::metadata(&project)?.is_dir() {
            return Err(invalid("project is not a directory"));
        }
        let home = absolute(home)?;
        let user = home.join(".gcode");
        let (global_instructions, instructions) = instructions(&user, &project, include_project)?;
        let mut catalog = Self {
            global_instructions,
            instructions,
            ..Self::default()
        };
        catalog.hooks = catalog
            .record(
                &user.join("hooks.json"),
                HookRegistry::load(&home, &project),
            )
            .unwrap_or_else(HookRegistry::invalid_config);
        catalog.discover(&home, Some(&project), load_user_agents);
        Ok(catalog)
    }

    pub fn resources(home: &Path, project: Option<&Path>, load_user_agents: bool) -> Self {
        let mut catalog = Self::default();
        catalog.discover(home, project, load_user_agents);
        catalog
    }

    fn discover(&mut self, home: &Path, project: Option<&Path>, load_user_agents: bool) {
        let mut visited = HashSet::new();
        for root in project
            .map(|p| p.join(".agents"))
            .into_iter()
            .chain([home.join(".gcode")])
        {
            self.find_skills(&root.join("skills"), &mut visited, &mut Vec::new());
            self.find_templates(&root.join("prompts"));
        }
        if load_user_agents {
            self.find_skills(&home.join(".agents/skills"), &mut visited, &mut Vec::new());
        }
    }

    pub fn prompt(&self) -> String {
        self.prompt_for(true)
    }

    pub fn prompt_for(&self, include_skills: bool) -> String {
        self.prompt_with_memory(&self.memory, include_skills)
    }

    pub async fn refreshed_prompt(&self) -> io::Result<(String, Vec<Diagnostic>)> {
        self.refreshed_prompt_for(true).await
    }

    pub async fn refreshed_prompt_for(
        &self,
        include_skills: bool,
    ) -> io::Result<(String, Vec<Diagnostic>)> {
        let Some(store) = self.memory_store.clone() else {
            return Ok((self.prompt_for(include_skills), Vec::new()));
        };
        let (memory, diagnostics) = tokio::task::spawn_blocking(move || {
            let mut diagnostics = Vec::new();
            (store.prompt(&mut diagnostics), diagnostics)
        })
        .await
        .map_err(io::Error::other)?;
        Ok((
            self.prompt_with_memory(&memory, include_skills),
            diagnostics,
        ))
    }

    fn prompt_with_memory(&self, memory: &str, include_skills: bool) -> String {
        self.render(&self.instructions, memory, include_skills)
    }

    /// Same-directory children share the catalog but never inherit memory.
    /// Only the saved role setting can opt a child into project rules.
    pub fn child_prompt(&self, include_project: bool, include_skills: bool) -> String {
        let rules = if include_project {
            &self.instructions
        } else {
            &self.global_instructions
        };
        self.render(rules, "", include_skills)
    }

    fn render(&self, instructions: &str, memory: &str, include_skills: bool) -> String {
        let mut result = instructions.to_owned();
        if !memory.is_empty() {
            if !result.is_empty() {
                result.push_str("\n\n");
            }
            result.push_str(memory);
        }
        let mut visible = self.skills.values().filter(|s| !s.manual_only).peekable();
        if !include_skills || visible.peek().is_none() {
            return result;
        }
        if !result.is_empty() {
            result.push_str("\n\n");
        }
        result.push_str(
            "<skills>\nThe following skills provide specialized instructions for specific tasks.\n\
             Use the read tool to load a skill's file when the task matches its description.\n\
             Resolve relative paths against the skill's directory (parent of SKILL.md). \
             Use absolute paths in tool calls.\n\n<available_skills>\n",
        );
        for skill in visible {
            writeln!(
                result,
                "  <skill>\n    <name>{}</name>\n    <description>{}</description>\n    <location>{}</location>\n  </skill>",
                xml(&skill.name),
                xml(&skill.description),
                xml(&skill.path.to_string_lossy())
            ).unwrap();
        }
        result.push_str("</available_skills>\n</skills>");
        result
    }

    fn record<T>(&mut self, path: &Path, result: io::Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.diagnostics.push(Diagnostic {
                    path: path.to_owned(),
                    error,
                });
                None
            }
        }
    }

    fn entries(&mut self, dir: &Path) -> Vec<PathBuf> {
        let Some(entries) = self.record(dir, fs::read_dir(dir)) else {
            return vec![];
        };
        let mut paths: Vec<_> = entries
            .filter_map(|entry| self.record(dir, entry))
            .map(|entry| entry.path())
            .collect();
        paths.sort();
        paths
    }

    fn find_templates(&mut self, dir: &Path) {
        if self.record(dir, dir.try_exists()) != Some(true) {
            return;
        }
        for path in self.entries(dir) {
            if path.extension().is_none_or(|ext| ext != "md") || path.is_dir() {
                continue;
            }
            if let Some(template) = self.record(&path, Template::read(&path)) {
                self.templates
                    .entry(template.name.clone())
                    .or_insert(template);
            }
        }
    }

    fn find_skills(
        &mut self,
        dir: &Path,
        visited: &mut HashSet<PathBuf>,
        rules: &mut Vec<Gitignore>,
    ) {
        if self.record(dir, dir.try_exists()) != Some(true) {
            return;
        }
        let Some(id) = self.record(dir, dir.canonicalize()) else {
            return;
        };
        if !visited.insert(id) {
            return;
        }
        let paths = self.entries(dir);
        let mut builder = GitignoreBuilder::new(dir);
        for name in [".gitignore", ".ignore", ".fdignore"] {
            let path = dir.join(name);
            if paths.contains(&path) {
                if let Some(err) = builder.add(&path) {
                    self.diagnostics.push(Diagnostic {
                        path,
                        error: io::Error::other(err),
                    });
                }
            }
        }
        let Some(rule) = self.record(dir, builder.build().map_err(io::Error::other)) else {
            return;
        };
        rules.push(rule);
        let ignored = |p: &Path, directory: bool, rules: &[Gitignore]| {
            rules
                .iter()
                .rev()
                .map(|rule| rule.matched(p, directory))
                .find(|m| !m.is_none())
                .is_some_and(|m| m.is_ignore())
        };
        let skill = dir.join("SKILL.md");
        if paths.contains(&skill) && !ignored(&skill, false, rules) {
            self.add_skill(&skill, true);
            rules.pop();
            return;
        }
        for path in paths {
            let name = path.file_name().unwrap().to_string_lossy();
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            let Some(info) = self.record(&path, fs::metadata(&path)) else {
                continue;
            };
            if ignored(&path, info.is_dir(), rules) {
                continue;
            }
            if info.is_dir() {
                self.find_skills(&path, visited, rules);
            } else if rules.len() == 1 && name.ends_with(".md") {
                self.add_skill(&path, false);
            }
        }
        rules.pop();
    }

    fn add_skill(&mut self, path: &Path, declared: bool) {
        let Some((meta, _)) = self.record(path, read_markdown(path)) else {
            return;
        };
        let Some(description) = meta.get("description").filter(|s| !s.trim().is_empty()) else {
            if declared {
                self.diagnostics.push(Diagnostic {
                    path: path.into(),
                    error: invalid("missing skill description"),
                });
            }
            return;
        };
        let name = meta
            .get("name")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| {
                path.parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            });
        self.skills.entry(name.clone()).or_insert_with(|| Skill {
            name,
            description: description.clone(),
            path: path.into(),
            manual_only: meta
                .get("disable-model-invocation")
                .is_some_and(|v| v.eq_ignore_ascii_case("true")),
        });
    }
}
