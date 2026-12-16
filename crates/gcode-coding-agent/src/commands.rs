mod logs;
mod wait;
use super::{Arc, AtomicBool, Mutex, Ordering, Tool};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::Weak,
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const FOREGROUND_LIMIT: Duration = Duration::from_secs(120);
const OUTPUT_LIMIT: usize = 8192;
const COMPLETED_LIMIT: usize = 64;

struct Task {
    id: String,
    session: String,
    call: String,
    command: String,
    can_detach: bool,
    log: std::path::PathBuf,
    changed: Arc<Notify>,
    owner: Weak<AtomicBool>,
    started: Instant,
    stop: AtomicBool,
    completed: std::sync::Condvar,
    detached: Notify,
    state: Mutex<State>,
}
#[derive(Default)]
struct State {
    background: bool,
    delivered: bool,
    finalizing: bool,
    truncated: bool,
    details: Value,
    tail: Vec<u8>,
    finished: Option<(&'static str, u64)>,
}
impl Task {
    fn protected(&self) -> bool {
        let s = self.state.lock().unwrap();
        s.finished.is_none()
            || (s.background
                && !s.delivered
                && self
                    .owner
                    .upgrade()
                    .is_some_and(|o| !o.load(Ordering::Acquire)))
    }
    fn detach(&self) -> bool {
        if !self.can_detach {
            return false;
        }
        let mut s = self.state.lock().unwrap();
        if s.finalizing || s.finished.is_some() || self.stop.load(Ordering::Acquire) {
            return false;
        }
        s.background = true;
        self.detached.notify_one();
        true
    }
    fn cancel(&self, foreground_only: bool) -> bool {
        let s = self.state.lock().unwrap();
        if s.finalizing || s.finished.is_some() || (foreground_only && s.background) {
            return false;
        }
        self.stop.store(true, Ordering::Release);
        true
    }
    fn snapshot(&self, s: &State, output: bool) -> Value {
        let (status, seconds) = s
            .finished
            .unwrap_or(("running", self.started.elapsed().as_secs()));
        let mut v = json!({"id":self.id,"callID":self.call,"command":self.command,"status":status,
            "background":s.background,"seconds":seconds,"stopping":self.stop.load(Ordering::Acquire)});
        if s.background {
            v["logPath"] = json!(self.log);
        }
        if output {
            v["output"] = json!(super::batch::preview(&s.tail));
            v["truncated"] = json!(s.truncated);
        }
        if s.background && s.finished.is_some() {
            if let Some(details) = s.details.as_object() {
                for key in [
                    "truncated",
                    "exitCode",
                    "fullOutputPath",
                    "fullOutputError",
                    "error",
                ] {
                    if let Some(value) = details.get(key) {
                        v[key] = value.clone();
                    }
                }
            }
        }
        v
    }
    fn finish(&self, result: &Result<Value, String>) {
        let mut s = self.state.lock().unwrap();
        let status = match result {
            Ok(v) if v["isError"] != true => "completed",
            _ if self.stop.load(Ordering::Acquire) => "stopped",
            _ => "failed",
        };
        let text = match result {
            Ok(v) => {
                s.details = v["details"].clone();
                v["text"].as_str().unwrap_or_default()
            }
            Err(e) => {
                s.details = json!({"error":e,"truncated":s.truncated});
                if !s.tail.is_empty() {
                    s.finished = Some((status, self.started.elapsed().as_secs()));
                    self.completed.notify_all();
                    self.changed.notify_waiters();
                    return;
                }
                e
            }
        };
        let bytes = text.as_bytes();
        s.truncated |= bytes.len() > OUTPUT_LIMIT;
        s.tail = bytes[bytes.len().saturating_sub(OUTPUT_LIMIT)..].to_vec();
        s.finished = Some((status, self.started.elapsed().as_secs()));
        self.completed.notify_all();
        self.changed.notify_waiters();
    }
}

#[derive(Default)]
struct Registry {
    history: Mutex<std::collections::HashMap<String, Vec<Value>>>,
    waits: Mutex<Vec<(Weak<AtomicBool>, f64)>>,
    root: std::path::PathBuf,
    changed: Arc<Notify>,
    closed: AtomicBool,
    rows: Mutex<VecDeque<Arc<Task>>>,
}
impl Drop for Registry {
    fn drop(&mut self) {
        for task in self.rows.get_mut().unwrap_or_else(|e| e.into_inner()) {
            task.stop.store(true, Ordering::Release);
        }
    }
}
#[derive(Clone)]
pub struct ShellTasks(Arc<Registry>);
#[cfg(test)]
impl Default for ShellTasks {
    fn default() -> Self {
        Self::open(std::env::temp_dir().join(gcode_sessions::new_run_id().unwrap())).unwrap()
    }
}
impl ShellTasks {
    pub(super) fn changes(&self) -> &Notify {
        &self.0.changed
    }

