use super::{
    Client, Control, Event, Inbox, Message, Profile, Progress, Run, Session, Tool, ToolCall, Usage,
};
use futures_util::{stream::FuturesUnordered, StreamExt};
use gcode_agent::{
    delegation::{Child, Mode, Pool, State, Task, DEFAULT_CONCURRENCY},
    Delivery,
};
use gcode_catalog::Pricing;
use gcode_context::Catalog;
use gcode_sessions::Body;
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::BTreeMap,
    io::{Error, Result},
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(crate) const RECURSIVE_DELEGATION: &str =
    "Recursive delegation is disabled. Tool was not executed.";

pub struct Parent<'a> {
    pub mcp: &'a [gcode_mcp::Client],
    pub profile: &'a Profile,
    pub client: &'a Client,
    pub control: &'a Control,
    pub session: &'a mut Session,
    pub turn: &'a str,
    pub system: &'a str,
    pub context: &'a Catalog,
    pub pricing: Option<&'a Pricing>,
    pub max_output: u32,
    pub context_window: u64,
    pub snapshot_root: &'a Path,
    pub progress: &'a Progress,
}

pub struct ChildModel {
    pub provider: String,
    pub client: Client,
    pub pricing: Option<Pricing>,
    pub reasoning_levels: Option<Vec<String>>,
    pub context_window: u64,
    pub max_output: u32,
}

pub struct ChildRole {
    pub load_project_agents: bool,
    pub system: String,
    pub model: Option<String>,
    pub steps: Option<u64>,
    pub tools: Option<Vec<String>>,
}

type RoleResolver = fn(&Path, &Path, &str) -> Result<ChildRole>;

pub(crate) struct Registry {
    pub(crate) charges: Option<tokio::sync::mpsc::UnboundedSender<Charge>>,
    roles: Vec<(String, String)>,
    resolve_role: Option<RoleResolver>,
    children: Mutex<BTreeMap<String, Arc<Control>>>,
    models: BTreeMap<String, BTreeMap<String, ChildModel>>,
    limit: NonZeroUsize,
    home: Option<(PathBuf, bool)>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            charges: None,
            roles: Vec::new(),
            resolve_role: None,
            children: Mutex::default(),
            models: BTreeMap::new(),
            limit: NonZeroUsize::new(DEFAULT_CONCURRENCY).unwrap(),
            home: None,
        }
    }
}

impl Registry {
    fn unregister(&self, id: &str) -> Result<Arc<Control>> {
        self.children
            .lock()
            .map_err(|_| Error::other("child registry unavailable"))?
            .remove(id)
            .ok_or_else(|| Error::other("missing child"))
    }

    fn resolve(
        &self,
        model: &str,
        provider: Option<&str>,
        current: Option<&str>,
    ) -> std::result::Result<Option<&ChildModel>, String> {
        let Some(candidates) = self.models.get(model) else {
            if provider.is_none() && current.is_none() {
                return Ok(None);
            }
            return Err(format!("Unknown subagent model: {model}. No tasks started. Omit model and provider to inherit the parent selection."));
        };
        if let Some(id) = provider {
            return candidates
                .get(id)
                .map(Some)
                .ok_or_else(|| format!("Unknown subagent provider for model {model}: {id}. No tasks started. Omit model and provider to inherit the parent selection."));
        }
        if let Some(selected) = current.and_then(|id| candidates.get(id)) {
            return Ok(Some(selected));
        }
        if candidates.len() == 1 {
            return Ok(candidates.values().next());
        }
        Err(format!(
            "Specify a provider for ambiguous subagent model: {model}"
        ))
    }

    pub(crate) fn cancel_all(&self) {
        for child in self
            .children
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
        {
            child.stop();
        }
    }
}

impl Control {
    pub fn is_child(&self) -> bool {
        self.parent_turn.is_some()
    }

    pub fn set_concurrency(&mut self, limit: NonZeroUsize) {
        self.delegation.limit = limit;
    }

    pub fn set_child_model(&mut self, model: String, config: ChildModel) {
        self.delegation
            .models
            .entry(model)
            .or_default()
            .insert(config.provider.clone(), config);
    }

    pub fn set_child_context(&mut self, home: PathBuf, load_user_agents: bool) {
        self.delegation.home = Some((home, load_user_agents));
    }

    pub fn set_child_roles(&mut self, roles: Vec<(String, String)>, resolve: RoleResolver) {
        self.delegation.roles = roles;
        self.delegation.resolve_role = Some(resolve);
    }

