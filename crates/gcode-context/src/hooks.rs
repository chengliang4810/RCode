use crate::markdown::{invalid, read_markdown, read_text};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

mod process;

pub const SUPERPOWERS_COMMIT: &str = "522986dabe61efd8bee711a6ffe30df679cf6195";
pub const PONYTAIL_COMMIT: &str = "4b36f09c2754e7663f93afe1ee8b79b684e59356";
const MAX_OUTPUT: usize = 1 << 20;

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum HookEvent {
    Context,
    Start,
    Resume,
    Submitted,
    Restored,
    Child,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Ponytail {
    Lite,
    Full,
    Ultra,
}

impl Ponytail {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lite => "lite",
            Self::Full => "full",
            Self::Ultra => "ultra",
        }
    }
}

pub struct HookInput<'a> {
    pub session_id: &'a str,
    pub prompt: &'a str,
    pub events: &'a [HookEvent],
    pub ponytail: Option<Ponytail>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookFailureKind {
    Configuration,
    Timeout,
    Cancelled,
    OutputLimit,
    InvalidEncoding,
    Unavailable,
    Execution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookFailure {
    pub event: HookEvent,
    pub kind: HookFailureKind,
}

#[derive(Debug, Default)]
pub struct HookOutput {
    pub context: String,
    pub errors: Vec<String>,
    pub failures: Vec<HookFailure>,
    pub cancelled: bool,
    event_text: std::ops::Range<usize>,
}

impl HookOutput {
    fn failure(&mut self, event: HookEvent, kind: HookFailureKind) {
        let failure = HookFailure { event, kind };
        if !self.failures.contains(&failure) {
            self.failures.push(failure);
        }
    }

    fn append(&mut self, value: io::Result<String>, label: &str, event: HookEvent) {
        match value {
            Err(err) => {
                let kind = match err.kind() {
                    io::ErrorKind::TimedOut => HookFailureKind::Timeout,
                    io::ErrorKind::Interrupted => HookFailureKind::Cancelled,
                    io::ErrorKind::FileTooLarge => HookFailureKind::OutputLimit,
                    io::ErrorKind::InvalidData => HookFailureKind::InvalidEncoding,
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied => {
                        HookFailureKind::Unavailable
                    }
                    _ => HookFailureKind::Execution,
                };
                self.failure(event, kind);
                self.errors.push(format!("{label}: {err}"));
            }
            Ok(body) => {
                let text = body.trim();
                if text.is_empty() {
                    return;
                }
                let separator = if self.context.is_empty() { "" } else { "\n\n" };
                if self.context.len() + separator.len() + text.len() > MAX_OUTPUT {
                    self.failure(event, HookFailureKind::OutputLimit);
                    self.errors
                        .push(format!("{label}: hook context exceeds 1 MiB"));
                    return;
                }
                self.context.push_str(separator);
                self.context.push_str(text);
            }
        }
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Integration {
    root: Option<PathBuf>,
    enabled: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Config {
    hooks: Vec<ConfigHook>,
    superpowers: Option<Integration>,
    ponytail: Option<Integration>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct ConfigHook {
    id: String,
    name: String,
    command: String,
    dir: PathBuf,
    project: PathBuf,
    scope: String,
    events: Vec<HookEvent>,
    enabled: Option<bool>,
    timeout: Option<String>,
    max_output: usize,
}

#[derive(Debug)]
struct Hook {
    key: String,
    name: String,
    command: String,
    dir: PathBuf,
    events: Vec<HookEvent>,
    timeout: Duration,
    max_output: usize,
}

fn timeout(value: Option<&str>) -> io::Result<Duration> {
    let Some(raw) = value else {
        return Ok(Duration::from_secs(5));
    };
    let (number, scale) = if let Some(ms) = raw.strip_suffix("ms") {
        (ms, 0.001)
    } else if let Some(sec) = raw.strip_suffix('s') {
        (sec, 1.0)
    } else if let Some(min) = raw.strip_suffix('m') {
        (min, 60.0)
    } else {
        return Err(invalid("expected timeout in ms, s, or m"));
    };
    let seconds = number
        .parse::<f64>()
        .map_err(|_| invalid("invalid timeout"))?
        * scale;
    if !seconds.is_finite() || seconds <= 0.0 {
        return Err(invalid("invalid timeout"));
    }
    Ok(Duration::from_secs_f64(seconds.clamp(0.001, 30.0)))
}

impl ConfigHook {
    fn resolve(mut self, project: &Path, index: usize) -> io::Result<Option<Hook>> {
        if self.enabled == Some(false) {
            return Ok(None);
        }
        match self.scope.as_str() {
            "" | "global" if self.project.as_os_str().is_empty() => {}
            "project" if self.project.is_absolute() => {
                let scope = std::path::absolute(&self.project)?;
                if scope != project
                    && !(cfg!(windows)
                        && scope.as_os_str().eq_ignore_ascii_case(project.as_os_str()))
                {
                    return Ok(None);
                }
            }
            _ => return Err(invalid("invalid hook scope or project path")),
        }
        if self.command.trim().is_empty() {
            return Err(invalid("missing hook command"));
        }
        if self.events.is_empty() {
            self.events.push(HookEvent::Context);
        }
        let key = if self.id.is_empty() {
            format!("{}\0{}", self.name, self.command)
        } else {
            self.id
        };
        if self.name.is_empty() {
            self.name = format!("hook-{}", index + 1);
        }
        Ok(Some(Hook {
            key,
            name: self.name,
            command: self.command,
            dir: project.join(self.dir),
            events: self.events,
            timeout: timeout(self.timeout.as_deref())?,
            max_output: if self.max_output == 0 {
                64 << 10
            } else {
                self.max_output.min(MAX_OUTPUT)
            },
        }))
    }
}

#[derive(Debug, Default)]
pub struct HookRegistry {
    project: PathBuf,
    hooks: Vec<Hook>,
    superpowers: Option<String>,
    ponytail: Option<String>,
    issues: Vec<String>,
}

fn integration(config: Option<Integration>, root: &Path, name: &str) -> io::Result<Option<String>> {
    let Some(config) = config else {
        return Ok(None);
    };
    if config.enabled == Some(false) {
        return Ok(None);
    }
    let dir = config.root.map_or_else(
        || root.to_owned(),
        |value| root.parent().unwrap().join(value),
    );
    let path = dir.join("skills").join(name).join("SKILL.md");
    let (_, body) = read_markdown(&path)?;
    if body.is_empty() || body.len() > MAX_OUTPUT {
        return Err(invalid("invalid hook skill size"));
    }
    Ok(Some(body))
}

impl HookRegistry {
    pub(crate) fn invalid_config() -> Self {
        Self {
            issues: vec!["Invalid hook configuration".into()],
            ..Self::default()
        }
    }

    pub fn load(home: &Path, project: &Path) -> io::Result<Self> {
        if project.as_os_str().is_empty() || home.as_os_str().is_empty() {
            return Err(invalid("missing home or project path"));
        }
        let project = std::path::absolute(project)?;
        let root = std::path::absolute(home)?.join(".gcode");
        let path = root.join("hooks.json");
        let config: Config = if path.try_exists()? {
            serde_json::from_str(&read_text(&path)?).map_err(|e| {
                invalid(&format!(
                    "invalid hooks.json at {}:{}",
                    e.line(),
                    e.column()
                ))
            })?
        } else {
            Config::default()
        };
        let mut hooks = Vec::new();
        let mut issues = Vec::new();
        for (index, entry) in config.hooks.into_iter().enumerate() {
            match entry.resolve(&project, index) {
                Ok(Some(hook)) => hooks.push(hook),
                Ok(None) => {}
                Err(err) => issues.push(format!("hook {}: {err}", index + 1)),
            }
        }
        let mut load = |cfg, dir: &str, skill: &str| match integration(cfg, &root.join(dir), skill)
        {
            Ok(body) => body,
            Err(err) => {
                issues.push(format!("{dir}: {err}"));
                None
            }
        };
        let superpowers = load(config.superpowers, "superpowers", "using-superpowers");
        let ponytail = match config.ponytail {
            None => Some(String::new()),
            configured => load(configured, "ponytail", "ponytail"),
        };
        Ok(Self {
            project,
            hooks,
            superpowers,
            ponytail,
            issues,
        })
    }

    pub async fn run(&self, input: &HookInput<'_>, cancel: &AtomicBool) -> HookOutput {
        self.run_with_previous(input, cancel, None).await
    }

    pub async fn run_with_previous(
        &self,
        input: &HookInput<'_>,
        cancel: &AtomicBool,
        previous: Option<HookOutput>,
    ) -> HookOutput {
        let mut output = HookOutput {
            errors: self.issues.clone(),
            ..HookOutput::default()
        };
        let mut previous = previous.filter(|output| !output.cancelled);
        let mut seen = HashSet::new();
        if !self.issues.is_empty() {
            output.failure(HookEvent::Context, HookFailureKind::Configuration);
        }
        for event in std::iter::once(HookEvent::Context).chain(input.events.iter().copied()) {
            for hook in &self.hooks {
                if cancel.load(Ordering::Acquire) {
                    output.cancelled = true;
                    return output;
                }
                if !hook.events.contains(&event) || !seen.insert(&hook.key) {
                    continue;
                }
                let result = process::run(&self.project, hook, event, input, cancel).await;
                output.append(result, &hook.name, event);
            }
            if event == HookEvent::Context {
                output.event_text.start = output.context.len();
                if let Some(prior) = previous.take() {
                    output.append(
                        prior
                            .context
                            .get(prior.event_text)
                            .map(str::to_owned)
                            .ok_or_else(|| invalid("invalid prior hook output")),
                        "previous events",
                        HookEvent::Submitted,
                    );
                }
            }
        }
        output.event_text.end = output.context.len();
        if cancel.load(Ordering::Acquire) {
            output.cancelled = true;
            return output;
        }
        if let Some(body) = &self.superpowers {
            output.append(Ok(format!(
                "<superpowers>\nThe using-superpowers skill is already loaded. Do not reload it.\n\n{body}\n\n\
                 Use read on SKILL.md for Skill, todo for TodoWrite, and subagent for Task only at the top level. \
                 Use only the tools declared for this request.\n</superpowers>"
            )),"superpowers", HookEvent::Context);
        }
        if let (Some(mode), Some(body)) = (input.ponytail, &self.ponytail) {
            let mode = mode.as_str();
            output.append(Ok(format!(
                "<ponytail mode=\"{mode}\">\nApply Ponytail's {mode} level rules for this request. \
                 Keep the response concise, avoid speculative edits, and verify changes before claiming success.\n\n{body}\n</ponytail>"
            )),"ponytail", HookEvent::Context);
        }
        output
    }
}
