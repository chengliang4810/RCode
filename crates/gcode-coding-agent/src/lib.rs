use gcode_agent::{delegation::Profile, Inbox};
use gcode_ai::{Client, Delta, Message, Tool, ToolCall, Usage};
use gcode_progress::Progress;
use gcode_sessions::Session;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tokio::sync::Notify;
mod batch;
mod commands;
pub use commands::ShellTasks;
mod compact;
pub use compact::Compaction;
pub use gcode_tools::valid_icon_image;
pub use run::TurnModel;
pub mod billing;
pub mod delegate;
pub mod goal;
pub mod group;
pub mod ponytail;
pub mod question;
mod run;
mod schedule;
pub use schedule::ScheduleTask;

pub fn attachment(path: &std::path::Path) -> std::io::Result<serde_json::Value> {
    let directory = path
        .parent()
        .ok_or_else(|| std::io::Error::other("missing attachment directory"))?;
    if !path.is_file() {
        return Err(std::io::Error::other("missing attachment file"));
    }
    gcode_tools::execute(
        directory,
        "read",
        &serde_json::json!({"path":path}),
        &AtomicBool::new(false),
    )
    .map_err(std::io::Error::other)
}

pub struct Pending {
    pub goal: Option<goal::Goal>,
    pub id: String,
    pub payload: serde_json::Value,
    pub input: Option<Message>,
    pub source: Option<gcode_sessions::history::PromptSource>,
}

pub struct Queue {
    pub current_images: bool,
    pub follow_up_images: bool,
    pub compacting: bool,
    pub current: Option<String>,
    pub pending: Inbox<Pending>,
    pub seen: std::collections::HashSet<String>,
    pub accepting: bool,
}

pub const GOAL_INSTRUCTIONS: &str = "Continue working until this objective is verified. Do not declare success based on partial progress.";

pub struct Control {
    pub discussion: Option<group::Discussion>,
    pub schedule_task: Option<ScheduleTask>,
    pub questions: Option<question::Questions>,
    pub hook_failure: Option<Arc<dyn Fn(gcode_context::hooks::HookFailure) + Send + Sync>>,
    pub plan_instructions: String,
    pub goal_instructions: String,
    pub prompt_source: Option<gcode_sessions::history::PromptSource>,
    pub contact_parts: Option<serde_json::Value>,
    pub initial_goal: Option<goal::Goal>,
    pub allow_goal_creation: bool,
    rename: Mutex<Option<Rename>>,
    rename_ready: Notify,
    goal_edits: Mutex<Option<tokio::sync::mpsc::Sender<goal::EditRequest>>>,
    pub inbox: Mutex<Queue>,
    pub initial_id: Option<String>,
    agent: String,
    load_project_agents: bool,
    role_prompt: String,
    role_tools: Option<Vec<String>>,
    step_limit: Option<u64>,
    pub shell: Option<(ShellTasks, String)>,
    stopped: Arc<AtomicBool>,
    notify: Notify,
    inbox_ready: Notify,
    waiting_shell: AtomicBool,
    parent_turn: Option<String>,
    delegation: delegate::Registry,
}

struct Rename {
    title: String,
    reply: tokio::sync::oneshot::Sender<std::io::Result<serde_json::Value>>,
}