    pub fn child_control(&self, id: &str) -> Option<Arc<Control>> {
        self.delegation
            .children
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    pub fn stop_child(&self, id: &str) -> bool {
        let Some(control) = self.child_control(id) else {
            return false;
        };
        control.stop();
        true
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    tasks: Vec<Assignment>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Assignment {
    agent: Option<String>,
    prompt: String,
    directory: Option<PathBuf>,
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
}

pub(crate) fn definition(control: &Control, profile: &Profile, client: &Client) -> Tool {
    let models = &control.delegation.models;
    let mut properties = json!({
        "prompt":{"type":"string","minLength":1,"description":"Self-contained task, including any tool restrictions."},
        "directory":{"type":"string","description":"Omit to inherit the current project. Set only to switch projects or worktrees."},
        "effort":{"type":"string","description":"Omit to inherit reasoning effort. Set only for an explicit override."}
    });
    if control.delegation.resolve_role.is_some() {
        let roles = &control.delegation.roles;
        properties["agent"] = json!({"type":"string","description":format!(
            "Optional delegated agent name. Available [name, description] pairs in the current project: {}. Omit to use the inherited defaults. An explicit task model or effort overrides the agent setting.",
            json!(roles)
        )});
    }
    if models.is_empty() || models.keys().any(|id| id != &profile.model) {
        properties["model"] = json!({"type":"string","description":"Exact configured model ID, only for an explicit override."});
    }
    if models.is_empty()
        || models.values().any(|providers| {
            providers
                .keys()
                .any(|id| Some(id.as_str()) != client.connection_id())
        })
    {
        properties["provider"] = json!({"type":"string","description":"Exact configured connection ID, only for an explicit override."});
    }
    Tool {
        name:"subagent".into(),
        description:r#"Use this tool for explicit subagent requests. Delegate independent work in parallel, for example {"tasks":[{"prompt":"Inspect the parser and report defects"},{"prompt":"Review test coverage"}]}. Children inherit model, connection, reasoning effort and working directory. Omit overrides unless requested. Tasks share files. Results follow request order."#.into(),
        parameters:json!({
            "type":"object","required":["tasks"],"additionalProperties":false,
            "properties":{"tasks":{"type":"array","minItems":1,"items":{
                "type":"object","required":["prompt"],"additionalProperties":false,
                "properties":properties
            }}}
        })
    }
}

struct Registered<'a> {
    registry: &'a Registry,
    ids: Vec<String>,
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        let mut children = self
            .registry
            .children
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for id in &self.ids {
            if let Some(child) = children.remove(id) {
                child.stop();
            }
        }
    }
}

struct Batch<'a> {
    roles: BTreeMap<String, (String, ChildRole)>,
    pool: Pool,
    ids: Vec<String>,
    selections: BTreeMap<String, &'a ChildModel>,
}

fn resolve_effort(
    explicit: Option<String>,
    inherited: Option<&str>,
    changed: bool,
    model: &str,
    config: Option<&ChildModel>,
) -> std::result::Result<Option<String>, String> {
    let Some(target) = config else {
        return Ok(explicit.or_else(|| inherited.map(str::to_owned)));
    };
    let level = explicit.as_deref().or(inherited);
    let Some(level) = level else { return Ok(None) };
    if level == "off" || (!changed && explicit.is_none()) {
        return Ok(Some(level.to_owned()));
    }
    let supported = match target.reasoning_levels.as_ref() {
        Some(levels) => levels.iter().any(|v| v == level),
        None => explicit.is_some(),
    };
    if supported
        && !(target.client.protocol() == gcode_ai::Protocol::Anthropic && level == "minimal")
    {
        return Ok(Some(level.to_owned()));
    }
    if explicit.is_some() {
        return Err(format!(
            "Unsupported reasoning effort {level} for subagent model {}/{model}. No tasks started. Choose a supported level or specify off.",
            target.provider
        ));
    }
    Ok(None)
}

