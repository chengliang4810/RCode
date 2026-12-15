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
    owner: Weak<AtomicBool>,
    started: Instant,
    stop: AtomicBool,
    detached: Notify,
    state: Mutex<State>,
}
#[derive(Default)]
struct State {
    background: bool,
    tail: Vec<u8>,
    finished: Option<(&'static str, u64)>,
}
impl Task {
    fn detach(&self) -> bool {
        let mut s = self.state.lock().unwrap();
        if s.finished.is_some() || self.stop.load(Ordering::Acquire) {
            return false;
        }
        s.background = true;
        self.detached.notify_one();
        true
    }
    fn cancel(&self, foreground_only: bool) -> bool {
        let s = self.state.lock().unwrap();
        if s.finished.is_some() || (foreground_only && s.background) {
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
        if output {
            v["output"] = json!(String::from_utf8_lossy(&s.tail));
        }
        v
    }
    fn finish(&self, result: &Result<Value, String>) {
        let mut s = self.state.lock().unwrap();
        let status = match result {
            Err(_) if self.stop.load(Ordering::Acquire) => "stopped",
            Err(_) => "failed",
            Ok(_) => "completed",
        };
        let text = match result {
            Ok(v) => v["text"].as_str().unwrap_or_default(),
            Err(e) => e,
        };
        let bytes = text.as_bytes();
        s.tail = bytes[bytes.len().saturating_sub(OUTPUT_LIMIT)..].to_vec();
        s.finished = Some((status, self.started.elapsed().as_secs()));
    }
}

#[derive(Default)]
struct Registry {
    rows: Mutex<VecDeque<Arc<Task>>>,
}
impl Drop for Registry {
    fn drop(&mut self) {
        for task in self.rows.get_mut().unwrap_or_else(|e| e.into_inner()) {
            task.stop.store(true, Ordering::Release);
        }
    }
}
#[derive(Clone, Default)]
pub struct ShellTasks(Arc<Registry>);
impl ShellTasks {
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
        self.0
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
            .collect()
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
        format!("\nBackground shell tasks (task_id: status). Use task_output to retrieve results if needed. Do not start duplicates.\n{}",lines.join("\n"))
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
        let mut done = 0;
        rows.retain(|r| {
            let state = r.state.lock().unwrap();
            if state.finished.is_none() {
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
        let task = Arc::new(Task {
            id: gcode_sessions::new_run_id().map_err(|e| e.to_string())?,
            session: session.into(),
            call: call.into(),
            command: text.chars().take(4096).collect(),
            owner: Arc::downgrade(owner),
            started: Instant::now(),
            stop: AtomicBool::new(false),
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
        run: impl FnOnce(Value, &AtomicBool, &mut dyn FnMut(&[u8])) -> Result<Value, String>
            + Send
            + 'static,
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
        let auto = auto_allowed(text);
        let task = self.register(session, call, text, owner, explicit)?;
        let worker = task.clone();
        let job = tokio::task::spawn_blocking(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(args, &worker.stop, &mut |bytes| {
                    let mut s = worker.state.lock().unwrap();
                    s.tail.extend_from_slice(bytes);
                    let excess = s.tail.len().saturating_sub(OUTPUT_LIMIT);
                    s.tail.drain(..excess);
                    let foreground = !s.background;
                    drop(s);
                    if foreground {
                        output(bytes)
                    }
                })
            }))
            .unwrap_or_else(|_| Err("Shell worker failed".into()));
            worker.finish(&result);
            result
        });
        if !explicit {
            return wait_foreground(task, job, auto.then_some(FOREGROUND_LIMIT)).await;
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
    json!({"task_id":task.id,"status":"background","message":"Command moved to background. Continue other work. Use task_output for results or task_stop to cancel."})
}

fn auto_allowed(command: &str) -> bool {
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
    let Some(bash) = tools.iter_mut().find(|t| t.name == "bash") else {
        return;
    };
    bash.parameters["properties"]["run_in_background"] = json!({"type":"boolean","description":"Return a task_id immediately and continue working. Use for servers or long commands whose result is not immediately needed. Do not append &."});
    bash.description.push_str(" Most commands continue in the background after 120 seconds. An explicit timeout remains a hard limit. A background result does not mean success.");
    for (name,desc) in [("task_output","Read status and latest output of this session's background shell task. Returns immediately."),("task_stop","Stop one background shell task in this session.") ]{
        tools.push(Tool{name:name.into(),description:desc.into(),parameters:json!({"type":"object","properties":{"task_id":{"type":"string"}},"required":["task_id"],"additionalProperties":false})});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            tasks.manage("s", "task_output", &res).unwrap()["status"],
            "stopped"
        );
        assert!(!auto_allowed("sleep 4"));
        assert!(!auto_allowed("Start-Sleep 20"));
        assert!(auto_allowed("cargo build"));
    }
}