impl Control {
    // Only the execution loop owns the writable journal. Acknowledge after persistence.
    pub fn request_rename(
        &self,
        title: String,
    ) -> std::io::Result<tokio::sync::oneshot::Receiver<std::io::Result<serde_json::Value>>> {
        let (reply, response) = tokio::sync::oneshot::channel();
        let mut pending = self.rename.lock().unwrap_or_else(|e| e.into_inner());
        if pending
            .as_ref()
            .is_some_and(|request| !request.reply.is_closed())
        {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        *pending = Some(Rename { title, reply });
        self.rename_ready.notify_one();
        Ok(response)
    }

    fn persist_rename(&self, session: &mut Session) {
        let pending = self.rename.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(request) = pending.filter(|r| !r.reply.is_closed()) {
            let result = session
                .rename(&request.title)
                .and_then(|_| gcode_sessions::projection::session_info(session));
            let _ = request.reply.send(result);
        }
    }

    pub fn new(inbox: Inbox<Pending>) -> Self {
        Self {
            initial_id: None,
            schedule_task: None,
            discussion: None,
            questions: None,
            hook_failure: None,
            agent: String::new(),
            load_project_agents: false,
            role_prompt: String::new(),
            role_tools: None,
            step_limit: None,
            plan_instructions: gcode_progress::PLAN_INSTRUCTIONS.into(),
            goal_instructions: GOAL_INSTRUCTIONS.into(),
            contact_parts: None,
            prompt_source: None,
            initial_goal: None,
            allow_goal_creation: false,
            rename: Mutex::new(None),
            rename_ready: Notify::new(),
            goal_edits: Mutex::new(None),
            inbox: Mutex::new(Queue {
                current_images: false,
                follow_up_images: false,
                compacting: false,
                pending: inbox,
                current: None,
                seen: Default::default(),
                accepting: false,
            }),
            shell: None,
            stopped: Arc::new(AtomicBool::new(false)),
            notify: Notify::new(),
            inbox_ready: Notify::new(),
            waiting_shell: AtomicBool::new(false),
            parent_turn: None,
            delegation: delegate::Registry::default(),
        }
    }
    pub fn inbox_changed(&self) {
        self.inbox_ready.notify_one();
    }
    pub fn waiting_shell(&self) -> bool {
        self.waiting_shell.load(Ordering::Acquire)
    }
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        if let Some((tasks, _)) = &self.shell {
            tasks.cancel_foreground(&self.stopped);
        }
        if let Some(questions) = &self.questions {
            questions.stop();
        }
        self.notify.notify_one();
        self.delegation.cancel_all();
    }
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
    pub async fn cancelled(&self) {
        if !self.stopped() {
            self.notify.notified().await;
        }
    }
}
pub enum Event {
    FormOpened(serde_json::Value),
    FormClosed {
        form: serde_json::Value,
        cancelled: bool,
    },
    CompactStarted(String),
    AutoCompactStarted(String),
    CompactEnded(String, String),
    CompactFailed(String, String),
    Enqueued(serde_json::Value),
    InboxChanged,
    Contact {
        assistant: String,
        turn: String,
        started: bool,
    },
    AssistantsChanged(u64),
    ScheduledTasksChanged(String),
    Goal(serde_json::Value),
    Delivered(String),
    Cancelled(String),
    Finished {
        error: Option<String>,
        cancelled: bool,
    },
    Child {
        id: String,
        state: gcode_agent::delegation::State,
        session_id: Option<String>,
    },
    HookError(String),
    Inference(String),
    Stream(Delta),
    Usage(Usage, Option<f64>),
    ToolStarted(ToolCall),
    ToolProgress {
        id: String,
        output: String,
    },
    ToolFinished(Message),
}
pub struct Run<'a> {
    pub snapshot_root: &'a std::path::Path,
    pub mcp: &'a mut [gcode_mcp::Client],
    pub client: &'a Client,
    pub session: &'a mut Session,
    pub profile: &'a Profile,
    pub system: String,
    pub context: &'a gcode_context::Catalog,
    pub pricing: Option<&'a gcode_catalog::Pricing>,
    pub max_output: u32,
    pub context_window: u64,
    pub control: &'a Control,
    pub progress: &'a mut Progress,
}
pub fn tools(profile: &Profile, progress: &Progress) -> Result<Vec<Tool>, String> {
    gcode_tools::definitions()
        .into_iter()
        .chain([gcode_progress::todo_definition()])
        .map(serde_json::from_value::<Tool>)
        .filter(|t| {
            t.as_ref().map_or(true, |t| {
                profile.allows(&t.name, false) && progress.allows_tool(&t.name)
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

const UNSUPPORTED_IMAGE: &str =
    "The selected model does not support images. Select a vision model or remove the image.";

pub fn validate_images(message: &Message, supported: bool) -> std::io::Result<()> {
    if !supported && matches!(message, Message::User { images, .. } if !images.is_empty()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            UNSUPPORTED_IMAGE,
        ));
    }
    Ok(())
}

async fn execute(
    changes: gcode_tools::TurnChanges,
    mcp: &mut [gcode_mcp::Client],
    profile: &Profile,
    call: ToolCall,
    control: &Control,
    progress: &mut Progress,
    mut output: impl FnMut(&[u8]) + Send + 'static,
) -> Message {
    let id = call.id;
    let read = call.name == "read";
    let stop = control.stopped.clone();
    let cwd = profile.directory.clone();
    let result = if control.stopped() {
        Err("cancelled".to_owned())
    } else if call.name == "task_stop" {
        match &control.shell {
            Some((tasks, sid)) if profile.allows("bash", false) && progress.allows_tool("bash") => {
                tasks.manage(sid, &call.name, &call.arguments)
            }
            _ => Err("Background tasks unavailable".into()),
        }
    } else if !profile.allows(&call.name, false) || !progress.allows_tool(&call.name) {
        Err("tool unavailable in plan mode".to_owned())
    } else if call.name == "todo" {
        progress.todo(&call.arguments)
    } else if let Some(server) = mcp
        .iter_mut()
        .find(|s| s.tools().iter().any(|t| t.name == call.name))
    {
        if progress.mode() == gcode_progress::PlanMode::Explore {
            Err("external tools unavailable in plan mode".into())
        } else {
            tokio::select! {
                biased;
                _=control.notify.notified()=>Err("cancelled".to_owned()),
                response=server.call(&call.name,call.arguments)=>response.map_err(|e|e.to_string()),
            }
        }
    } else if let (Some((tasks, sid)), "bash") = (&control.shell, call.name.as_str()) {
        tasks
            .execute(sid, &id, call.arguments, &stop, output, cwd)
            .await
    } else {
        let logs = control.shell.clone();
        tokio::task::spawn_blocking(move || {
            if read {
                if let (Some((tasks, sid)), Some(raw)) = (&logs, call.arguments["path"].as_str()) {
                    let path = gcode_tools::read_path(&cwd, raw).map_err(|e| e.to_string())?;
                    tasks
                        .authorize_log(sid, &path)
                        .map_err(|_| "Unavailable task log".to_owned())?;
                }
            }
            changes.execute(&cwd, &call.name, &call.arguments, &stop, &mut output)
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
    };
    let result = result.and_then(|value| {
        if read && value["image"].is_object() && value["isError"] != true {
            let queue = control
                .inbox
                .lock()
                .map_err(|_| "queue unavailable".to_owned())?;
            if !queue.current_images {
                return Err(UNSUPPORTED_IMAGE.to_owned());
            }
        }
        Ok(value)
    });
    let is_error = result.as_ref().map_or(true, |v| v["isError"] == true);
    let mut images = Vec::new();
    let content = match result {
        Ok(mut v) if read && !is_error && v["image"].is_object() => {
            let media_type = v["image"]["mimeType"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if let serde_json::Value::String(data) = v["image"]["data"].take() {
                images.push(gcode_ai::Image { media_type, data });
            }
            v["text"].as_str().unwrap_or_default().to_owned()
        }
        Ok(v) => v["text"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string()),
        Err(e) => e,
    };
    Message::ToolResult {
        images,
        id,
        content,
        is_error,
    }
}