    pub(super) fn updates(&self, owner: &Arc<AtomicBool>) -> (usize, Vec<Value>) {
        let owner = Arc::downgrade(owner);
        let mut pending = 0;
        let mut ready = Vec::new();
        for task in self
            .0
            .rows
            .lock()
            .unwrap()
            .iter()
            .rev()
            .filter(|task| task.owner.ptr_eq(&owner))
        {
            let mut state = task.state.lock().unwrap();
            if !state.background || state.delivered {
                continue;
            }
            if state.finished.is_none() {
                pending += 1;
                continue;
            }
            state.delivered = true;
            if task.stop.load(Ordering::Acquire) {
                continue;
            }
            let mut result = task.snapshot(&state, false);
            result["summary"] = json!(super::batch::preview(&state.tail)
                .chars()
                .rev()
                .take(512)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>());
            ready.push(result);
        }
        (pending, ready)
    }

    pub fn stop_session(&self, sid: &str) {
        for task in self
            .0
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|task| task.session == sid)
        {
            task.cancel(false);
        }
    }

    pub fn shutdown(&self, budget: Duration) -> bool {
        let started = Instant::now();
        let tasks = {
            let rows = self.0.rows.lock().unwrap_or_else(|e| e.into_inner());
            self.0.closed.store(true, Ordering::Release);
            rows.clone()
        };
        for task in &tasks {
            task.cancel(false);
        }
        tasks.iter().all(|task| {
            let state = task.state.lock().unwrap_or_else(|e| e.into_inner());
            let (state, _) = task
                .completed
                .wait_timeout_while(state, budget.saturating_sub(started.elapsed()), |s| {
                    s.finished.is_none()
                })
                .unwrap_or_else(|e| e.into_inner());
            state.finished.is_some()
        })
    }

    pub fn active_session_ids(&self) -> std::io::Result<Vec<String>> {
        let unavailable = || std::io::Error::other("shell task registry unavailable");
        let rows = self.0.rows.lock().map_err(|_| unavailable())?;
        let mut ids = Vec::new();
        for task in rows.iter() {
            let state = task.state.lock().map_err(|_| unavailable())?;
            if state.finished.is_none() {
                ids.push(task.session.clone());
            }
        }
        Ok(ids)
    }

