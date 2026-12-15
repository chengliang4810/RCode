use gcode_core::native::Desktop;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};
use tokio::{
    runtime::Handle,
    sync::{OnceCell, oneshot},
};

static INSTANCE: OnceLock<Arc<CoreHost>> = OnceLock::new();
static SHELL_OWNER: OnceLock<Option<std::sync::Weak<gcode_core::Application>>> = OnceLock::new();

pub(crate) fn same_event_directory(requested: &str, actual: &str) -> bool {
    requested == actual || std::path::Path::new(requested) == std::path::Path::new(actual)
}

fn publish(
    events: &tokio::sync::broadcast::Sender<(String, Arc<Value>)>,
    directory: &str,
    mut payload: Value,
) {
    let kind = payload["type"].as_str().unwrap_or_default();
    let refresh = kind.starts_with("session.execution.") || kind == "session.revert.committed";
    if kind.starts_with("form.") {
        let location = &payload["properties"]["form"]["location"];
        let directory = location["directory"]
            .as_str()
            .filter(|value| !value.is_empty())
            .unwrap_or(directory)
            .to_owned();
        payload["location"] = json!({"directory":directory});
        let _ = events.send((directory, Arc::new(payload)));
        return;
    }
    let payload = Arc::new(payload);
    let _ = events.send((directory.to_owned(), payload.clone()));
    if refresh {
        let _ = events.send((directory.to_owned(), Arc::new(json!({
            "type":"gcode:session-index-changed",
            "properties":{"directory":directory,"sessionID":payload["properties"]["sessionID"],"occurredAt":payload["created"]}
        }))));
    }
}

struct Background {
    stop: oneshot::Sender<()>,
    scheduler: tokio::task::JoinHandle<()>,
    stop_retention: oneshot::Sender<()>,
    retention: tokio::task::JoinHandle<()>,
    refresh: tokio::task::JoinHandle<()>,
}

pub struct CoreHost {
    pub(crate) device_drafts: crate::pairing::DeviceDrafts,
    pub(crate) notifications: crate::notifications::Feed,
    network: OnceCell<crate::native_http::Network>,
    events: tokio::sync::broadcast::Sender<(String, Arc<Value>)>,
    realtime: Arc<gcode_core::realtime::Realtime>,
    files: Arc<gcode_core::native::ClientFiles>,
    desktop: OnceCell<Arc<Desktop>>,
    background: std::sync::Mutex<Option<Background>>,
}

impl CoreHost {
    pub fn start(rt: &Handle) -> Arc<Self> {
        INSTANCE
            .get_or_init(|| {
                let host = Arc::new(Self {
                    device_drafts: Default::default(),
                    network: OnceCell::new(),
                    files: Arc::default(),
                    events: tokio::sync::broadcast::channel(1024).0,
                    notifications: Default::default(),
                    realtime: Arc::default(),
                    desktop: OnceCell::new(),
                    background: std::sync::Mutex::new(None),
                });
                let owner = host.clone();
                rt.spawn(async move {
                    if let Err(error) = owner.open().await {
                        log::error!("Rust core initialization failed: {:?}", error.kind());
                    }
                });
                host
            })
            .clone()
    }

    pub async fn local_ready() -> std::io::Result<(String, u16, String)> {
        let host = Self::start(&Handle::current());
        Ok(host.network().await?.local())
    }

    async fn network(&self) -> std::io::Result<&crate::native_http::Network> {
        self.network
            .get_or_try_init(|| async {
                let desktop = self.open().await?;
                crate::native_http::Network::start(
                    INSTANCE.get().unwrap().clone(),
                    desktop.app.sessions.config_dir(),
                )
                .await
            })
            .await
    }