async fn queue<'a>(parent: &Parent<'a>, call: &ToolCall) -> std::result::Result<Batch<'a>, String> {
    if parent.control.is_child() {
        return Err(RECURSIVE_DELEGATION.into());
    }
    let input = Input::deserialize(&call.arguments).map_err(|e| e.to_string())?;
    if input.tasks.is_empty() {
        return Err("tasks must contain at least one assignment".into());
    }
    let mut profile = parent.profile.clone();
    if parent.progress.mode() == gcode_progress::PlanMode::Explore {
        profile.mode = Mode::Plan;
    }
    // Resolve inheritance before enqueue so a target default cannot inherit again in Pool.
    let parent_effort = profile.effort.take();
    let current_provider = parent.client.connection_id();
    let mut pool = Pool::new(parent.control.delegation.limit);
    let mut ids = Vec::with_capacity(input.tasks.len());
    let mut selections = BTreeMap::new();
    let mut roles = BTreeMap::new();
    for (index, mut task) in input.tasks.into_iter().enumerate() {
        let id = format!("{}:{}:{}", parent.turn, call.id, index + 1);
        let directory = task.directory.map(|path| profile.directory.join(path));
        let mut role_setting = None;
        if let Some(name) = task.agent {
            let registry = &parent.control.delegation;
            let resolve = registry
                .resolve_role
                .ok_or("Named delegation is unavailable")?;
            let (home, _) = registry.home.clone().ok_or("Missing agent settings")?;
            let target = directory.as_ref().unwrap_or(&profile.directory).clone();
            let requested = name.clone();
            let role = tokio::task::spawn_blocking(move || resolve(&home, &target, &requested))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("Unavailable subagent {name}: {e}. No tasks started."))?;
            if let Some(selection) = role.model.as_deref() {
                let (provider, model) =
                    selection.split_once('/').ok_or("Invalid subagent model")?;
                let (model, effort) = model
                    .rsplit_once('#')
                    .map_or((model, None), |(m, e)| (m, Some(e)));
                if task.model.is_none() {
                    task.model = Some(model.to_owned());
                    task.provider.get_or_insert_with(|| provider.to_owned());
                }
                if let Some(level) = effort {
                    role_setting = Some((provider.to_owned(), model.to_owned(), level.to_owned()));
                }
            }
            roles.insert(id.clone(), (name, role));
        }
        if task.model.as_ref().is_some_and(|s| s.trim().is_empty())
            || task.effort.as_ref().is_some_and(|s| s.trim().is_empty())
        {
            return Err("model and effort must not be empty".into());
        }
        let model = task.model.as_deref().unwrap_or(&profile.model);
        let registry = &parent.control.delegation;
        let selected = if task.provider.is_some() || model != profile.model {
            registry.resolve(model, task.provider.as_deref(), current_provider)?
        } else {
            None
        };
        let provider = selected.map(|c| c.provider.as_str()).or(current_provider);
        let config = selected.or_else(|| registry.models.get(model)?.get(provider?));
        let changed = model != profile.model || provider != current_provider;
        let role_effort = role_setting.and_then(|(owner, target, level)| {
            (provider == Some(owner.as_str()) && target == model).then_some(level)
        });
        task.effort = resolve_effort(
            task.effort.or(role_effort),
            parent_effort.as_deref(),
            changed,
            model,
            config,
        )?;
        if let Some(selected) = selected {
            selections.insert(id.clone(), selected);
        }
        pool.enqueue(
            &profile,
            Task {
                id: id.clone(),
                prompt: task.prompt,
                directory,
                model: task.model,
                effort: task.effort,
            },
        )?;
        ids.push(id);
    }
    Ok(Batch {
        roles,
        pool,
        ids,
        selections,
    })
}

struct Environment<'a> {
    mcp: &'a [gcode_mcp::Client],
    client: &'a Client,
    pricing: Option<&'a Pricing>,
    max_output: u32,
    context_window: u64,
    snapshot_root: &'a Path,
    system: &'a str,
    context: &'a Catalog,
    profile: &'a Profile,
    registry: &'a Registry,
}

pub(crate) struct Charge {
    pub(crate) entry: String,
    pub(crate) session_id: String,
    pub(crate) provider: Option<String>,
    pub(crate) model: String,
    pub(crate) usage: Usage,
    pub(crate) usd: Option<f64>,
}

impl Charge {
    fn record(self, session: &mut Session, turn: &str, emit: &mut impl FnMut(Event)) -> Result<()> {
        session.append(Body::Custom {
            custom_type: "gcode.usage".into(),
            data: json!({
                "turn": turn,
                "entry": self.entry,
                "chargeId": self.entry,
                "model": self.model,
                "provider":self.provider,
                "usage": self.usage,
                "usd": self.usd,
                "childSessionId": self.session_id
            }),
        })?;
        emit(Event::Usage(self.usage, self.usd));
        Ok(())
    }
}

struct Outcome {
    id: String,
    session_id: Option<String>,
    result: Result<String>,
}