    fn find(&self, sid: &str, id: &str) -> Option<Arc<Task>> {
        self.0
            .rows
            .lock()
            .unwrap()
            .iter()
            .find(|r| r.session == sid && r.id == id)
            .cloned()
    }
    pub fn snapshot(&self, sid: &str, output: bool) -> Vec<Value> {
        let mut result: Vec<_> = self
            .0
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.session == sid)
            .filter_map(|r| {
                let s = r.state.lock().unwrap();
                if (output && (!s.background || s.finished.is_some()))
                    || (!s.background && s.finished.is_some())
                {
                    return None;
                }
                Some(r.snapshot(&s, output))
            })
            .collect();
        if !output {
            if let Some(rows) = self.0.history.lock().unwrap().get(sid) {
                result.extend_from_slice(rows)
            }
        }
        result
    }
    pub fn stop(&self, sid: &str, id: &str) -> bool {
        self.find(sid, id).is_some_and(|r| r.cancel(false))
    }
    pub fn background(&self, sid: &str, id: &str) -> bool {
        self.find(sid, id).is_some_and(|r| r.detach())
    }
    pub(super) fn cancel_foreground(&self, owner: &Arc<AtomicBool>) {
        let owner = Arc::downgrade(owner);
        for r in self
            .0
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.owner.ptr_eq(&owner))
        {
            r.cancel(true);
        }
    }
    pub(super) fn prompt(&self, sid: &str) -> String {
        let mut lines = Vec::new();
        for t in self
            .0
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|t| t.session == sid)
        {
            let state = t.state.lock().unwrap();
            if state.background {
                lines.push(format!(
                    "{}: {}",
                    t.id,
                    state.finished.map_or("running", |s| s.0)
                ));
            }
        }
        if lines.is_empty() {
            return String::new();
        }
        format!("\nBackground shell tasks (task_id: status). Do not start duplicates.\n{}",lines.join("\n"))
    }
    pub(super) fn manage(&self, sid: &str, op: &str, args: &Value) -> Result<Value, String> {
        let id = args["task_id"].as_str().ok_or("Missing task_id")?;
        let t = self.find(sid, id).ok_or("Unknown or expired task")?;
        if !t.state.lock().unwrap().background {
            return Err("Not a background task".into());
        }
        if op == "task_stop" && !t.cancel(false) {
            return Err("Task already finished".into());
        }
        let state = t.state.lock().unwrap();
        Ok(t.snapshot(&state, true))
    }
    fn register(
        &self,
        session: &str,
        call: &str,
        text: &str,
        owner: &Arc<AtomicBool>,
        background: bool,
    ) -> Result<Arc<Task>, String> {
        let mut rows = self.0.rows.lock().unwrap();
        if self.0.closed.load(Ordering::Acquire) {
            return Err("Shell task registry closed".into());
        }
        let mut done = 0;
        rows.retain(|r| {
            let state = r.state.lock().unwrap();
            if state.finished.is_none()
                || (state.background
                    && !state.delivered
                    && r.owner
                        .upgrade()
                        .is_some_and(|o| !o.load(Ordering::Acquire)))
            {
                return true;
            }
            if !state.background {
                return false;
            }
            done += 1;
            done <= COMPLETED_LIMIT
        });
        if owner.load(Ordering::Acquire) {
            return Err("cancelled".into());
        }
        if rows.len() - done.min(COMPLETED_LIMIT) >= 64 {
            return Err("Too many running shell tasks".into());
        }
        let id = gcode_sessions::new_run_id().map_err(|e| e.to_string())?;
        let task = Arc::new(Task {
            log: self.log_path(session, &id).map_err(|e| e.to_string())?,
            changed: self.0.changed.clone(),
            id,
            session: session.into(),
            call: call.into(),
            command: text.chars().take(4096).collect(),
            can_detach: can_detach(text),
            owner: Arc::downgrade(owner),
            started: Instant::now(),
            stop: AtomicBool::new(false),
            completed: std::sync::Condvar::new(),
            detached: Notify::new(),
            state: Mutex::new(State {
                background,
                ..Default::default()
            }),
        });
        rows.push_front(task.clone());
        Ok(task)
    }
    pub(super) async fn execute(
        &self,
        session: &str,
        call: &str,
        mut args: Value,
        owner: &Arc<AtomicBool>,
        mut output: impl FnMut(&[u8]) + Send + 'static,
        cwd: std::path::PathBuf,
    ) -> Result<Value, String> {
        let explicit = match args
            .as_object_mut()
            .and_then(|o| o.remove("run_in_background"))
        {
            Some(Value::Bool(v)) => v,
            None => false,
            _ => return Err("Invalid run_in_background".into()),
        };
        let text = args["command"]
            .as_str()
            .filter(|t| !t.trim().is_empty())
            .ok_or("Missing command")?;
        if !explicit {
            let mut waits = self.0.waits.lock().unwrap();
            waits.retain(|(w, _)| w.strong_count() > 0);
            let key = Arc::downgrade(owner);
            let i = waits
                .iter()
                .position(|(w, _)| w.ptr_eq(&key))
                .unwrap_or_else(|| {
                    waits.push((key, 0.));
                    waits.len() - 1
                });
            if let Some(result) = wait::blocked(text, &mut waits[i].1) {
                return Ok(result);
            }
        }
        let task = self.register(session, call, text, owner, explicit)?;
        let registry = Arc::downgrade(&self.0);
        let worker = task.clone();
        let job = tokio::task::spawn_blocking(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                gcode_tools::execute_managed_shell(
                    &worker.log,
                    &cwd,
                    &args,
                    &worker.stop,
                    |bytes| {
                        let mut s = worker.state.lock().unwrap();
                        s.tail.extend_from_slice(bytes);
                        let excess = s.tail.len().saturating_sub(OUTPUT_LIMIT);
                        s.truncated |= excess > 0;
                        s.tail.drain(..excess);
                        let foreground = !s.background;
                        drop(s);
                        if foreground {
                            output(bytes)
                        }
                    },
                    || {
                        let mut state = worker.state.lock().unwrap();
                        state.finalizing = true;
                        state.background.then_some(OUTPUT_LIMIT)
                    },
                )
            }))
            .unwrap_or_else(|_| Err("Shell worker failed".into()));
            worker.finish(&result);
            worker.save_status();
            if worker.state.lock().unwrap().background {
                if let Some(registry) = registry.upgrade() {
                    ShellTasks(registry).prune_logs();
                }
            }
            result
        });
        if !explicit {
            let limit = task.can_detach.then_some(FOREGROUND_LIMIT);
            return wait_foreground(task, job, limit).await;
        }
        Ok(background_result(&task))
    }
}