    pub(crate) async fn open(&self) -> std::io::Result<&Arc<Desktop>> {
        self.desktop
            .get_or_try_init(|| async {
                let drafts = self.device_drafts.clone();
                let desktop = tokio::task::spawn_blocking(move || {
                    let home = if crate::os::is_dev_mode()
                        || std::env::var_os("GCODE_NSH_DATA_DIR").is_some()
                    {
                        crate::os::app_data_dir()
                    } else {
                        std::env::home_dir()
                            .ok_or_else(|| std::io::Error::other("missing home directory"))?
                    };
                    let desktop = Desktop::open(&home)?;
                    crate::store::DraftFileStore::new().register_retention(&desktop.app, drafts)?;
                    Ok::<_, std::io::Error>(desktop)
                })
                .await??;
                let desktop = Arc::new(desktop);
                if SHELL_OWNER
                    .get_or_init(|| Some(Arc::downgrade(&desktop.app)))
                    .is_none()
                {
                    return Err(std::io::Error::other("desktop is shutting down"));
                }
                let owner = desktop.clone();
                let refresh = tokio::spawn(async move {
                    owner
                        .catalog
                        .run_refresh_loop(|result| {
                            if let Err(e) = result {
                                log::warn!("Model catalog refresh failed: {:?}", e.kind())
                            }
                        })
                        .await;
                });
                let app = desktop.app.clone();
                let (tx, rx) = oneshot::channel();
                let realtime = self.realtime.clone();
                let events = self.events.clone();
                let notifier = crate::notifications::Publisher::new(
                    app.clone(),
                    events.clone(),
                    self.notifications.clone(),
                );
                let scheduled_app = app.clone();
                let scheduler = tokio::spawn(async move {
                    if let Err(error) = app
                        .drive(rx, move |event| {
                            if let gcode_core::driver::ScheduledEvent::Agent {
                                directory,
                                session_id,
                                event,
                                ..
                            } = event
                            {
                                for payload in realtime.accept(session_id, *event) {
                                    publish(&events, &directory, payload);
                                }
                                return;
                            }
                            match scheduled_app.schedule_event(&event) {
                                Ok(Some(payload)) => publish(&events, "global", payload),
                                Ok(None) => {}
                                Err(e) => log::warn!("Scheduled event failed: {:?}", e.kind()),
                            }
                            if let gcode_core::driver::ScheduledEvent::Finished {
                                run_id,
                                result,
                                ..
                            } = event
                            {
                                notifier.schedule(run_id);
                                if let Err(error) = result {
                                    log::warn!("Scheduled task failed: {:?}", error.kind());
                                }
                            }
                        })
                        .await
                    {
                        log::error!("Scheduler stopped: {:?}", error.kind());
                    }
                });
                let (stop_retention, mut stopped) = oneshot::channel();
                let retention_app = desktop.app.clone();
                let updates = self.events.clone();
                let retention = tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            biased;
                            _ = &mut stopped => break,
                            _ = tokio::time::sleep(std::time::Duration::from_secs(60)) => {}
                        }
                        let app = retention_app.clone();
                        let events = updates.clone();
                        let result = tokio::task::spawn_blocking(move || {
                            app.check_retention(|dir, event| publish(&events, dir, event))
                        })
                        .await;
                        match result {
                            Ok(Ok(_)) => {}
                            Ok(Err(error)) => log::warn!("Session retention: {:?}", error.kind()),
                            Err(_) => log::error!("Session retention worker failed"),
                        }
                    }
                });
                *self.background.lock().unwrap_or_else(|e| e.into_inner()) = Some(Background {
                    stop: tx,
                    scheduler,
                    stop_retention,
                    retention,
                    refresh,
                });
                Ok(desktop)
            })
            .await
    }

    pub fn subscribe() -> Option<tokio::sync::broadcast::Receiver<(String, Arc<Value>)>> {
        Some(INSTANCE.get()?.events.subscribe())
    }

    pub(crate) fn voice_settings_changed(&self) {
        publish(
            &self.events,
            "global",
            json!({"type":"gcode:speech-settings-changed","properties":{}}),
        );
    }

    pub(crate) fn subscribe_events(
        &self,
    ) -> tokio::sync::broadcast::Receiver<(String, Arc<Value>)> {
        self.events.subscribe()
    }

    pub fn stop_commands() {
        static STOP: std::sync::Once = std::sync::Once::new();
        STOP.call_once(|| {
            if let Some(app) = SHELL_OWNER
                .get_or_init(|| None)
                .as_ref()
                .and_then(std::sync::Weak::upgrade)
                && !app.shutdown_shell_tasks()
            {
                log::warn!("Shell command shutdown timed out");
            }
        });
    }

    pub async fn shutdown() {
        Self::stop_commands();
        let Some(host) = INSTANCE.get() else { return };
        if let Some(network) = host.network.get() {
            network.stop();
        }
        if let Some(desktop) = host.desktop.get()
            && let Err(error) = desktop.app.mcp.shutdown().await
        {
            log::warn!("MCP shutdown failed: {:?}", error.kind());
        }
        let background = host
            .background
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(tasks) = background {
            tasks.refresh.abort();
            let _ = tasks.stop_retention.send(());
            let _ = tasks.stop.send(());
            if let Err(e) = tasks.retention.await {
                log::warn!("Retention join failed: {e}");
            }
            if let Err(e) = tasks.scheduler.await {
                log::warn!("Scheduler join failed: {e}");
            }
        }
    }

    pub(crate) async fn local_request(
        &self,
        method: &str,
        path: &str,
        body: &Value,
    ) -> Option<Value> {
        if method == "PUT" && path.split('?').next() == Some("/api/config/providers/custom") {
            let Ok(core) = self.open().await else {
                return Some(json!({"status":503,"body":{"code":"CORE_UNAVAILABLE"}}));
            };
            return Some(match core.update_local_provider(body).await {
                Ok(body) => json!({"status":200,"body":body}),
                Err(error) => json!({"status":error.status,"body":{"code":error.code}}),
            });
        }
        self.request(method, path, body).await.or_else(|| {
            if !matches!(method, "GET" | "POST" | "PUT" | "PATCH" | "DELETE")
                || !path.starts_with("/api/")
                || !path
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/-_.".contains(&b))
                || path.split('/').any(|part| matches!(part, "." | ".."))
                || !matches!(
                    path.split('/').nth(2)?,
                    "config" | "behavior" | "magic-prompts"
                )
            {
                return None;
            }
            if matches!(method, "POST" | "PUT" | "PATCH")
                && serde_json::to_vec(body).ok()?.len() > 16 * 1024 * 1024
            {
                return None;
            }
            Some(json!({"status":404,"body":{"code":"route_unavailable"}}))
        })
    }

    pub async fn request(&self, method: &str, path: &str, body: &Value) -> Option<Value> {
        let route = path.split('?').next()?;
        if crate::project_icons::matches(route) {
            return Some(
                crate::project_icons::request(self, method, path, body)
                    .await
                    .local(),
            );
        }
        if route.starts_with("/api/dictation/") {
            return crate::native_dictation::model_request(method, path).await;
        }
        if let Some(reply) = crate::runtime_settings::request(self, method, route, body).await {
            return Some(reply);
        }
        if let Some(reply) = crate::project_picker::request(self, method, route).await {
            return Some(reply);
        }
        if method == "GET" && route == "/api/fs/home" {
            return Some(match std::env::home_dir() {
                Some(home) => json!({"status":200,"body":{"home":home}}),
                None => json!({"status":500,"body":{"code":"HOME_UNAVAILABLE"}}),
            });
        }
        if method == "GET" && route == "/api/remote-desktop" {
            let (supported, enabled) = crate::local_server::LocalServerManager::current()
                .map(|manager| manager.remote_desktop_state())
                .unwrap_or_default();
            return Some(json!({"status":200,"body":{"supported":supported,"enabled":enabled}}));
        }
        if route.starts_with("/api/client-auth/") {
            let Some(network) = self.network.get() else {
                return Some(json!({"status":503,"body":{"code":"NETWORK_UNAVAILABLE"}}));
            };
            let (status, data) = network.pair(method, path, body)?;
            return Some(json!({"status":status,"body":data}));
        }
        if route == "/api/config/mcp"
            || route.starts_with("/api/config/mcp/")
            || route == "/api/mcp"
            || route.starts_with("/api/mcp/")
            || route.starts_with("/api/experimental/mcp/")
        {
            let Ok(core) = self.open().await else {
                return Some(json!({"status":503,"body":{"code":"CORE_UNAVAILABLE"}}));
            };
            return Some(match core.app.mcp.route(method, path, body).await {
                Some(Ok(body)) => json!({"status":200,"body":body}),
                Some(Err(error)) => json!({"status":error.status,"body":{"code":error.code}}),
                None => json!({"status":405,"body":{"code":"METHOD_NOT_ALLOWED"}}),
            });
        }
        let session = route == "/api/rpc/gcode.goal/get"
            || route == "/api/form"
            || route == "/api/session"
            || route.starts_with("/api/session/")
            || route.starts_with("/api/sessions/") && route.ends_with("/delivery")
            || route.starts_with("/api/gcode/sessions")
            || route == "/api/gcode/content-search"
            || route.starts_with("/api/gcode/session-index");
        let action = method == "POST"
            && matches!(
                route,
                "/api/fs/rename" | "/api/fs/delete" | "/api/fs/reveal" | "/api/fs/clone"
            );
        let file = matches!(
            route,
            "/api/fs/list"
                | "/api/fs/stat"
                | "/api/fs/read"
                | "/api/fs/find"
                | "/api/fs/write"
                | "/api/fs/mkdir"
        );
        let storage = route == "/api/config/storage";
        let settings = route == "/api/config/settings";
        let workspace =
            route == "/api/gcode/workspaces" || route.starts_with("/api/gcode/workspaces/");
        let usage = route == "/api/usage/analytics";
        let generate = route == "/api/small-model/generate"
            || route.starts_with("/api/session/") && route.ends_with("/generate");
        let scheduled = route.starts_with("/api/gcode/scheduled-task")
            || route.starts_with("/api/gcode/scripts/")
            || route.starts_with("/api/projects/") && route.contains("/scheduled-tasks");
        let assistant = route.starts_with("/api/gcode/assistants");
        let git = route.starts_with("/api/git/");
        let roles = route == "/api/agent" || route.starts_with("/api/config/agents/");
        let skills = route == "/api/skill"
            || route.starts_with("/api/config/commands")
            || route == "/api/command"
            || route.starts_with("/api/config/skills");
        let change = match route {
            "/api/gcode/message-queue/worktrees/order" => Some("gcode:message-queue-changed"),
            "/api/session-folders/order" => Some("gcode:session-order-changed"),
            p if p.starts_with("/api/gcode/session-unread") => Some("gcode:session-unread-changed"),
            _ => None,
        };
        let mutate = method != "GET";
        if change.is_some()
            || generate
            || usage
            || session
            || file
            || action
            || storage
            || settings
            || workspace
            || scheduled
            || assistant
            || git
            || roles
            || skills
        {
            let Ok(core) = self.open().await else {
                return Some(json!({"status":503,"body":{"code":"CORE_UNAVAILABLE"}}));
            };
            let core = core.clone();
            let files = self.files.clone();
            let (method, path, body) = (method.to_owned(), path.to_owned(), body.clone());
            let prompt = if generate {
                core.app.generate_request(&method, &path, &body).await
            } else if session || assistant {
                let events = self.events.clone();
                let realtime = self.realtime.clone();
                let directory = path
                    .split_once('?')
                    .and_then(|(_, q)| {
                        url::form_urlencoded::parse(q.as_bytes())
                            .find(|(k, _)| k == "directory" || k == "location[directory]")
                            .map(|(_, v)| v.into_owned())
                    })
                    .unwrap_or_default();
                let notifier = crate::notifications::Publisher::new(
                    core.app.clone(),
                    events.clone(),
                    self.notifications.clone(),
                );
                let emit = move |sid, event| {
                    for payload in realtime.accept(sid, event) {
                        notifier.observe(&payload);
                        publish(&events, &directory, payload);
                    }
                };
                if assistant {
                    core.app.assistant(&method, &path, &body, emit).await
                } else {
                    core.app.prompt(&method, &path, &body, emit).await
                }
            } else {
                None
            };
            let history_events = self.events.clone();
            let response = if prompt.is_some() {
                Ok(prompt)
            } else {
                tokio::task::spawn_blocking(move || {
                    if assistant {
                        return None;
                    }
                    if action {
                        return Some(match path.split('?').next()? {
                            "/api/fs/rename" => gcode_core::file_actions::rename(&body),
                            "/api/fs/delete" => gcode_core::file_actions::remove(
                                &core.app.sessions.data_dir(),
                                &body,
                            ),
                            "/api/fs/clone" => gcode_core::worktrees::clone_repository(&body),
                            _ => body["path"]
                                .as_str()
                                .filter(|p| std::path::Path::new(p).is_absolute())
                                .ok_or_else(|| {
                                    std::io::Error::from(std::io::ErrorKind::InvalidInput)
                                })
                                .and_then(|path| {
                                    crate::os::reveal_in_file_manager(path)
                                        .map_err(std::io::Error::other)
                                })
                                .map(|()| json!({"success":true})),
                        });
                    }
                    if git {
                        return gcode_core::worktrees::route_with_history(
                            &core.app.sessions.data_roots(),
                            &method,
                            &path,
                            &body,
                        );
                    }
                    if roles {
                        return core.app.role_request(&method, &path, &body);
                    }
                    if skills {
                        return core.app.skill_request(&method, &path, &body);
                    }
                    if change.is_some() {
                        return Some(core.app.session_layout(&method, &path, &body));
                    }
                    if usage {
                        return core.app.usage_request(&method, &path);
                    }
                    if scheduled {
                        return core.app.schedule_route(&method, &path, &body);
                    }
                    if workspace {
                        return core.app.workspaces(&method, &path, &body);
                    }
                    if storage {
                        return Some(core.app.storage_settings(&method, &body));
                    }
                    if settings {
                        return Some(core.app.settings(&method, &body));
                    }
                    if path.starts_with("/api/session/retention/") {
                        return Some(core.app.retention_request(
                            &method,
                            &path,
                            &body,
                            |dir, event| publish(&history_events, dir, event),
                        ));
                    }
                    if method == "DELETE"
                        && let Some((route, query)) = path.split_once('?')
                        && let Some(sid) = route.strip_prefix("/api/session/")
                            .filter(|s| !s.is_empty() && !s.contains('/'))
                    {
                        let params = url::form_urlencoded::parse(query.as_bytes())
                            .collect::<std::collections::HashMap<_, _>>();
                        let directory = params.get("directory")?;
                        return Some(core.app.delete_session(
                            sid,
                            std::path::Path::new(directory.as_ref()),
                            params.get("cleanupWorktree").is_some_and(|v| v == "true"),
                            |dir, event| publish(&history_events, dir, event),
                        ));
                    }
                    if session && !path.split('?').next()?.ends_with("/changes/undo") {
                        return core.app.sessions.route_with_events(
                            &method,
                            &path,
                            &body,
                            |dir, event| {
                                publish(&history_events, dir, event);
                            },
                        );
                    }
                    let query = path.split_once('?').map_or("", |(_, q)| q);
                    let params = url::form_urlencoded::parse(query.as_bytes())
                        .collect::<std::collections::HashMap<_, _>>();
                    let directory = params
                        .get("directory")
                        .or_else(|| params.get("location[directory]"))
                        .filter(|v| !v.is_empty())
                        .map(|v| std::path::Path::new(v.as_ref()));
                    let target = params
                        .get("path")
                        .map(|v| v.as_ref())
                        .or_else(|| body["path"].as_str())
                        .map(std::path::Path::new);
                    let root = if session {
                        directory
                    } else {
                        target
                            .filter(|p| p.is_absolute())
                            .and_then(|p| p.ancestors().last())
                            .or(directory)
                    };
                    let Some(root) = root else {
                        return Some(Err(std::io::ErrorKind::InvalidInput.into()));
                    };
                    if !root.is_absolute() {
                        return Some(Err(std::io::Error::other("absolute project path required")));
                    }
                    if session {
                        return core.app.undo_changes_with_events(
                            root,
                            &method,
                            &path,
                            &body,
                            |dir, event| publish(&history_events, dir, event),
                        );
                    }
                    Some(files.handle(
                        root,
                        &method,
                        &path,
                        &body,
                        &std::sync::atomic::AtomicBool::new(false),
                    ))
                })
                .await
            };
            return match response {
                Ok(None) => None,
                Ok(Some(Ok(data))) => {
                    if mutate && scheduled && data["schedulerSynced"] == true {
                        publish(
                            &self.events,
                            "global",
                            json!({
                                "type":"gcode:scheduled-tasks-changed",
                                "properties":{"projectId":data["projectId"],"occurredAt":chrono::Utc::now().timestamp_millis()}
                            }),
                        );
                    }
                    if mutate && let Some(kind) = change {
                        let _=self.events.send(("global".into(),Arc::new(json!({"type":kind,
                            "properties":{"occurredAt":chrono::Utc::now().timestamp_millis(),"revision":data["revision"]}}))));
                    }
                    Some(json!({"status":200,"body":data}))
                }
                Ok(Some(Err(e))) => {
                    let status = match e.kind() {
                        std::io::ErrorKind::NotFound => 404,
                        std::io::ErrorKind::PermissionDenied => 403,
                        std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::WouldBlock => 409,
                        std::io::ErrorKind::InvalidInput => 400,
                        _ => 500,
                    };
                    Some(json!({"status":status,"body":{"message":e.to_string()}}))
                }
                Err(_) => Some(json!({"status":500,"body":{"code":"CORE_WORKER_FAILED"}})),
            };
        }
        if !matches!(
            route,
            "/api/config/catalog/providers"
                | "/api/provider"
                | "/api/config/providers/sources"
                | "/api/config/providers/custom"
                | "/api/config/providers/custom/read"
                | "/api/config/providers/custom/export"
                | "/api/config/providers/custom/models"
                | "/api/config/providers/model"
        ) && !(method == "DELETE" && route.starts_with("/api/config/providers/custom/"))
        {
            return None;
        }
        let Ok(core) = self.open().await else {
            return Some(json!({"status":503,"body":{"code":"CORE_UNAVAILABLE"}}));
        };
        Some(match core.models(method, path, body).await {
            Some(Ok(body)) => json!({"status":200,"body":body}),
            Some(Err(error)) => json!({"status":error.status,"body":{"code":error.code}}),
            None => json!({"status":405,"body":{"code":"METHOD_NOT_ALLOWED"}}),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
    };

    #[test]
    fn desktop_config_excludes_other_processes_until_release() -> io::Result<()> {
        const CHILD_HOME: &str = "GCODE_TEST_DESKTOP_LOCK_HOME";
        const EXPECT_BUSY: &str = "GCODE_TEST_DESKTOP_LOCK_BUSY";
        if let Some(path) = std::env::var_os(CHILD_HOME) {
            let home = std::path::PathBuf::from(path);
            if std::env::var_os(EXPECT_BUSY).is_some() {
                let lock = std::fs::File::options()
                    .read(true)
                    .write(true)
                    .open(home.join(".gcode/models.lock"))?;
                assert!(matches!(
                    lock.try_lock(),
                    Err(std::fs::TryLockError::WouldBlock)
                ));
                let Err(error) = Desktop::open(&home) else {
                    panic!("second desktop opened the same configuration");
                };
                assert_eq!(error.to_string(), "model settings: Unavailable");
            } else {
                let _desktop = Desktop::open(&home)?;
            }
            println!("desktop lock checked");
            return Ok(());
        }

        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let run = |home: &std::path::Path, busy: bool| -> io::Result<()> {
            let mut child = std::process::Command::new(std::env::current_exe()?);
            child
                .args([
                    "--exact",
                    "core_host::tests::desktop_config_excludes_other_processes_until_release",
                    "--nocapture",
                ])
                .env(CHILD_HOME, home)
                .env_remove(EXPECT_BUSY);
            if busy {
                child.env(EXPECT_BUSY, "1");
            }
            let output = child.output()?;
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("desktop lock checked"));
            Ok(())
        };
        let host = test_host(Arc::new(Desktop::open(&dir)?));
        let other = dir.join("other");
        run(&other, false)?;
        run(&other.join(".."), true)?;
        drop(host);
        run(&dir, false)?;
        drop(Desktop::open(&dir)?);
        std::fs::remove_dir_all(dir)
    }

    async fn send(
        port: u16,
        method: &str,
        path: &str,
        token: &str,
        body: Value,
    ) -> io::Result<(u16, Value)> {
        send_to(
            (std::net::Ipv4Addr::LOCALHOST, port).into(),
            method,
            path,
            token,
            body,
        )
        .await
    }

    async fn send_to(
        address: std::net::SocketAddr,
        method: &str,
        path: &str,
        token: &str,
        body: Value,
    ) -> io::Result<(u16, Value)> {
        let mut stream = TcpStream::connect(address).await?;
        let body = body.to_string();
        let headers = format!(
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        stream.write_all(headers.as_bytes()).await?;
        stream.write_all(body.as_bytes()).await?;
        let mut response = String::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            stream.read_to_string(&mut response),
        )
        .await??;
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        Ok((
            head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            serde_json::from_str(body)?,
        ))
    }

    #[cfg(windows)]
    async fn paired_local_speech(port: u16, token: &str, pcm: &[u8]) -> io::Result<()> {
        use crate::volcengine_voice::{ASR_PCM_SAMPLE_RATE, build_wav_pcm16le};
        use base64::{Engine, engine::general_purpose::STANDARD};
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::{connect_async, tungstenite::Message};
        let path = "/api/voice/settings";
        let (status, voice) = send(
            port,
            "PUT",
            path,
            token,
            json!({"dictationEnabled":true,"sttProvider":"local","sttLanguage":"zh-CN"}),
        )
        .await?;
        assert_eq!(status, 200);
        assert_eq!(voice["sttLanguage"], "zh-CN");
        let wav = build_wav_pcm16le(pcm, ASR_PCM_SAMPLE_RATE).map_err(io::Error::other)?;
        let headers = format!(
            "Content-Type: audio/wav\r\nContent-Length: {}\r\n",
            wav.len()
        );
        let socket =
            transfer_request(port, token, "POST", "/api/stt/transcribe", &headers, &wav).await?;
        let (head, bytes) = transfer_response(socket).await?;
        assert!(head.starts_with("http/1.1 200"));
        let body: Value = serde_json::from_slice(&bytes)?;
        let text = body["transcript"].as_str().unwrap().replace(' ', "");
        assert!(text.contains("打开文件"));
        let (status, ticket) = send(port, "POST", "/auth/url-token", token, Value::Null).await?;
        assert_eq!(status, 200);
        let resource = format!(
            "/api/dictation/ws?gcode_url_token={}",
            ticket["token"].as_str().unwrap()
        );
        let (mut socket, _) = connect_async(format!("ws://127.0.0.1:{port}{resource}"))
            .await
            .map_err(|_| io::Error::other("dictation upgrade failed"))?;
        assert_eq!(send(port, "GET", &resource, "", Value::Null).await?.0, 401);
        let ready = socket.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&ready.into_data())?["type"],
            "ready"
        );
        let mut requests = vec![
            json!({"type":"start","dictationId":"speech","format":"audio/pcm;rate=16000;bits=16;channels=1","provider":"local"}),
        ];
        for (seq, chunk) in pcm.chunks(8192).enumerate() {
            requests.push(json!({"type":"chunk","dictationId":"speech","seq":seq,"audio":STANDARD.encode(chunk)}));
        }
        for (index, request) in requests.into_iter().enumerate() {
            socket
                .send(Message::Text(request.to_string().into()))
                .await
                .map_err(io::Error::other)?;
            let ack = socket.next().await.unwrap().unwrap();
            let ack: Value = serde_json::from_slice(&ack.into_data())?;
            assert_eq!(ack["type"], "ack");
            assert_eq!(ack["ackSeq"], index as i64 - 1);
        }
        let finish =
            json!({"type":"finish","dictationId":"speech","finalSeq":pcm.len().div_ceil(8192)-1});
        socket
            .send(Message::Text(finish.to_string().into()))
            .await
            .map_err(io::Error::other)?;
        let ack = socket.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&ack.into_data())?["type"],
            "finish_accepted"
        );
        let result = socket.next().await.unwrap().unwrap();
        let result: Value = serde_json::from_slice(&result.into_data())?;
        assert_eq!(result["type"], "final");
        assert!(
            result["text"]
                .as_str()
                .unwrap()
                .replace(' ', "")
                .contains("打开文件")
        );
        assert_eq!(
            send(
                port,
                "PUT",
                path,
                token,
                json!({"sttProvider":"openai-compatible","sttLanguage":""})
            )
            .await?
            .0,
            200
        );
        Ok(())
    }

    async fn transfer_request(
        port: u16,
        token: &str,
        method: &str,
        path: &str,
        headers: &str,
        bytes: &[u8],
    ) -> io::Result<TcpStream> {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).await?;
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n{headers}\r\n"
        );
        socket.write_all(request.as_bytes()).await?;
        socket.write_all(bytes).await?;
        Ok(socket)
    }

    async fn transfer_response(mut socket: TcpStream) -> io::Result<(String, Vec<u8>)> {
        let mut response = Vec::new();
        socket.read_to_end(&mut response).await?;
        let end = response.windows(4).position(|v| v == b"\r\n\r\n").unwrap();
        let body = response.split_off(end + 4);
        Ok((String::from_utf8(response).unwrap().to_lowercase(), body))
    }

    async fn open_mobile_preview(port: u16, token: &str) -> io::Result<()> {
        let origin = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let target = format!("http://127.0.0.1:{}/page?q=1", origin.local_addr()?.port());
        let body = json!({"url":target, "ttlMs":300000, "allowExternal":false}).to_string();
        let native = "X-GCode-Native-Preview: 1\r\n";
        let headers = format!(
            "{native}Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        let request = transfer_request(
            port,
            token,
            "POST",
            "/api/preview/targets",
            &headers,
            body.as_bytes(),
        )
        .await?;
        let (head, bytes) = transfer_response(request).await?;
        assert!(head.starts_with("http/1.1 2") && head.contains("application/json"));
        let info: Value = serde_json::from_slice(&bytes)?;
        let key = info["previewToken"].as_str().unwrap();
        assert_eq!(key.len(), 32);
        assert_eq!(
            info["proxyBasePath"],
            format!("/api/preview/proxy/{}", info["id"].as_str().unwrap())
        );
        let path = format!("{}/page?q=1", info["proxyBasePath"].as_str().unwrap());
        let rejected = transfer_request(port, token, "GET", &path, native, &[]).await?;
        assert!(
            transfer_response(rejected)
                .await?
                .0
                .starts_with("http/1.1 4")
        );
        let serve = async {
            let (mut socket, _) = origin.accept().await?;
            let mut header = Vec::new();
            while !header.ends_with(b"\r\n\r\n") {
                header.push(socket.read_u8().await?);
                assert!(header.len() < 8192);
            }
            let request = String::from_utf8(header).unwrap();
            assert!(request.starts_with("GET /page?q=1 HTTP/1.1"));
            assert!(!request.contains(token) && !request.contains(key));
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 12\r\nConnection: close\r\n\r\n<p>hello</p>").await
        };
        let fetch = async {
            let auth = format!("{native}X-GCode-Preview-Token: {key}\r\n");
            let request = transfer_request(port, token, "GET", &path, &auth, &[]).await?;
            let (head, bytes) = transfer_response(request).await?;
            assert!(head.starts_with("http/1.1 200") && head.contains("text/html"));
            assert!(bytes.windows(12).any(|v| v == b"<p>hello</p>"));
            Ok::<_, io::Error>(())
        };
        tokio::try_join!(serve, fetch)?;
        Ok(())
    }

    async fn transfer_and_revoke(
        port: u16,
        token: &str,
        dir: &std::path::Path,
        owner: &str,
        revoke: &str,
    ) -> io::Result<()> {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::{
            connect_async,
            tungstenite::{Message, client::IntoClientRequest},
        };
        let route = "/api/gui-network/ws";
        open_mobile_preview(port, token).await?;
        assert_eq!(send(port, "GET", route, "", Value::Null).await?.0, 401);
        assert_eq!(send(port, "GET", route, owner, Value::Null).await?.0, 401);
        let url = format!("ws://127.0.0.1:{port}{route}");
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(io::Error::other)?;
        request
            .headers_mut()
            .insert("authorization", format!("Bearer {token}").parse().unwrap());
        let (mut preview, _) = connect_async(request).await.map_err(io::Error::other)?;
        let ready = preview.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&ready.into_data())?["type"],
            "ready"
        );
        preview
            .send(Message::text(
                json!({"type":"open","id":1,"hostname":"127.0.0.1","port":port}).to_string(),
            ))
            .await
            .unwrap();
        let refused = preview.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&refused.into_data())?["type"],
            "close"
        );
        let (_, ticket) = send(
            port,
            "POST",
            "/auth/url-token",
            token,
            json!({"scope":"gui-network"}),
        )
        .await?;
        let scoped = format!(
            "{route}?gcode_url_token={}",
            ticket["token"].as_str().unwrap()
        );
        let (mut ticketed, _) = connect_async(format!("ws://127.0.0.1:{port}{scoped}"))
            .await
            .map_err(|_| io::Error::other("preview upgrade failed"))?;
        let ready = ticketed.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&ready.into_data())?["type"],
            "ready"
        );
        assert_eq!(send(port, "GET", &scoped, "", Value::Null).await?.0, 401);
        let root = dir.join("mobile transfer");
        std::fs::create_dir(&root)?;
        let path = |operation: &str, file: &str| {
            let query = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("directory", &root.to_string_lossy())
                .append_pair("path", file)
                .finish();
            format!("/api/fs/{operation}?{query}")
        };
        let payload: Vec<u8> = (0..=255).cycle().take(196_613).collect();
        let upload = path("upload", "binary.bin");
        let headers = format!(
            "Content-Length: {}\r\nContent-Type: application/octet-stream\r\n",
            payload.len()
        );
        let socket = transfer_request(port, token, "PUT", &upload, &headers, &payload).await?;
        let (head, body) = transfer_response(socket).await?;
        assert!(head.starts_with("http/1.1 200"));
        assert_eq!(
            serde_json::from_slice::<Value>(&body)?["size"],
            payload.len()
        );
        assert_eq!(std::fs::read(root.join("binary.bin"))?, payload);
        let raw = path("raw", "binary.bin");
        let socket = transfer_request(port, token, "GET", &raw, "", &[]).await?;
        let (head, body) = transfer_response(socket).await?;
        assert!(head.starts_with("http/1.1 200"));
        assert_eq!(body, payload);
        let socket = transfer_request(
            port,
            token,
            "GET",
            &raw,
            "Range: bytes=65534-131073\r\n",
            &[],
        )
        .await?;
        let (head, body) = transfer_response(socket).await?;
        assert!(head.starts_with("http/1.1 206"));
        assert!(head.contains("content-range: bytes 65534-131073/196613"));
        assert_eq!(body, payload[65534..=131073]);

        let movie = root.join("移动 + #.mp4");
        let size = 32 * 1024 * 1024_u64;
        std::fs::File::create(&movie)?.set_len(size)?;
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("path", &movie.to_string_lossy().replace('\\', "/"))
            .finish();
        let target = format!("/api/fs/raw?{query}");
        let mut versions = Vec::new();
        for offset in [0, size - 1, 0] {
            if versions.len() == 2 {
                let replacement = root.join("replacement.mp4");
                std::fs::write(&replacement, [42])?;
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&replacement)?
                    .set_len(size)?;
                std::fs::rename(&replacement, &movie)?;
            }
            let range = format!("Range: bytes={offset}-{offset}\r\n");
            let socket = transfer_request(port, token, "GET", &target, &range, &[]).await?;
            let (head, body) = transfer_response(socket).await?;
            assert!(head.starts_with("http/1.1 206"));
            assert!(head.contains("content-type: video/mp4"));
            assert!(head.contains(&format!("content-range: bytes {offset}-{offset}/{size}")));
            let version = head
                .lines()
                .find_map(|line| line.strip_prefix("etag: "))
                .unwrap();
            assert!(version.starts_with('"') && version.ends_with('"'));
            versions.push(version.to_owned());
            assert_eq!(body, [if versions.len() == 3 { 42 } else { 0 }]);
        }
        assert_eq!(versions[0], versions[1]);
        assert_ne!(versions[1], versions[2]);

        let mut events = transfer_request(port, token, "GET", "/api/global/event", "", &[]).await?;
        let mut start = Vec::new();
        while !start.ends_with(b": connected\n\n") {
            start.push(events.read_u8().await?);
            assert!(start.len() < 4096);
        }
        let large_size = 32 * 1024 * 1024;
        std::fs::File::create(root.join("large.bin"))?.set_len(large_size)?;
        let mut download =
            transfer_request(port, token, "GET", &path("raw", "large.bin"), "", &[]).await?;
        let mut prefix = [0; 4096];
        download.read_exact(&mut prefix).await?;
        assert!(prefix.starts_with(b"HTTP/1.1 200"));
        let partial = transfer_request(
            port,
            token,
            "PUT",
            &path("upload", "cancelled.bin"),
            &headers,
            &payload[..65536],
        )
        .await?;
        let pending = || -> io::Result<bool> {
            for entry in std::fs::read_dir(&root)? {
                let entry = entry?;
                if entry.file_name().to_string_lossy().ends_with(".upload")
                    && std::fs::File::open(entry.path())?.metadata()?.len() > 0
                {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        while !pending()? {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(
            send(port, "DELETE", revoke, owner, Value::Null).await?.0,
            200
        );
        for mut socket in [preview, ticketed] {
            assert!(matches!(
                socket.next().await,
                None | Some(Err(_)) | Some(Ok(Message::Close(_)))
            ));
        }
        let (head, _) = transfer_response(partial).await?;
        assert!(head.starts_with("http/1.1 403"));
        assert!(!pending()?);
        assert!(!root.join("cancelled.bin").exists());
        let mut tail = Vec::new();
        events.read_to_end(&mut tail).await?;
        assert!(!tail.windows(5).any(|v| v == b"data:"));
        let mut received = prefix.len() as u64;
        loop {
            match download.read(&mut prefix).await {
                Ok(0) => break,
                Ok(n) => received += n as u64,
                Err(e) if e.kind() == io::ErrorKind::ConnectionReset => break,
                Err(e) => return Err(e),
            }
        }
        assert!(received < large_size);
        Ok(())
    }

    async fn frame(socket: &mut TcpStream) -> io::Result<String> {
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"\n\n") {
            bytes.push(socket.read_u8().await?);
            assert!(bytes.len() < 8192);
        }
        Ok(String::from_utf8(bytes).unwrap())
    }

    async fn paired_forms(
        host: &CoreHost,
        port: u16,
        token: &str,
        sid: &str,
        dir: &std::path::Path,
    ) -> io::Result<()> {
        let directory = dir.to_string_lossy().replace('\\', "/");
        let query = |name: &str| {
            url::form_urlencoded::Serializer::new(String::new())
                .append_pair(name, &directory)
                .finish()
        };
        let project = format!("/api/form?{}", query("location[directory]"));
        let session = format!("/api/session/{sid}/form?{}", query("directory"));
        for path in [&project, &session] {
            let local = host.request("GET", path, &Value::Null).await.unwrap();
            assert_eq!(local, json!({"status":200,"body":[]}));
            assert_eq!(
                send(port, "GET", path, token, Value::Null).await?,
                (200, json!([]))
            );
            assert_eq!(send(port, "GET", path, "", Value::Null).await?.0, 401);
        }
        for (method, action, body) in [
            ("GET", "", Value::Null),
            ("POST", "/reply", json!({"answer":{"q1":"a"}})),
            ("POST", "/cancel", json!({})),
        ] {
            let path = format!("/api/session/{sid}/form/missing{action}");
            assert_eq!(send(port, method, &path, token, body).await?.0, 404);
        }
        let mut catalog =
            transfer_request(port, token, "GET", "/api/gcode/events", "", &[]).await?;
        assert!(
            frame(&mut catalog)
                .await?
                .contains("gcode:event-stream-ready")
        );
        for kind in ["form.draft", "session.text.delta"] {
            publish(&host.events, &directory, json!({"type":kind}));
        }
        let scoped = format!("/api/event?{}", query("directory"));
        let mut events = transfer_request(port, token, "GET", &scoped, "", &[]).await?;
        let mut global = transfer_request(port, token, "GET", "/api/global/event", "", &[]).await?;
        for socket in [&mut global, &mut events] {
            assert!(frame(socket).await?.ends_with(": connected\n\n"));
        }
        let mut local = host.subscribe_events();
        for (id, kind) in [
            ("a", "form.created"),
            ("a", "form.replied"),
            ("b", "form.created"),
            ("b", "form.cancelled"),
        ] {
            if kind == "form.replied" {
                drop(events);
                events = transfer_request(port, token, "GET", &scoped, "", &[]).await?;
                assert!(frame(&mut events).await?.ends_with(": connected\n\n"));
            }
            let form = json!({"id":id,"sessionID":sid,"metadata":{"kind":"question"},
                "location":{"directory":dir}});
            publish(
                &host.events,
                "ignored",
                json!({"type":kind,"properties":{"sessionID":sid,"form":form}}),
            );
            let (location, event) = local.try_recv().unwrap();
            assert_eq!(location, dir.to_string_lossy());
            assert_eq!(event["location"]["directory"], location);
            assert_eq!(event["type"], kind);
            for (socket, wrapped) in [
                (&mut events, false),
                (&mut global, true),
                (&mut catalog, false),
            ] {
                let data = frame(socket).await?;
                let (_, body) = data.split_once("data: ").unwrap();
                let payload: Value = serde_json::from_str(body)?;
                if wrapped {
                    assert_eq!(payload["directory"], location);
                    assert_eq!(&payload["payload"], event.as_ref());
                } else {
                    assert_eq!(&payload, event.as_ref());
                }
            }
        }
        Ok(())
    }

    async fn paired_undo(
        host: &CoreHost,
        port: u16,
        token: &str,
        sid: &str,
        dir: &str,
        user: &str,
    ) -> io::Result<()> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let path = std::path::Path::new(dir)
            .canonicalize()?
            .join("undo-event.txt");
        let folder = host
            .open()
            .await?
            .app
            .sessions
            .data_dir()
            .join("snapshots")
            .join(sid)
            .join(format!("turn-{user}-changes"));
        std::fs::create_dir_all(&folder)?;
        let record = json!({"phase":"recording","files":{
            (path.to_str().unwrap()):{"before":null,"after":STANDARD.encode("saved")}
        }});
        std::fs::write(folder.join("changes.json"), serde_json::to_vec(&record)?)?;
        std::fs::write(&path, "saved")?;
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("directory", &dir.replace('\\', "/"))
            .finish();
        let mut local = host.subscribe_events();
        let mut scoped =
            transfer_request(port, token, "GET", &format!("/api/event?{query}"), "", &[]).await?;
        let mut global = transfer_request(port, token, "GET", "/api/global/event", "", &[]).await?;
        for socket in [&mut scoped, &mut global] {
            assert!(frame(socket).await?.ends_with(": connected\n\n"));
        }
        let undo = format!("/api/session/{sid}/changes/undo?{query}");
        let body = json!({"messageID":user});
        let (status, receipt) = send(port, "POST", &undo, token, body.clone()).await?;
        assert_eq!(status, 200);
        assert_eq!(receipt["turnID"], user);
        assert!(!path.exists());
        let (directory, event) = local.try_recv().unwrap();
        assert_eq!(directory, dir);
        assert_eq!(
            *event,
            json!({"type":"session.changes.undone",
            "properties":{"sessionID":sid,"messageID":user,"turnID":user}})
        );
        for (socket, expected) in [
            (&mut scoped, event.as_ref().clone()),
            (
                &mut global,
                json!({"directory":dir,"payload":event.as_ref()}),
            ),
        ] {
            let data = frame(socket).await?;
            assert_eq!(
                serde_json::from_str::<Value>(data.split_once("data: ").unwrap().1)?,
                expected
            );
        }
        drop((global, scoped));
        assert_ne!(send(port, "POST", &undo, token, body).await?.0, 200);
        assert!(local.try_recv().is_err());
        let diff = format!("/api/session/{sid}/diff?from={user}&{query}");
        assert_eq!(
            send(port, "GET", &diff, token, Value::Null).await?,
            (200, json!([]))
        );
        Ok(())
    }

    async fn history_events(host: &CoreHost, port: u16, token: &str, sid: &str) -> io::Result<()> {
        let mut session = host.open().await?.app.sessions.resume(sid)?;
        let dir = session.header().cwd.to_string_lossy().into_owned();
        let user = session.append_message(json!({"role":"user","content":"initial input"}))?;
        let answer = session.append_message(json!({"role":"assistant","content":"finished"}))?;
        drop(session);
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            paired_undo(host, port, token, sid, &dir, &user),
        )
        .await??;
        let mut events = host.subscribe_events();
        let route = |action: &str| format!("/api/session/{sid}/{action}");
        let mut next = |kind: &str, id: &str| {
            let (directory, event) = events.try_recv().unwrap();
            assert_eq!(directory, dir);
            assert_eq!(event["type"], kind);
            assert_eq!(event["properties"]["sessionID"], id);
            event
        };
        let stage = route("revert/stage?directory=other");
        let body = json!({"messageID":user,"files":false});
        let (status, marker) = send(port, "POST", &stage, token, body.clone()).await?;
        assert_eq!(status, 200);
        assert_eq!(
            next("session.revert.staged", sid)["properties"]["revert"],
            marker
        );
        assert_eq!(
            send(
                port,
                "POST",
                &route("branch"),
                token,
                json!({"leafID":null,"expectedLeafID":answer}),
            )
            .await?
            .0,
            409
        );
        assert_eq!(
            send(port, "DELETE", &route("revert"), token, Value::Null)
                .await?
                .0,
            200
        );
        next("session.revert.cleared", sid);
        assert_eq!(send(port, "POST", &stage, token, body).await?.0, 200);
        next("session.revert.staged", sid);
        assert_eq!(
            send(port, "POST", &route("revert/commit"), token, Value::Null)
                .await?
                .0,
            200
        );
        assert_eq!(
            next("session.revert.committed", sid)["properties"]["to"],
            user
        );
        next("gcode:session-index-changed", sid);
        let (status, tree) = send(port, "GET", &route("tree"), token, Value::Null).await?;
        assert_eq!(status, 200);
        assert!(
            tree["data"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == answer)
        );
        let branch = route("branch");
        assert_eq!(
            send(port, "POST", &branch, token, json!({"entryID":"missing"}))
                .await?
                .0,
            400
        );
        let (status, restored) =
            send(port, "POST", &branch, token, json!({"entryID":answer})).await?;
        assert_eq!(status, 200);
        assert_eq!(restored["leafID"], answer);
        assert!(next("session.revert.committed", sid)["properties"]["to"].is_null());
        next("gcode:session-index-changed", sid);
        for (action, body) in [("fork", json!({"before":user})), ("clone", json!({}))] {
            let (status, copy) = send(port, "POST", &route(action), token, body).await?;
            assert_eq!(status, 200);
            let id = copy["id"].as_str().unwrap();
            assert_ne!(id, sid);
            next("gcode:session-index-changed", id);
        }
        assert!(events.is_empty());
        Ok(())
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[tokio::test]
    async fn voice_settings_follow_the_selected_host_without_local_http() -> io::Result<()> {
        use crate::store::{LOCAL_CONNECTION_ID, SavedConnection};
        use crate::voice::fetch_voice_settings;
        use crate::volcengine_voice::parse_asr_settings_authority;

        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        let other = dir.join("other");
        std::fs::create_dir_all(&other)?;
        let host = test_host(Arc::new(Desktop::open(&dir)?));
        let local = SavedConnection {
            id: LOCAL_CONNECTION_ID.into(),
            label: String::new(),
            url: String::new(),
            token: String::new(),
            last_used_at: 0.0,
            relay: None,
            editor_version: None,
            authorization_id: None,
            transport_id: None,
        };
        let path = "/api/voice/settings";
        let first = fetch_voice_settings(&host, &local, None)
            .await
            .map_err(io::Error::other)?;
        let settings_page = host.local_request("GET", path, &Value::Null).await.unwrap();
        assert_eq!(first, settings_page["body"]);
        let (provider, _) = parse_asr_settings_authority(&first, None).map_err(io::Error::other)?;
        assert_eq!(provider, "local");
        let patch = json!({"sttProvider":"openai-compatible","sttServerUrl":"http://127.0.0.1:1"});
        let saved = host.local_request("PUT", path, &patch).await.unwrap();
        assert_eq!(saved["status"], 200);
        let latest = fetch_voice_settings(&host, &local, None)
            .await
            .map_err(io::Error::other)?;
        assert_eq!(latest, saved["body"]);
        assert!(latest.get("sttApiKey").is_none() && latest.get("apiKey").is_none());
        assert_eq!(
            parse_asr_settings_authority(&latest, Some(&provider)).unwrap_err(),
            "settingsChanged"
        );
        assert!(host.network.get().is_none());

        let peer = test_host(Arc::new(Desktop::open(&other)?));
        let network =
            crate::native_http::Network::start(peer.clone(), &other.join(".gcode")).await?;
        let (url, _, token) = network.local();
        assert!(peer.network.set(network).is_ok());
        let remote = SavedConnection {
            id: "peer".into(),
            url,
            token,
            ..local.clone()
        };
        let from_peer = fetch_voice_settings(&host, &remote, None)
            .await
            .map_err(io::Error::other)?;
        assert_eq!(from_peer, first);
        let local_with_url = SavedConnection {
            id: LOCAL_CONNECTION_ID.into(),
            ..remote
        };
        let rechecked = fetch_voice_settings(&host, &local_with_url, None)
            .await
            .map_err(io::Error::other)?;
        assert_eq!(rechecked, latest);
        let settings = dir.join(".gcode/voice-settings.json");
        std::fs::write(&settings, "{")?;
        assert_eq!(
            fetch_voice_settings(&host, &local_with_url, None)
                .await
                .unwrap_err(),
            "voice_settings_http_500"
        );
        assert_eq!(std::fs::read_to_string(settings)?, "{");
        peer.network.get().unwrap().stop();
        assert!(host.network.get().is_none());
        drop(peer);
        drop(host);
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    async fn permanent_session_deletion_requires_matching_directory() -> io::Result<()> {
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let desktop = Arc::new(Desktop::open(&dir)?);
        let id = desktop.app.sessions.create(&dir)?.header().id.clone();
        let host = test_host(desktop.clone());
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("directory", &dir.to_string_lossy())
            .finish();
        let url = format!("/api/session/{id}?{query}&cleanupWorktree=true");
        let wrong = format!("/api/session/{id}?directory=elsewhere&cleanupWorktree=true");
        let denied = host
            .local_request("DELETE", &wrong, &Value::Null)
            .await
            .unwrap();
        assert_ne!(denied["status"], 200);
        let result = host
            .local_request("DELETE", &url, &Value::Null)
            .await
            .unwrap();
        assert_eq!(result["status"], 200, "{result}");
        assert_eq!(result["body"]["id"], id);
        assert_eq!(result["body"]["success"], true);
        assert!(desktop.app.sessions.resolve(&id).is_err());
        drop(host);
        drop(desktop);
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    async fn local_settings_miss_matches_http_and_leaves_transport_routes_alone() -> io::Result<()>
    {
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let host = test_host(Arc::new(Desktop::open(&dir)?));
        let route = "/api/config/unknown";
        let direct = host
            .local_request("GET", route, &Value::Null)
            .await
            .unwrap();
        assert_eq!(
            direct,
            json!({"status":404,"body":{"code":"route_unavailable"}})
        );
        assert!(host.network.get().is_none());
        for path in [
            "/api/terminal",
            "/api/terminal/ws",
            "/api/dictation/ws",
            "/api/preview/targets",
            "/api/global/event",
            "/api/fs/raw",
            "/health",
            "/api/config/../terminal",
            "/api/config/unknown?gcode_url_token=test",
        ] {
            assert!(
                host.local_request("GET", path, &Value::Null)
                    .await
                    .is_none(),
                "{path}"
            );
        }
        assert!(
            host.local_request("POST", "/api/stt/transcribe", &Value::Null)
                .await
                .is_none()
        );
        let network = crate::native_http::Network::start(host.clone(), &dir.join(".gcode")).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        let (status, data) = send(port, "GET", route, &owner, Value::Null).await?;
        assert_eq!(direct, json!({"status":status,"body":data}));
        host.network.get().unwrap().stop();
        drop(host);
        tokio::task::yield_now().await;
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    async fn magic_prompts_round_trip_restart_and_reset_without_clobbering_settings()
    -> io::Result<()> {
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let config = dir.join(".gcode");
        let path = config.join("magic-prompts.json");
        let route = "/api/magic-prompts";
        let one = "/api/magic-prompts/session.summary.visible";
        let other = "/api/magic-prompts/session.summary.instructions";
        let empty = json!({"version":1,"overrides":{}});
        let saved = {
            let host = test_host(Arc::new(Desktop::open(&dir)?));
            let network = crate::native_http::Network::start(host.clone(), &config).await?;
            let (_, port, owner) = network.local();
            assert!(host.network.set(network).is_ok());
            assert_eq!(send(port, "GET", route, "", Value::Null).await?.0, 401);
            assert_eq!(
                send(port, "GET", route, &owner, Value::Null).await?,
                (200, empty.clone())
            );
            assert!(!path.exists());
            assert_eq!(
                send(port, "PUT", one, &owner, json!({"text":"  "}))
                    .await?
                    .0,
                400
            );
            assert_eq!(
                send(port, "PUT", one, &owner, json!({"text":"摘要"}))
                    .await?
                    .0,
                200
            );
            let (status, saved) = send(
                port,
                "PUT",
                other,
                &owner,
                json!({"text":"{{topic_block}}\n"}),
            )
            .await?;
            assert_eq!(status, 200);
            assert_eq!(saved["overrides"]["session.summary.visible"], "摘要");
            assert_eq!(
                saved["overrides"]["session.summary.instructions"],
                "{{topic_block}}\n"
            );
            assert_eq!(
                send(port, "GET", route, &owner, Value::Null).await?.1,
                saved
            );
            host.network.get().unwrap().stop();
            saved
        };
        tokio::task::yield_now().await;
        let host = test_host(Arc::new(Desktop::open(&dir)?));
        let call = |method, path| host.local_request(method, path, &Value::Null);
        assert_eq!(call("GET", route).await.unwrap()["body"], saved);
        let reset = call("DELETE", one).await.unwrap();
        assert_eq!(
            reset["body"]["overrides"],
            json!({"session.summary.instructions":"{{topic_block}}\n"})
        );
        assert_eq!(call("DELETE", other).await.unwrap()["body"], empty);
        assert_eq!(call("GET", route).await.unwrap()["body"], empty);
        std::fs::write(
            &path,
            r#"{"version":1,"overrides":{"git.commit.generate":"legacy\nkeep"},"extra":1}"#,
        )?;
        assert_eq!(
            call("GET", route).await.unwrap()["body"]["overrides"],
            json!({})
        );
        let reset = call("DELETE", one).await.unwrap();
        assert_eq!(reset["body"]["overrides"], json!({}));
        assert_eq!(reset["body"]["extra"], 1);
        let stored: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        assert_eq!(
            stored["overrides"],
            json!({"git.commit.generate":"legacy\nkeep"})
        );
        assert_eq!(call("DELETE", route).await.unwrap()["status"], 404);
        for broken in [
            "{",
            r#"{"version":2,"overrides":{}}"#,
            r#"{"version":1,"overrides":{"unexpected":false}}"#,
        ] {
            std::fs::write(&path, broken)?;
            assert_eq!(call("GET", route).await.unwrap()["status"], 500);
            assert_eq!(call("DELETE", one).await.unwrap()["status"], 500);
            assert_eq!(std::fs::read_to_string(&path)?, broken);
        }
        drop(host);
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    async fn project_icons_follow_configured_paths() -> io::Result<()> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        let project = dir.join("workspace");
        std::fs::create_dir_all(project.join("public"))?;
        let host = test_host(Arc::new(Desktop::open(&dir)?));
        let network = crate::native_http::Network::start(host.clone(), &dir.join(".gcode")).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        let (status, created) = send(
            port,
            "POST",
            "/api/client-auth/pairing/sessions",
            &owner,
            json!({"includeDirect":true,"includeRelay":false}),
        )
        .await?;
        assert_eq!(status, 201);
        let (status,paired)=send(port,"POST","/api/client-auth/pairing/redeem","",json!({"pairingId":created["pairing"]["id"],"secret":created["pairing"]["secret"],"clientKind":"mobile"})).await?;
        assert_eq!(status, 200);
        let token = paired["clientToken"].as_str().unwrap();
        let route = "/api/projects/a%20b/icon";
        let discover = format!("{route}/discover");
        let settings = "/api/config/settings";
        let config = json!({"projects":[{"id":"a b","path":project,"label":"first","iconBackground":"#ffffff","iconImage":{"updatedAt":42,"mime":"image/png","source":"custom"}}]});
        let saved = host.local_request("PUT", settings, &config).await.unwrap();
        assert_eq!(saved["status"], 200);
        assert!(saved["body"]["projects"][0].get("iconImage").is_none());
        assert_eq!(send(port, "GET", route, "", Value::Null).await?.0, 401);
        assert_eq!(
            send(port, "PUT", "/api/projects/unknown/icon", token, json!({}))
                .await?
                .0,
            404
        );
        assert_eq!(
            send(port, "GET", "/api/projects/%2e%2e/icon", token, Value::Null)
                .await?
                .0,
            400
        );
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>"#;
        let outside = dir.join("favicon.svg");
        std::fs::write(&outside, svg)?;
        std::fs::hard_link(&outside, project.join("favicon.svg"))?;
        let (status, error) = send(port, "POST", &discover, token, json!({"path":dir})).await?;
        assert_eq!(status, 404);
        assert_eq!(error["code"], "icon_not_found");
        std::fs::write(project.join("public/logo.svg"), svg)?;
        let (status, found) = send(port, "POST", &discover, token, json!({"force":false})).await?;
        assert_eq!(status, 200);
        assert_eq!(found["project"]["label"], "first");
        assert_eq!(found["project"]["iconImage"]["source"], "auto");
        assert_eq!(found["project"]["iconImage"]["mime"], "image/png");
        let revision = found["project"]["iconImage"]["updatedAt"].as_u64().unwrap();
        let versioned = format!("{route}?v={revision}");
        let socket = transfer_request(port, token, "GET", &versioned, "", &[]).await?;
        let (headers, png) = transfer_response(socket).await?;
        assert!(headers.contains("200 ok") && headers.contains("content-type: image/png"));
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let data_url = format!("data:image/png;base64,{}", STANDARD.encode(&png));
        assert_eq!(
            host.local_request("GET", &versioned, &Value::Null)
                .await
                .unwrap()["body"],
            data_url
        );
        let mut corrupt = png.clone();
        let idat = corrupt.windows(4).position(|b| b == b"IDAT").unwrap();
        corrupt[idat + 4] = 0;
        for invalid in [
            "https://example.invalid/favicon.png".into(),
            "data:image/png;base64,ZmFrZQ==".into(),
            format!("data:image/png;base64,{}", STANDARD.encode(corrupt)),
            format!(
                "data:image/svg+xml;base64,{}",
                STANDARD.encode("<svg><image href='file:///outside'/></svg>")
            ),
            format!("data:image/jpeg;base64,{}", STANDARD.encode(&png)),
            format!(
                "data:image/png;base64,{}",
                STANDARD.encode(vec![0; 5 * 1024 * 1024 + 1])
            ),
        ] {
            assert_eq!(
                host.local_request("PUT", route, &json!({"dataUrl":invalid}))
                    .await
                    .unwrap()["status"],
                400
            );
        }
        let upload = json!({"dataUrl":data_url});
        let replaced = host.local_request("PUT", route, &upload).await.unwrap();
        assert_eq!(replaced["status"], 200);
        let next = replaced["body"]["project"]["iconImage"]["updatedAt"]
            .as_u64()
            .unwrap();
        assert!(next > revision);
        assert_eq!(
            send(port, "GET", &versioned, token, Value::Null).await?.0,
            404
        );
        let saved = host.local_request("PUT", settings, &config).await.unwrap();
        assert_eq!(saved["body"]["projects"][0]["iconImage"]["updatedAt"], next);
        let (_, skipped) = send(port, "POST", &discover, token, json!({"force":false})).await?;
        assert_eq!(skipped["skipped"], true);
        assert_eq!(skipped["project"]["iconImage"]["source"], "custom");
        let (status, removed) = send(port, "DELETE", route, token, Value::Null).await?;
        assert_eq!(status, 200);
        assert!(removed["project"].get("iconImage").is_none());
        assert!(removed["project"].get("iconBackground").is_none());
        assert_eq!(send(port, "GET", route, token, Value::Null).await?.0, 404);
        let (status, new) = send(port, "PUT", route, token, upload).await?;
        assert_eq!(status, 200);
        assert!(new["project"]["iconImage"]["updatedAt"].as_u64().unwrap() > next);
        host.network.get().unwrap().stop();
        drop(host);
        tokio::task::yield_now().await;
        let restarted = test_host(Arc::new(Desktop::open(&dir)?));
        assert_eq!(
            restarted
                .local_request("GET", route, &Value::Null)
                .await
                .unwrap()["body"],
            data_url
        );
        let clear = json!({"projects":[{"id":"a b","path":project,"iconImage":null}]});
        let result = restarted
            .local_request("PUT", settings, &clear)
            .await
            .unwrap();
        assert!(result["body"]["projects"][0].get("iconImage").is_none());
        assert_eq!(
            restarted
                .local_request("GET", route, &Value::Null)
                .await
                .unwrap()["status"],
            404
        );
        drop(restarted);
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    async fn stale_editor_revision_returns_conflict_and_preserves_external_file() -> io::Result<()>
    {
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let path = dir.join("draft.txt");
        std::fs::write(&path, "original")?;
        let host = test_host(Arc::new(Desktop::open(&dir)?));
        let network = crate::native_http::Network::start(host.clone(), &dir.join(".gcode")).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("path", &path.to_string_lossy())
            .append_pair("revision", "true")
            .finish();
        let route = format!("/api/fs/read?{query}");
        let (status, original) = send(port, "GET", &route, &owner, Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(original["content"], "original");
        let draft = json!({"path":path,"content":"unsaved","revision":original["revision"]});
        std::fs::write(&path, "external")?;
        let (status, current) = send(port, "GET", &route, &owner, Value::Null).await?;
        assert_eq!(status, 200);
        assert_ne!(original["revision"], current["revision"]);
        let save = |body| send(port, "POST", "/api/fs/write", &owner, body);
        let (status, _) = save(draft.clone()).await?;
        assert_eq!(status, 409);
        assert_eq!(std::fs::read_to_string(&path)?, "external");
        std::fs::remove_file(&path)?;
        let malformed = json!({"path":path,"content":"unsaved","revision":"stale"});
        assert_eq!(save(malformed).await?.0, 400);
        assert_eq!(save(draft.clone()).await?.0, 409);
        assert!(!path.exists());
        for bytes in [
            b"x\0y".to_vec(),
            vec![0xff],
            vec![b'a'; 8 * 1024 * 1024 + 1],
        ] {
            std::fs::write(&path, &bytes)?;
            assert_eq!(save(draft.clone()).await?.0, 409);
            assert_eq!(std::fs::read(&path)?, bytes);
        }
        host.network.get().unwrap().stop();
        drop(host);
        tokio::task::yield_now().await;
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    async fn behavior_document_tracks_global_rules_and_rejects_stale_writes() -> io::Result<()> {
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let config = dir.join(".gcode");
        let path = config.join("AGENTS.md");
        let project = dir.join("AGENTS.md");
        std::fs::write(&project, "Project")?;
        let host = test_host(Arc::new(Desktop::open(&dir)?));
        let network = crate::native_http::Network::start(host.clone(), &config).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        let route = "/api/behavior/agents-md";
        let get = || send(port, "GET", route, &owner, Value::Null);
        let put = |body| send(port, "PUT", route, &owner, body);
        assert_eq!(send(port, "GET", route, "", Value::Null).await?.0, 401);
        let (status, empty) = get().await?;
        assert_eq!(status, 200);
        assert_eq!(empty, json!({"content":"","revision":"missing"}));
        assert!(!path.exists());
        let first = json!({"content":"Global\n","revision":empty["revision"]});
        let (status, saved) = put(first.clone()).await?;
        assert_eq!(status, 200);
        assert_eq!(get().await?.1, saved);
        assert_eq!(std::fs::read_to_string(&path)?, "Global\n");
        assert_eq!(put(first).await?.0, 409);
        std::fs::write(&path, "\u{feff}External\r\n")?;
        assert_eq!(put(saved).await?.0, 409);
        assert_eq!(put(json!({"content":""})).await?.0, 400);
        assert_eq!(std::fs::read_to_string(&path)?, "\u{feff}External\r\n");
        let (_, mut draft) = get().await?;
        assert_eq!(draft["content"], "External\n");
        draft["content"] = "中文\n".into();
        let (status, updated) = put(draft).await?;
        assert_eq!(status, 200);
        assert_eq!(updated, get().await?.1);
        assert_eq!(std::fs::read_to_string(&path)?, "\u{feff}中文\r\n");
        assert_eq!(std::fs::read_to_string(&project)?, "Project");
        host.network.get().unwrap().stop();
        drop(host);
        tokio::task::yield_now().await;
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    async fn stopping_a_network_closes_only_its_paired_terminals() -> io::Result<()> {
        async fn terminal(
            dir: std::path::PathBuf,
        ) -> io::Result<(Arc<CoreHost>, u16, String, String)> {
            std::fs::create_dir(&dir)?;
            let host = test_host(Arc::new(Desktop::open(&dir)?));
            let network =
                crate::native_http::Network::start(host.clone(), &dir.join(".gcode")).await?;
            let (_, port, owner) = network.local();
            assert!(host.network.set(network).is_ok());
            let (status, created) = send(
                port,
                "POST",
                "/api/client-auth/pairing/sessions",
                &owner,
                json!({"includeDirect":true,"includeRelay":false}),
            )
            .await?;
            assert_eq!(status, 201);
            let (status,paired) = send(port,"POST","/api/client-auth/pairing/redeem","",
                json!({"pairingId":created["pairing"]["id"],"secret":created["pairing"]["secret"],"clientKind":"mobile"})).await?;
            assert_eq!(status, 200);
            let token = paired["clientToken"].as_str().unwrap().to_owned();
            let (status, tab) = send(
                port,
                "POST",
                "/api/terminal/create",
                &token,
                json!({"cwd":dir,"cols":90,"rows":24}),
            )
            .await?;
            assert_eq!(status, 200);
            Ok((
                host,
                port,
                token,
                tab["sessionId"].as_str().unwrap().to_owned(),
            ))
        }
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let ((first, _, _, a), (second, port, token, b)) =
            tokio::try_join!(terminal(dir.join("a")), terminal(dir.join("b")))?;
        assert!(crate::native_terminal::registered(&a));
        assert!(crate::native_terminal::registered(&b));
        first.network.get().unwrap().stop();
        assert!(!crate::native_terminal::registered(&a));
        assert!(crate::native_terminal::registered(&b));
        let path = format!("/api/terminal/{b}/input");
        assert_eq!(
            send(port, "POST", &path, &token, json!({"data":"echo active\r"}))
                .await?
                .0,
            200
        );
        second.network.get().unwrap().stop();
        assert!(!crate::native_terminal::registered(&b));
        drop((first, second));
        tokio::task::yield_now().await;
        // ConPTY releases the shell's working directory after the tab is unregistered.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            let result = std::fs::remove_dir_all(&dir);
            if !cfg!(windows)
                || !matches!(&result, Err(error) if error.raw_os_error() == Some(32))
                || std::time::Instant::now() >= deadline
            {
                return result;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
    }

    fn test_host(desktop: Arc<Desktop>) -> Arc<CoreHost> {
        Arc::new(CoreHost {
            device_drafts: Default::default(),
            network: OnceCell::new(),
            files: Arc::default(),
            events: tokio::sync::broadcast::channel(1024).0,
            notifications: Default::default(),
            realtime: Arc::default(),
            desktop: OnceCell::new_with(Some(desktop)),
            background: std::sync::Mutex::new(None),
        })
    }

    #[tokio::test]
    async fn paired_draft_protection_survives_offline_restart_and_revocation() -> io::Result<()> {
        const PATH: &str = "/api/session/retention/drafts";
        async fn pair(port: u16, owner: &str) -> io::Result<(String, String)> {
            let (status, created) = send(
                port,
                "POST",
                "/api/client-auth/pairing/sessions",
                owner,
                json!({"includeDirect":true,"includeRelay":false}),
            )
            .await?;
            assert_eq!(status, 201);
            let (status, paired)=send(port,"POST","/api/client-auth/pairing/redeem","",json!({"pairingId":created["pairing"]["id"],"secret":created["pairing"]["secret"],"clientKind":"mobile"})).await?;
            assert_eq!(status, 200);
            Ok((
                paired["clientToken"].as_str().unwrap().into(),
                format!(
                    "/api/client-auth/clients/{}",
                    paired["client"]["id"].as_str().unwrap()
                ),
            ))
        }
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let home = dir.join(".gcode");
        let initial = Desktop::open(&dir)?;
        let session = initial.app.sessions.create(&dir)?;
        let id = session.header().id.clone();
        let path = session.path().to_owned();
        drop(session);
        let mut header: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        header["timestamp"] = json!("2020-01-01T00:00:00.000Z");
        std::fs::write(path, format!("{header}\n"))?;
        for _ in 0..5 {
            initial.app.sessions.create(&dir)?;
        }
        drop(initial);
        let open = || -> io::Result<Arc<CoreHost>> {
            let desktop = Arc::new(Desktop::open(&dir)?);
            let host = test_host(desktop.clone());
            crate::store::DraftFileStore::for_test(dir.join("drafts"))
                .register_retention(&desktop.app, host.device_drafts.clone())?;
            Ok(host)
        };
        let preview = |host: &CoreHost| {
            host.desktop.get().unwrap().app.retention_request(
                "POST",
                "/api/session/retention/preview",
                &json!({"protectedIDs":[]}),
                |_, _| {},
            )
        };
        let host = open()?;
        let plan = preview(&host)?;
        assert_eq!(plan["count"], 1);
        let network = crate::native_http::Network::start(host.clone(), &home).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        let (a, revoke) = pair(port, &owner).await?;
        let (b, _) = pair(port, &owner).await?;
        let empty = json!({"revision":0,"protectedIDs":[]});
        let draft = json!({"revision":0,"protectedIDs":[id]});
        let saved = json!({"revision":1,"protectedIDs":[id]});
        assert_eq!(send(port, "GET", PATH, &owner, Value::Null).await?.0, 403);
        assert_eq!(send(port, "PUT", PATH, "", draft.clone()).await?.0, 401);
        for bad in [
            json!({"revision":0,"protectedIDs":[],"ownerID":"other"}),
            json!({"revision":0,"protectedIDs":(0..4097).map(|n|n.to_string()).collect::<Vec<_>>()}),
            json!({"revision":0,"protectedIDs":[""]}),
        ] {
            assert_eq!(send(port, "PUT", PATH, &a, bad).await?.0, 400);
        }
        assert_eq!(
            send(port, "PUT", PATH, &a, draft.clone()).await?,
            (200, saved.clone())
        );
        assert_eq!(send(port, "PUT", PATH, &a, empty.clone()).await?.0, 409);
        assert_eq!(
            send(port, "GET", PATH, &b, Value::Null).await?,
            (200, empty)
        );
        let (_, list) = send(port, "GET", "/api/client-auth/clients", &owner, Value::Null).await?;
        assert!(!list.to_string().contains(&id));
        let result = host.desktop.get().unwrap().app.retention_request(
            "POST",
            "/api/session/retention/run",
            &json!({"planID":plan["planID"],"protectedIDs":[]}),
            |_, _| {},
        )?;
        assert_eq!(result["results"][0]["status"], "skipped");
        host.network.get().unwrap().stop();
        drop(host);
        tokio::task::yield_now().await;
        let host = open()?;
        assert_eq!(preview(&host)?["count"], 0);
        let network = crate::native_http::Network::start(host.clone(), &home).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        assert_eq!(
            send(port, "GET", PATH, &a, Value::Null).await?,
            (200, saved.clone())
        );
        assert_eq!(send(port, "PUT", PATH, &b, draft).await?, (200, saved));
        assert_eq!(
            send(port, "DELETE", &revoke, &owner, Value::Null).await?.0,
            200
        );
        assert_eq!(send(port, "GET", PATH, &a, Value::Null).await?.0, 401);
        assert_eq!(preview(&host)?["count"], 0);
        assert_eq!(
            send(
                port,
                "PUT",
                PATH,
                &b,
                json!({"revision":1,"protectedIDs":[]})
            )
            .await?,
            (200, json!({"revision":2,"protectedIDs":[]}))
        );
        assert_eq!(preview(&host)?["count"], 1);
        host.network.get().unwrap().stop();
        drop(host);
        tokio::task::yield_now().await;
        assert_eq!(preview(open()?.as_ref())?["count"], 1);
        let file = home.join("paired-devices.json");
        std::fs::write(&file, b"invalid")?;
        assert_eq!(preview(open()?.as_ref())?["count"], 0);
        assert_eq!(std::fs::read(file)?, b"invalid");
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    async fn paired_notification_stream() -> io::Result<()> {
        tokio::time::timeout(
            std::time::Duration::from_secs(15),
            notification_stream(false),
        )
        .await?
    }

    #[tokio::test]
    #[ignore = "requires an isolated local GCODE_RELAY_URL"]
    async fn paired_relay_notification_stream() -> io::Result<()> {
        let relay = std::env::var("GCODE_RELAY_URL").unwrap();
        assert_eq!(
            url::Url::parse(&relay).unwrap().host_str(),
            Some("127.0.0.1")
        );
        tokio::time::timeout(
            std::time::Duration::from_secs(35),
            notification_stream(true),
        )
        .await?
    }

    async fn notification_stream(relay: bool) -> io::Result<()> {
        const PATH: &str = "/api/notifications/native-stream";
        fn parse(bytes: &[u8]) -> (String, Value) {
            let raw = std::str::from_utf8(bytes).unwrap();
            let (_, data) = raw.split_once("id: ").unwrap();
            let (id, body) = data.split_once("\ndata: ").unwrap();
            assert!(!id.is_empty() && id.len() <= 128);
            (id.into(), serde_json::from_str(body.trim()).unwrap())
        }
        async fn frame(socket: &mut TcpStream) -> io::Result<(String, Value)> {
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"\n\n") {
                bytes.push(socket.read_u8().await?);
                assert!(bytes.len() < 4096);
            }
            Ok(parse(&bytes))
        }
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let desktop = Arc::new(Desktop::open(&dir)?);
        let mut session = desktop.app.sessions.create(&dir)?;
        let sid = session.header().id.clone();
        session.rename("private-session-name")?;
        drop(session);
        let host = test_host(desktop.clone());
        let network = crate::native_http::Network::start(host.clone(), &dir).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        assert_eq!(send(port, "GET", PATH, "", Value::Null).await?.0, 401);
        assert_eq!(send(port, "GET", PATH, &owner, Value::Null).await?.0, 403);
        let (status, created) = send(
            port,
            "POST",
            "/api/client-auth/pairing/sessions",
            &owner,
            json!({"includeDirect":true,"includeRelay":relay}),
        )
        .await?;
        assert_eq!(status, 201);
        let (status,paired)=send(port,"POST","/api/client-auth/pairing/redeem","",json!({"pairingId":created["pairing"]["id"],"secret":created["pairing"]["secret"],"clientKind":"mobile"})).await?;
        assert_eq!(status, 200);
        let token = paired["clientToken"].as_str().unwrap();
        let mut socket = transfer_request(port, token, "GET", PATH, "", &[]).await?;
        let (start, ready) = frame(&mut socket).await?;
        assert_eq!(ready, json!({"type":"ready","gap":false}));
        let publisher = crate::notifications::Publisher::new(
            desktop.app.clone(),
            host.events.clone(),
            host.notifications.clone(),
        );
        let notify = |id: &str| {
            publisher.observe(&json!({"type":"session.execution.succeeded","id":id,"properties":{"sessionID":sid,"text":"private-session-body"}}))
        };
        notify("evt_a");
        let (first, event) = frame(&mut socket).await?;
        assert_ne!(start, first);
        assert_eq!(
            event,
            json!({"type":"notification","title":"GCode","kind":"completion","sessionId":sid,"tag":format!("admitted_completion_{}_{}_5_evt_a",sid.len(),sid)})
        );
        notify("evt_a");
        notify("evt_b");
        let (second, next) = frame(&mut socket).await?;
        assert_ne!(first, second);
        assert_ne!(event["tag"], next["tag"]);
        let mut replay = transfer_request(
            port,
            token,
            "GET",
            PATH,
            &format!("Last-Event-ID: {first}\r\n"),
            &[],
        )
        .await?;
        assert_eq!(frame(&mut replay).await?, (first.clone(), ready.clone()));
        assert_eq!(frame(&mut replay).await?, (second.clone(), next.clone()));
        let mut stale =
            transfer_request(port, token, "GET", PATH, "Last-Event-ID: invalid\r\n", &[]).await?;
        assert_eq!(
            frame(&mut stale).await?,
            (second.clone(), json!({"type":"ready","gap":true}))
        );
        let revoke = format!(
            "/api/client-auth/clients/{}",
            paired["client"]["id"].as_str().unwrap()
        );
        if relay {
            let raw = created["server"]["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["type"] == "relay")
                .unwrap();
            let tunnel =
                crate::relay::RelayTunnel::new(serde_json::from_value(raw.clone()).unwrap());
            let (head, mut chunks, done, _lease) = tunnel
                .open_sse(
                    PATH,
                    [
                        ("authorization".to_owned(), format!("Bearer {token}")),
                        ("last-event-id".to_owned(), first.clone()),
                        ("accept".to_owned(), "text/event-stream".to_owned()),
                    ]
                    .into(),
                )
                .await
                .unwrap();
            assert_eq!(head.await.unwrap(), 200);
            let mut buffer = Vec::new();
            for expected in [(first, ready), (second, next)] {
                while !buffer.windows(2).any(|w| w == b"\n\n") {
                    buffer.extend(chunks.recv().await.unwrap());
                    assert!(buffer.len() < 8192);
                }
                let end = buffer.windows(2).position(|w| w == b"\n\n").unwrap() + 2;
                assert_eq!(parse(&buffer[..end]), expected);
                buffer.drain(..end);
            }
            assert_eq!(
                send(port, "DELETE", &revoke, &owner, Value::Null).await?.0,
                200
            );
            assert!(done.await.is_ok());
            tunnel.close().await;
        } else {
            assert_eq!(
                send(port, "DELETE", &revoke, &owner, Value::Null).await?.0,
                200
            );
        }
        let mut tail = Vec::new();
        socket.read_to_end(&mut tail).await?;
        assert!(!String::from_utf8_lossy(&tail).contains("data:"));
        assert_eq!(send(port, "GET", PATH, token, Value::Null).await?.0, 401);
        host.network.get().unwrap().stop();
        drop(publisher);
        drop(host);
        drop(desktop);
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    #[ignore = "Requires JDK 17 and GCODE_RELAY_URL pointing to a local gcode-relay"]
    async fn android_relay_pair_session_transfer() -> io::Result<()> {
        mobile_relay(None).await
    }

    #[tokio::test]
    #[ignore = "Requires local Relay, JDK 17 and a loopback GCODE_TEST_URL with tool support"]
    async fn android_relay_live_coding() -> io::Result<()> {
        let base = std::env::var("GCODE_TEST_URL").unwrap();
        let url = url::Url::parse(&base).unwrap();
        assert_eq!(url.host_str(), Some("127.0.0.1"));
        let model = std::env::var("GCODE_TEST_MODEL").unwrap();
        let protocol = std::env::var("GCODE_TEST_PROTOCOL").unwrap();
        let config = json!({"providerId":"mobile-test","config":{
            "name":"Local","package":protocol,"settings":{"baseURL":base},
            "models":{(model):{"name":"Local","capabilities":{"tools":true,"input":["text"]},
                "limit":{"context":16384,"output":2048}}}
        }});
        mobile_relay(Some(config)).await
    }

    async fn mobile_relay(model: Option<Value>) -> io::Result<()> {
        use tokio::process::Command;
        let relay = std::env::var("GCODE_RELAY_URL").unwrap();
        assert_eq!(
            url::Url::parse(&relay).unwrap().host_str(),
            Some("127.0.0.1")
        );
        let dir = std::env::temp_dir().join(format!("gcode-mobile-{}", crate::os::random_uuid()));
        std::fs::create_dir(&dir)?;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let status = Command::new("javac")
            .args(["-encoding", "UTF-8", "-sourcepath"])
            .arg(root.join("../android/src"))
            .arg("-d")
            .arg(&dir)
            .arg(root.join("tests/PairedMobile.java"))
            .status()
            .await?;
        assert!(status.success());
        let host = test_host(Arc::new(Desktop::open(&dir)?));
        let network = crate::native_http::Network::start(host.clone(), &dir).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        let (status, created) = send(
            port,
            "POST",
            "/api/client-auth/pairing/sessions",
            &owner,
            json!({"includeDirect":false,"includeRelay":true,"allowedClientKinds":["mobile"]}),
        )
        .await?;
        assert_eq!(status, 201);
        let project = dir.join("手机 + project");
        std::fs::create_dir(&project)?;
        if let Some(config) = &model {
            let (status, _) = send(
                port,
                "POST",
                "/api/config/providers/custom",
                &owner,
                config.clone(),
            )
            .await?;
            assert_eq!(status, 200);
        }
        let input = json!({"candidate":created["server"]["candidates"][0],
            "redeem":{"pairingId":created["pairing"]["id"],"secret":created["pairing"]["secret"],"clientKind":"mobile"},
            "directory":project,"coding":model.is_some()});
        let mut child = Command::new("java")
            .arg("-cp")
            .arg(&dir)
            .arg("com.jimuqu.gcode.nsh.PairedMobile")
            .stdin(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&serde_json::to_vec(&input)?)
            .await?;
        let limit = if model.is_some() { 210 } else { 50 };
        let result =
            tokio::time::timeout(std::time::Duration::from_secs(limit), child.wait()).await;
        host.network.get().unwrap().stop();
        drop(host);
        tokio::task::yield_now().await;
        let file = std::fs::read(project.join("移动 + #.bin"));
        let code = model.map(|_| std::fs::read_to_string(project.join("hello.ts")));
        std::fs::remove_dir_all(dir)?;
        assert!(result??.success());
        assert!(file?.into_iter().eq((0..=255u8).cycle().take(196_613)));
        if let Some(text) = code {
            assert_eq!(text?, "export const status = 'pending';\n");
        }
        Ok(())
    }

    #[tokio::test]
    #[ignore = "Requires GCODE_RELAY_URL pointing to a local gcode-relay"]
    async fn paired_relay_browser_preview() -> io::Result<()> {
        let relay = std::env::var("GCODE_RELAY_URL").unwrap();
        assert_eq!(
            url::Url::parse(&relay).unwrap().host_str(),
            Some("127.0.0.1")
        );
        let dir = std::env::temp_dir().join(format!("gcode-preview-{}", crate::os::random_uuid()));
        std::fs::create_dir(&dir)?;
        let host = test_host(Arc::new(Desktop::open(&dir)?));
        let network = crate::native_http::Network::start(host.clone(), &dir).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        let (status, created) = send(
            port,
            "POST",
            "/api/client-auth/pairing/sessions",
            &owner,
            json!({"includeDirect":false,"includeRelay":true}),
        )
        .await?;
        assert_eq!(status, 201);
        let candidate = created["server"]["candidates"][0].clone();
        let (status, health) = send(port, "GET", "/health", "", Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(health["serverId"], candidate["serverId"]);
        assert!(health["hostId"].as_str().is_some_and(|id| !id.is_empty()));
        assert_eq!(created["server"]["serverId"], health["serverId"]);
        let (status,paired) = send(port,"POST","/api/client-auth/pairing/redeem","",
            json!({"pairingId":created["pairing"]["id"],"secret":created["pairing"]["secret"],"clientKind":"desktop"})).await?;
        assert_eq!(status, 200);
        assert_eq!(paired["server"]["hostId"], health["hostId"]);
        let token = paired["clientToken"].as_str().unwrap().to_owned();
        let candidates = "/api/client-auth/connection/candidates";
        let (status, local) = send(port, "GET", candidates, &owner, Value::Null).await?;
        assert_eq!(status, 200);
        assert!(local.get("client").is_none());
        assert_eq!(
            local["candidates"].as_array().unwrap().last(),
            Some(&candidate)
        );
        let (status, mut linked) = send(port, "GET", candidates, &token, Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(
            linked.as_object_mut().unwrap().remove("client"),
            Some(
                json!({"id":paired["client"]["id"],"pairingId":created["pairing"]["id"],"usesRelay":true})
            )
        );
        assert_eq!(linked, local);
        let (status, direct) = send(
            port,
            "POST",
            "/api/client-auth/pairing/sessions",
            &owner,
            json!({"includeDirect":true,"includeRelay":false}),
        )
        .await?;
        assert_eq!(status, 201);
        assert_eq!(direct["server"]["serverId"], health["serverId"]);
        assert_eq!(direct["pairing"]["usesRelay"], false);
        let (status, phone) = send(
            port,
            "POST",
            "/api/client-auth/pairing/redeem",
            "",
            json!({"pairingId":direct["pairing"]["id"],"secret":direct["pairing"]["secret"],"clientKind":"mobile"}),
        )
        .await?;
        assert_eq!(status, 200);
        assert_eq!(phone["server"]["hostId"], health["hostId"]);
        let spoof = format!(
            "{candidates}?clientId={}&usesRelay=true",
            paired["client"]["id"].as_str().unwrap()
        );
        let (status, restricted) = send(
            port,
            "GET",
            &spoof,
            phone["clientToken"].as_str().unwrap(),
            Value::Null,
        )
        .await?;
        assert_eq!(status, 200);
        let mut expected = local;
        expected["candidates"].as_array_mut().unwrap().pop();
        expected["client"] = json!({"id":phone["client"]["id"],"pairingId":direct["pairing"]["id"],"usesRelay":false});
        assert_eq!(restricted, expected);
        let origin = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let base = format!("http://{}", origin.local_addr()?);
        let serve = async {
            for _ in 0..4 {
                let (mut stream, _) = origin.accept().await?;
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(stream.read_u8().await?);
                    assert!(request.len() < 16384);
                }
                let request = String::from_utf8(request).unwrap();
                assert!(!request.contains(&token));
                let (status, body) = match request.split_whitespace().nth(1).unwrap() {
                    "/" => ("200 OK".into(), "GCODE_E2E_ROOT_OK".to_owned()),
                    "/en/" => ("200 OK".into(), "GCODE_E2E_EN_OK".to_owned()),
                    "/redir" => (
                        format!("302 Found\r\nLocation: {base}/docs/\r\nSet-Cookie: lang=zh"),
                        String::new(),
                    ),
                    "/large" => ("200 OK".into(), "Q".repeat(300 * 1024)),
                    _ => panic!("unexpected preview path"),
                };
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(reply.as_bytes()).await?;
            }
            Ok::<_, io::Error>(())
        };
        let client = crate::browser_proxy::tests::verify_relay_browser_proxy(
            candidate,
            token.clone(),
            format!("{base}/"),
        );
        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(35), async {
            tokio::join!(serve, client)
        })
        .await?;
        result?;
        host.network.get().unwrap().stop();
        drop(host);
        tokio::task::yield_now().await;
        std::fs::remove_dir_all(dir)
    }

    #[tokio::test]
    async fn paired_client_creates_session_and_revocation_takes_effect() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "gcode-host-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        std::fs::create_dir(&dir)?;
        let data = dir.join("history");
        let config = dir.join(".gcode");
        {
            let app = gcode_core::Application::open(&dir)?;
            app.sessions.set_data_dir(&data)?;
        }
        let desktop = Arc::new(Desktop::open(&dir)?);
        assert_eq!(desktop.app.sessions.data_dir(), data);
        assert_eq!(desktop.app.sessions.config_dir(), config);
        let themes = config.join("themes");
        std::fs::create_dir_all(&themes)?;
        std::fs::write(themes.join("broken.json"), "{")?;
        std::fs::write(
            themes.join("valid.json"),
            r#"{"metadata":{"id":"custom"},"colors":{}}"#,
        )?;
        let host = test_host(desktop);
        let network = crate::native_http::Network::start(host.clone(), &config).await?;
        let (_, port, owner) = network.local();
        assert!(host.network.set(network).is_ok());
        assert!(config.join("native-port").is_file());
        assert!(!data.join("native-port").exists());
        let (status, agents) = send(port, "GET", "/api/agent", &owner, Value::Null).await?;
        assert_eq!(status, 200);
        let names = ["scout", "planner", "worker", "reviewer"];
        let rows = agents.as_array().unwrap();
        assert_eq!(rows.len(), names.len());
        for (row, name) in rows.iter().zip(names) {
            assert_eq!(row["name"], name);
            assert!(row.get("mode").is_none());
            assert_eq!(row["scope"], "builtin");
            assert_eq!(row["builtin"], true);
        }
        let (status, metadata) = send(
            port,
            "POST",
            "/api/config/agents/metadata",
            &owner,
            json!({"names":names}),
        )
        .await?;
        assert_eq!(status, 200);
        assert!(metadata.get("disabled").is_none());
        for name in names {
            assert_eq!(metadata["agents"][name]["scope"], "builtin");
            assert_eq!(metadata["agents"][name]["builtin"], true);
        }
        let role = "/api/config/agents/reviewer";
        let detail_path = "/api/config/agents/reviewer/config";
        let (status, builtin) = send(port, "GET", detail_path, &owner, Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(builtin["scope"], "builtin");
        let payload = json!({"scope":"user","native":{"prompt":"Check the changes"}});
        assert_eq!(send(port, "POST", role, &owner, payload).await?.0, 200);
        let (status, detail) = send(port, "GET", detail_path, &owner, Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(detail["scope"], "user");
        assert_eq!(detail["config"]["prompt"], "Check the changes");
        let remove = json!({"scope":"user"});
        assert_eq!(send(port, "DELETE", role, &owner, remove).await?.0, 200);
        let (status, restored) = send(port, "GET", detail_path, &owner, Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(restored, builtin);
        let (status, voice) = send(port, "GET", "/api/voice/settings", &owner, Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(voice["sttProvider"], "local");
        let models = "/api/dictation/status?provider=local";
        assert_eq!(send(port, "GET", models, "", Value::Null).await?.0, 401);
        let (status, capabilities) = send(port, "GET", models, &owner, Value::Null).await?;
        assert_eq!(status, 200);
        let languages = crate::local_speech::languages();
        assert_eq!(capabilities["provider"], "local");
        assert_eq!(capabilities["models"], json!([]));
        assert_eq!(capabilities["languages"], json!(languages));
        assert_eq!(capabilities["supported"], !languages.is_empty());
        if cfg!(windows) {
            assert_eq!(capabilities["engine"], "sapi");
        }
        let unsupported = if !cfg!(windows) {
            "local_unsupported"
        } else if languages.is_empty() {
            "local_not_installed"
        } else {
            "local_language_unsupported"
        };
        if languages.is_empty() {
            assert_eq!(capabilities["code"], unsupported);
        } else {
            assert!(capabilities.get("code").is_none());
        }
        assert_eq!(
            host.request("GET", models, &Value::Null).await.unwrap()["body"],
            capabilities
        );
        for (method, path) in [
            ("POST", "/api/dictation/models/whisper-tiny-int8/download"),
            ("DELETE", "/api/dictation/models/whisper-tiny-int8"),
        ] {
            let (status, error) = send(port, method, path, &owner, Value::Null).await?;
            assert_eq!(status, 501);
            assert_eq!(error["code"], "local_unsupported");
        }
        let (_, unchanged) = send(port, "GET", "/api/voice/settings", &owner, Value::Null).await?;
        assert_eq!(unchanged, voice);
        let (status, enabled_voice) = send(
            port,
            "PUT",
            "/api/voice/settings",
            &owner,
            json!({"dictationEnabled":true}),
        )
        .await?;
        if languages.is_empty() {
            assert_eq!(status, 400);
            assert_eq!(enabled_voice["code"], unsupported);
        } else {
            assert_eq!(status, 200);
            assert_eq!(enabled_voice["dictationEnabled"], true);
            assert_eq!(enabled_voice["sttProvider"], "local");
        }
        let (status, _) = send(
            port,
            "PUT",
            "/api/voice/settings",
            &owner,
            json!({"dictationEnabled":true,"sttProvider":"openai-compatible"}),
        )
        .await?;
        assert_eq!(status, 200);
        assert!(config.join("voice-settings.json").is_file());
        assert!(!data.join("voice-settings.json").exists());
        let settings = "/api/config/settings";
        assert_eq!(send(port, "GET", settings, "", Value::Null).await?.0, 401);
        let (status, transports) = send(
            port,
            "GET",
            "/api/client-auth/pairing/transports",
            &owner,
            Value::Null,
        )
        .await?;
        assert_eq!(status, 200);
        let lan = transports["lan"].as_str();
        let origin = lan.unwrap_or_else(|| transports["local"].as_str().unwrap());
        let address: std::net::SocketAddr =
            origin.strip_prefix("http://").unwrap().parse().unwrap();
        assert_eq!(address.port(), port);
        if lan.is_some() {
            assert!(matches!(address.ip(), std::net::IpAddr::V4(ip) if ip.is_private()));
            assert!(std::net::UdpSocket::bind((address.ip(), 0)).is_ok());
        } else {
            assert!(address.ip().is_loopback());
        }
        eprintln!("direct pairing over private interface: {}", lan.is_some());
        let sessions = "/api/client-auth/pairing/sessions";
        let (status, created) = send(
            port,
            "POST",
            sessions,
            &owner,
            json!({"allowedClientKinds":["mobile"]}),
        )
        .await?;
        assert_eq!(status, 201);
        let req = json!({"pairingId":created["pairing"]["id"],"secret":created["pairing"]["secret"],"clientKind":"mobile"});
        let redeem = "/api/client-auth/pairing/redeem";
        assert_eq!(created["server"]["candidates"][0]["url"], origin);
        let (status, health) = send(port, "GET", "/health", "", Value::Null).await?;
        assert_eq!(status, 200);
        assert!(health["serverId"].is_string());
        assert!(health["hostId"].as_str().is_some_and(|id| !id.is_empty()));
        assert_eq!(created["server"]["serverId"], health["serverId"]);
        let (status, paired) = send_to(address, "POST", redeem, "", req.clone()).await?;
        assert_eq!(status, 200);
        assert_eq!(paired["server"]["hostId"], health["hostId"]);
        assert_eq!(send(port, "POST", redeem, "", req).await?.0, 410);
        let token = paired["clientToken"].as_str().unwrap();
        let (status, paired_models) = send_to(address, "GET", models, token, Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(paired_models, capabilities);
        let mut voice_events = host.subscribe_events();
        let (status, rejected) = send_to(
            address,
            "PUT",
            "/api/voice/settings",
            token,
            json!({"sttProvider":"local","sttLanguage":"zz-ZZ"}),
        )
        .await?;
        assert_eq!(status, 400);
        assert_eq!(rejected["error"], unsupported);
        let (_, saved) = send_to(address, "GET", "/api/voice/settings", token, Value::Null).await?;
        assert_eq!(saved["sttProvider"], "openai-compatible");
        assert_eq!(saved["dictationEnabled"], true);
        let (status, disabled) = send_to(
            address,
            "PUT",
            "/api/voice/settings",
            token,
            json!({"dictationEnabled":false}),
        )
        .await?;
        assert_eq!(status, 200);
        assert_eq!(disabled["dictationEnabled"], false);
        let mut changes = Vec::new();
        while let Ok((directory, event)) = voice_events.try_recv() {
            if event["type"] == "gcode:speech-settings-changed" {
                assert_eq!(directory, "global");
                changes.push(event);
            }
        }
        assert_eq!(changes.len(), 1);
        assert_eq!(
            *changes[0],
            json!({"type":"gcode:speech-settings-changed","properties":{}})
        );
        #[cfg(windows)]
        if let Some(pcm) = crate::local_speech::test_audio() {
            tokio::time::timeout(
                std::time::Duration::from_secs(140),
                paired_local_speech(port, token, &pcm),
            )
            .await??;
            eprintln!("Paired local speech over HTTP and WebSocket succeeded");
        }
        let (status, invalid) = send_to(
            address,
            "GET",
            "/api/dictation/status?provider=other",
            token,
            Value::Null,
        )
        .await?;
        assert_eq!(status, 400);
        assert_eq!(invalid["code"], "invalid_dictation_provider");
        let (status, available) = send_to(
            address,
            "GET",
            "/api/client-auth/connection/candidates",
            token,
            Value::Null,
        )
        .await?;
        assert_eq!(status, 200);
        assert_eq!(
            available["client"],
            json!({"id":paired["client"]["id"],"pairingId":created["pairing"]["id"],"usesRelay":false})
        );
        if lan.is_some() {
            assert_eq!(available["candidates"][0]["url"], origin);
        }
        let storage = "/api/config/storage";
        let next = dir.join("next");
        let selection = json!({"dataDirectory":next});
        assert_eq!(
            send(port, "PUT", storage, token, selection.clone())
                .await?
                .0,
            403
        );
        assert_eq!(
            send(port, "GET", storage, &owner, Value::Null).await?.1["dataDirectory"],
            json!(data)
        );
        assert_eq!(
            send(port, "PUT", storage, &owner, selection.clone()).await?,
            (200, selection.clone())
        );
        assert_eq!(
            send(port, "GET", storage, &owner, Value::Null).await?,
            (200, selection)
        );
        assert!(next.join("sessions").is_dir());
        assert!(config.join("session-roots.json").is_file());
        assert!(!next.join("native-port").exists());
        let create = "/api/config/providers/custom";
        let config = json!({"providerId":"local-test","config":{
            "name":"Test","package":"openai-responses","settings":{"baseURL":"https://example.com"},
            "models":{"test":{"name":"Test","capabilities":{"tools":true,"input":["text"]},"limit":{"context":4096,"output":256}}}
        }});
        assert_eq!(send(port, "POST", create, &owner, config).await?.0, 200);
        let delete = "/api/config/providers/custom/local-test?scope=config&directory=%2Fdemo";
        assert_eq!(
            send(port, "DELETE", delete, token, Value::Null).await?.0,
            403
        );
        let obsolete = "/api/provider/local-test/auth?scope=config";
        assert_eq!(
            send(port, "DELETE", obsolete, &owner, Value::Null).await?.0,
            404
        );
        let (status, receipt) = send(port, "DELETE", delete, &owner, Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(receipt["removed"], true);
        let (status, catalog) = send(port, "GET", "/api/config/themes", token, Value::Null).await?;
        assert_eq!(status, 200);
        assert_eq!(catalog["themes"][0]["metadata"]["id"], "custom");
        assert_eq!(catalog["skipped"], 1);
        assert_eq!(
            send(port, "GET", settings, token, Value::Null).await?.0,
            200
        );
        assert_eq!(send(port, "POST", sessions, token, json!({})).await?.0, 403);
        let (status, ticket) = send(port, "POST", "/auth/url-token", token, Value::Null).await?;
        assert_eq!(status, 200);
        let key = ticket["token"].as_str().unwrap();
        assert!(key != token);
        let scoped = format!("/api/remote-desktop/ws?gcode_url_token={key}");
        assert_ne!(send(port, "GET", &scoped, "", Value::Null).await?.0, 401);
        assert_eq!(send(port, "GET", &scoped, "", Value::Null).await?.0, 401);
        let path = format!(
            "/api/session?{}",
            url::form_urlencoded::Serializer::new(String::new())
                .append_pair("directory", &dir.to_string_lossy())
                .finish()
        );
        let (status, session) = send(port, "POST", &path, token, json!({})).await?;
        assert_eq!(status, 200);
        assert!(session["id"].is_string());
        let sid = session["id"].as_str().unwrap();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            paired_forms(&host, port, token, sid, &dir),
        )
        .await??;
        history_events(&host, port, token, sid).await?;
        let (status, search) = send(
            port,
            "GET",
            "/api/gcode/content-search?q=example&limit=30",
            token,
            Value::Null,
        )
        .await?;
        assert_eq!(status, 200);
        assert_eq!(search["hits"], json!([]));
        let workspaces = "/api/gcode/workspaces";
        let (status, saved) = send(port, "POST", workspaces, token,
            json!({"paths":[dir],"label":"Workspace","activate":true,"prepend":true,"createWorkspace":true})).await?;
        assert_eq!(status, 200);
        let project = saved["project"]["id"].as_str().unwrap();
        let (status, updated) = send(
            port,
            "PATCH",
            &format!("{workspaces}/{project}"),
            token,
            json!({"paths":[]}),
        )
        .await?;
        assert_eq!(status, 200);
        assert_eq!(updated["project"]["paths"], json!([]));
        let order = "/api/gcode/message-queue/worktrees/order";
        let update = json!({"projectDirectory":dir,"requestID":"one","expectedRevision":0,"orderedPaths":[dir]});
        assert_eq!(
            send(port, "PUT", order, token, update.clone()).await?.0,
            200
        );
        let mut stale = update;
        stale["requestID"] = "two".into();
        assert_eq!(send(port, "PUT", order, token, stale).await?.0, 409);
        let revoke = format!(
            "/api/client-auth/clients/{}",
            paired["client"]["id"].as_str().unwrap()
        );
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            transfer_and_revoke(port, token, &dir, &owner, &revoke),
        )
        .await??;
        assert_eq!(
            send(
                port,
                "GET",
                "/api/client-auth/connection/candidates",
                token,
                Value::Null
            )
            .await?
            .0,
            401
        );
        assert_eq!(
            send(port, "GET", settings, token, Value::Null).await?.0,
            401
        );
        host.network.get().unwrap().stop();
        drop(host);
        tokio::task::yield_now().await;
        std::fs::remove_dir_all(dir)
    }
}