impl Environment<'_> {
    fn child_mcp(
        &self,
        mode: Mode,
        control: &Control,
        client: &Client,
        emit: &mut impl FnMut(Event),
    ) -> Vec<gcode_mcp::Client> {
        if mode != Mode::Execute || !client.supports_tools() {
            return Vec::new();
        }
        let mut servers = Vec::new();
        for server in self.mcp {
            if control.role_tools.as_ref().is_some_and(|allowed| {
                !server
                    .tools()
                    .iter()
                    .any(|tool| allowed.contains(&tool.name))
            }) {
                continue;
            }
            match server.for_child(client.protocol()) {
                Ok(child) => servers.push(child),
                Err(error) => {
                    let code = match error {
                        gcode_mcp::Error::ToolName => "MCP_TOOL_NAME",
                        gcode_mcp::Error::Closed => "MCP_CONNECTION_FAILED",
                        _ => "MCP_PROTOCOL_FAILED",
                    };
                    emit(Event::HookError(format!("{}: {code}", server.name())));
                }
            }
        }
        servers
    }

    async fn run(
        &self,
        mut child: Child,
        control: Arc<Control>,
        session: Result<Session>,
        model: Option<&ChildModel>,
        mut mcp: Vec<gcode_mcp::Client>,
    ) -> Outcome {
        let session_id = session.as_ref().ok().map(|s| s.header().id.clone());
        let result = async {
            let mut session = session?;
            child.profile.directory = session.project_root()?;
            let own_context;
            let context = if child.profile.directory == self.profile.directory {
                self.context
            } else {
                let (home, load) = self
                    .registry
                    .home
                    .as_ref()
                    .ok_or_else(|| Error::other("Missing settings for alternate project"))?;
                own_context = Catalog::load_child(
                    home,
                    &child.profile.directory,
                    *load,
                    control.load_project_agents,
                )?;
                &own_context
            };
            let mut progress = Progress::default();
            if child.profile.mode == Mode::Plan {
                progress.begin_plan();
            }
            let run = Run {
                snapshot_root: self.snapshot_root,
                mcp: &mut mcp,
                client: model.map_or(self.client, |m| &m.client),
                session: &mut session,
                profile: &child.profile,
                system: self.system.to_owned(),
                context,
                pricing: match model {
                    Some(config) => config.pricing.as_ref(),
                    None if child.profile.model == self.profile.model => self.pricing,
                    _ => None,
                },
                max_output: model.map_or(self.max_output, |m| m.max_output),
                context_window: model.map_or(self.context_window, |m| m.context_window),
                control: &control,
                progress: &mut progress,
            };
            let mut observe = |_: Event| {};
            let sink: &mut (dyn FnMut(Event) + Send) = &mut observe;
            Box::pin(run.send(
                Message::User {
                    text: child.prompt,
                    images: Vec::new(),
                },
                sink,
            ))
            .await
        }
        .await;
        Outcome {
            id: child.id,
            session_id,
            result,
        }
    }
}