async fn wait_foreground(
    task: Arc<Task>,
    mut job: tokio::task::JoinHandle<Result<Value, String>>,
    limit: Option<Duration>,
) -> Result<Value, String> {
    tokio::select! {
        biased;
        result = &mut job => return result.unwrap_or_else(|e| Err(e.to_string())),
        _ = task.detached.notified() => {},
        _ = tokio::time::sleep(limit.unwrap_or_default()), if limit.is_some() => {
            if !task.detach() {
                return job.await.unwrap_or_else(|e| Err(e.to_string()));
            }
        }
    }
    Ok(background_result(&task))
}

fn background_result(task: &Task) -> Value {
    json!({"task_id":task.id,"status":"background","logPath":task.log,"message":"Continue independent work or finish this turn. You will be notified when this task exits. Use read on logPath only for needed interim output; never poll or sleep. Use task_stop to cancel."})
}

fn can_detach(command: &str) -> bool {
    !matches!(
        command
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "sleep" | "start-sleep" | "timeout" | "timeout.exe"
    )
}
pub(super) fn configure(tools: &mut Vec<Tool>) {
    if let Some(read) = tools.iter_mut().find(|t| t.name == "read") {
        read.description.push_str(" For background command output, use this tool with path set to the returned logPath and optional offset and limit. Read only when intermediate output is needed. Do not poll.");
    }
    let Some(bash) = tools.iter_mut().find(|t| t.name == "bash") else {
        return;
    };
    bash.parameters["properties"]["run_in_background"] = json!({"type":"boolean","description":"Return a task_id immediately and continue working. Use for independent work. Completion automatically resumes this session. Do not sleep or poll. Do not append &."});
    bash.description.push_str(" Foreground sleep, Start-Sleep or timeout waits of 25 seconds or longer are blocked. Never chain short waits or poll logs. Use run_in_background for long work or bounded condition checks. Finish the turn when waiting; completion resumes you automatically. Use read on logPath only for an interim inspection. Most commands continue in the background after 120 seconds. An explicit timeout remains a hard limit. A background result does not mean success.");
    tools.push(Tool{name:"task_stop".into(),description:"Stop one background shell task in this session.".into(),parameters:json!({"type":"object","properties":{"task_id":{"type":"string"}},"required":["task_id"],"additionalProperties":false})});
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn start_shell(tasks: &ShellTasks, owner: &Arc<AtomicBool>) -> Result<Value, String> {
        let command = if cfg!(windows) {
            "[Console]::WriteLine($PID); Start-Sleep 20"
        } else {
            "echo $$; exec sleep 20"
        };
        tasks
            .execute(
                "s",
                "call",
                json!({"command":command,"run_in_background":true}),
                owner,
                |_| {},
                std::env::temp_dir(),
            )
            .await
    }

    async fn shell_pid(tasks: &ShellTasks, handle: &Value) -> u32 {
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let row = tasks.manage("s", "inspect", handle).unwrap();
                assert_eq!(row["status"], "running", "{row}");
                let output = row["output"].as_str().unwrap();
                if output.ends_with('\n') {
                    return output.trim().parse().unwrap();
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .unwrap()
    }

    fn alive(pid: u32) -> bool {
        #[cfg(windows)]
        let result = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!("if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ exit 0 }} else {{ exit 1 }}"))
            .output();
        #[cfg(not(windows))]
        let result = std::process::Command::new("/bin/bash")
            .args(["-c", &format!("kill -0 {pid}")])
            .output();
        result.unwrap().status.success()
    }

    #[tokio::test]
    async fn shutdown_closes_registration_and_reaps_only_its_own_shells() {
        let tasks = ShellTasks::default();
        let other = ShellTasks::default();
        let owner = Arc::new(AtomicBool::new(false));
        let first = start_shell(&tasks, &owner).await.unwrap();
        let second = start_shell(&other, &owner).await.unwrap();
        let pid = shell_pid(&tasks, &first).await;
        let sibling = shell_pid(&other, &second).await;
        tasks.cancel_foreground(&owner);
        assert!(alive(pid));
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let closing = tasks.clone();
        let ready = barrier.clone();
        let shutdown = tokio::task::spawn_blocking(move || {
            ready.wait();
            closing.shutdown(Duration::from_secs(3))
        });
        barrier.wait();
        let racing = start_shell(&tasks, &owner).await;
        assert!(shutdown.await.unwrap());
        if let Ok(handle) = racing {
            assert_eq!(
                tasks.manage("s", "inspect", &handle).unwrap()["status"],
                "stopped"
            );
        }
        assert!(tasks.active_session_ids().unwrap().is_empty());
        assert_eq!(
            start_shell(&tasks, &owner).await.unwrap_err(),
            "Shell task registry closed"
        );
        assert!(tasks.shutdown(Duration::ZERO));
        assert!(!alive(pid));
        assert!(alive(sibling));
        assert!(other.shutdown(Duration::from_secs(3)));
        assert!(!alive(sibling));
    }

    #[test]
    fn completion_is_scoped_delivered_once_and_never_replayed_on_reopen() {
        let tasks = ShellTasks::default();
        let owner = Arc::new(AtomicBool::new(false));
        let other = Arc::new(AtomicBool::new(false));
        let job = tasks.register("s", "call", "build", &owner, true).unwrap();
        std::fs::write(&job.log, "log").unwrap();
        assert_eq!(tasks.updates(&owner).0, 1);
        job.finish(&Ok(json!({"text":"done"})));
        job.save_status();
        assert!(tasks.updates(&other).1.is_empty());
        assert_eq!(tasks.updates(&owner).1.len(), 1);
        assert!(tasks.updates(&owner).1.is_empty());
        let stopped = tasks.register("s", "stop", "build", &owner, true).unwrap();
        assert!(tasks.stop("s", &stopped.id));
        stopped.finish(&Err("stopped".into()));
        assert_eq!(tasks.updates(&owner), (0, vec![]));
        let restored = ShellTasks::open(tasks.0.root.clone()).unwrap();
        assert_eq!(restored.snapshot("s", false)[0]["status"], "completed");
        assert!(restored.snapshot("s", true).is_empty());
        assert!(restored.updates(&owner).1.is_empty());
        restored.forget_session("s");
        std::fs::remove_dir(&tasks.0.root).unwrap();
    }

    #[test]
    fn manual_background_respects_foreground_only_commands_and_preserves_stop() {
        let tasks = ShellTasks::default();
        let owner = Arc::new(AtomicBool::new(false));
        for command in [
            "sleep 5",
            "  Start-Sleep -Seconds 420; echo waited",
            "TIMEOUT /t 30",
            "timeout.exe /t 3",
        ] {
            let task = tasks.register("s", "call", command, &owner, false).unwrap();
            assert!(!tasks.background("s", &task.id));
            assert!(!task.state.lock().unwrap().background);
            assert!(tasks.stop("s", &task.id));
        }
        let build = tasks
            .register("s", "build", "cargo build", &owner, false)
            .unwrap();
        assert!(tasks.background("s", &build.id));
        assert!(build.state.lock().unwrap().background);
    }

    #[tokio::test]
    async fn timeout_detaches_only_the_original_worker_and_does_not_cancel_siblings() {
        let tasks = ShellTasks::default();
        let owner = Arc::new(AtomicBool::new(false));
        let row = tasks.register("s", "call", "build", &owner, false).unwrap();
        let sibling = tasks.register("s", "other", "test", &owner, false).unwrap();
        assert!(tasks.snapshot("s", true).is_empty());
        let worker = row.clone();
        let job = tokio::spawn(async move {
            while !worker.stop.load(Ordering::Acquire) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            let result = Err("cancelled".into());
            worker.finish(&result);
            result
        });
        let res = wait_foreground(row.clone(), job, Some(Duration::from_millis(5)))
            .await
            .unwrap();
        assert_eq!(res["task_id"], row.id);
        assert_eq!(tasks.snapshot("s", true).len(), 1);
        assert!(!tasks.stop("another", &row.id));
        tasks.cancel_foreground(&owner);
        assert!(sibling.stop.load(Ordering::Acquire));
        assert!(!row.stop.load(Ordering::Acquire));
        tasks.manage("s", "task_stop", &res).unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while !tasks.snapshot("s", true).is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(
            tasks.manage("s", "inspect", &res).unwrap()["status"],
            "stopped"
        );
        assert!(!can_detach("sleep 4"));
        assert!(!can_detach("Start-Sleep 20"));
        assert!(can_detach("cargo build"));
    }
}