pub async fn execute(
    parent: Parent<'_>,
    call: ToolCall,
    emit: &mut impl FnMut(Event),
) -> Result<Message> {
    let Batch {
        mut roles,
        mut pool,
        ids,
        selections,
    } = match queue(&parent, &call).await {
        Ok(batch) => batch,
        Err(content) => {
            return Ok(Message::ToolResult {
                images: vec![],
                id: call.id,
                content,
                is_error: true,
            })
        }
    };
    let registry = &parent.control.delegation;
    let parent_id = parent.session.header().id.clone();
    let ponytail = crate::ponytail::load(parent.session)?;
    let inherited_provider = parent
        .client
        .connection_id()
        .map(str::to_owned)
        .or_else(|| {
            parent.session.branch().into_iter().rev().find_map(|entry| {
                if let Body::ModelChange { provider, .. } = &entry.body {
                    Some(provider.clone())
                } else {
                    None
                }
            })
        });
    if parent_id.is_empty()
        || !parent_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Error::other("invalid parent session id"));
    }
    let directory = parent
        .session
        .path()
        .parent()
        .ok_or_else(|| Error::other("missing session directory"))?
        .to_path_buf();
    let (charges, mut received) = tokio::sync::mpsc::unbounded_channel();
    {
        let mut children = registry
            .children
            .lock()
            .map_err(|_| Error::other("child registry unavailable"))?;
        if !children.is_empty() {
            return Err(Error::other("another delegation is active on this control"));
        }
        for id in &ids {
            let mut control = Control::new(Inbox::new(Delivery::Steer));
            control
                .hook_failure
                .clone_from(&parent.control.hook_failure);
            control.parent_turn = Some(parent.turn.to_owned());
            control.delegation.charges = Some(charges.clone());
            if let Some((name, role)) = roles.remove(id) {
                control.load_project_agents = role.load_project_agents;
                control.agent = name;
                control.step_limit = role.steps;
                control.role_tools = role.tools;
                control.role_prompt = role.system;
            }
            children.insert(id.clone(), Arc::new(control));
        }
    }
    let registration = Registered { registry, ids };
    for id in &registration.ids {
        emit(Event::Child {
            id: id.clone(),
            state: State::Queued,
            session_id: None,
        });
    }
    let env = Environment {
        mcp: parent.mcp,
        client: parent.client,
        pricing: parent.pricing,
        max_output: parent.max_output,
        context_window: parent.context_window,
        snapshot_root: parent.snapshot_root,
        system: parent.system,
        context: parent.context,
        profile: parent.profile,
        registry,
    };
    let mut pending = FuturesUnordered::new();
    let mut results = BTreeMap::new();
    let mut failed = false;
    loop {
        while let Some(child) = pool.start_next() {
            let id = child.id.clone();
            let control = registry
                .children
                .lock()
                .map_err(|_| Error::other("child registry unavailable"))?[&id]
                .clone();
            if parent.control.stopped() || control.stopped() {
                registry.unregister(&id)?.stop();
                pool.stop(&id);
                pool.finish(&id, false).map_err(Error::other)?;
                failed = true;
                results.insert(id.clone(), json!({"id":id,"status":"stopped"}));
                emit(Event::Child {
                    id,
                    state: State::Stopped,
                    session_id: None,
                });
                continue;
            }
            let model = selections.get(&id).copied();
            let session =
                Session::create(&directory, &child.profile.directory).and_then(|mut session| {
                    session.set_parent(&parent_id, &control.agent)?;
                    if ponytail.is_some() {
                        crate::ponytail::set(&mut session, ponytail)?;
                    }
                    let provider = model
                        .map(|model| &model.provider)
                        .or(inherited_provider.as_ref());
                    if let Some(provider) = provider {
                        session.append(Body::ModelChange {
                            provider: provider.clone(),
                            model_id: child.profile.model.clone(),
                        })?;
                    }
                    if let Some(effort) = &child.profile.effort {
                        session.append(Body::ThinkingLevelChange {
                            thinking_level: effort.clone(),
                        })?;
                    }
                    Ok(session)
                });
            let session_id = session.as_ref().ok().map(|s| s.header().id.clone());
            if let Some(sid) = &session_id {
                parent.session.append(Body::Custom {
                    custom_type: "gcode.child.start".into(),
                    data: json!({
                        "id":id,"sessionId":sid,"turn":parent.turn,"model":child.profile.model,
                    }),
                })?;
                emit(Event::Child {
                    id,
                    state: State::Running,
                    session_id,
                });
            }
            let client = model.map_or(env.client, |model| &model.client);
            let mcp = env.child_mcp(child.profile.mode, &control, client, emit);
            pending.push(env.run(child, control, session, model, mcp));
        }
        let next = tokio::select! {
            biased;
            Some(charge) = received.recv() => {
                charge.record(parent.session,parent.turn,emit)?;
                continue;
            }
            outcome = pending.next() => outcome,
        };
        // A child can record usage and finish in the same poll.
        while let Ok(charge) = received.try_recv() {
            charge.record(parent.session, parent.turn, emit)?;
        }
        let Some(outcome) = next else {
            break;
        };
        let Outcome {
            id,
            session_id,
            result,
        } = outcome;
        let child = registry.unregister(&id)?;
        let stopped = child.stopped();
        if stopped {
            pool.stop(&id);
        }
        pool.finish(&id, result.is_ok()).map_err(Error::other)?;
        let (state, output) = if stopped {
            (State::Stopped, json!({"id":id,"status":"stopped"}))
        } else {
            match result {
                Ok(text) => (
                    State::Completed,
                    json!({"id":id,"status":"completed","text":text}),
                ),
                Err(error) => (
                    State::Failed,
                    json!({"id":id,"status":"failed","error":error.to_string()}),
                ),
            }
        };
        failed |= state != State::Completed;
        parent.session.append(Body::Custom {
            custom_type: "gcode.child.end".into(),
            data: json!({
                "id":id,"sessionId":session_id,"turn":parent.turn,"status":output["status"]
            }),
        })?;
        results.insert(id.clone(), output);
        emit(Event::Child {
            id,
            state,
            session_id,
        });
    }
    let ordered: Vec<_> = registration.ids.iter().map(|id| &results[id]).collect();
    Ok(Message::ToolResult {
        images: vec![],
        id: call.id,
        content: serde_json::to_string(&ordered)?,
        is_error: failed,
    })
}
