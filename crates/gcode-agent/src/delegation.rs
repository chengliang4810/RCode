use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroUsize,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub const DEFAULT_CONCURRENCY: usize = 9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Execute,
    Plan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub model: String,
    pub effort: Option<String>,
    pub mode: Mode,
    pub directory: PathBuf,
}

pub struct Task {
    pub id: String,
    pub prompt: String,
    pub directory: Option<PathBuf>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub struct Child {
    pub id: String,
    pub prompt: String,
    pub profile: Profile,
    pub cancelled: Arc<AtomicBool>,
}

impl Profile {
    pub fn allows(&self, tool: &str, child: bool) -> bool {
        match tool {
            "subagent" => !child,
            "read" | "ls" | "grep" | "find" | "bash" | "todo" => true,
            _ => self.mode == Mode::Execute,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Queued,
    Running,
    Cancelling,
    Stopped,
    Completed,
    Failed,
}

pub struct Pool {
    limit: NonZeroUsize,
    queue: VecDeque<Child>,
    active: BTreeMap<String, Arc<AtomicBool>>,
    states: BTreeMap<String, State>,
    stopped: bool,
}

impl Pool {
    pub fn new(limit: NonZeroUsize) -> Self {
        Self {
            limit,
            queue: VecDeque::new(),
            active: BTreeMap::new(),
            states: BTreeMap::new(),
            stopped: false,
        }
    }

    pub fn state(&self, id: &str) -> Option<&State> {
        self.states.get(id)
    }

    pub fn enqueue(&mut self, parent: &Profile, task: Task) -> Result<(), &'static str> {
        if self.stopped {
            return Err("parent stopped");
        }
        if task.id.trim().is_empty() || task.prompt.trim().is_empty() {
            return Err("missing task id or prompt");
        }
        if self.states.contains_key(&task.id) {
            return Err("duplicate task");
        }
        self.states.insert(task.id.clone(), State::Queued);
        self.queue.push_back(Child {
            id: task.id,
            prompt: task.prompt,
            profile: Profile {
                model: task.model.unwrap_or_else(|| parent.model.clone()),
                effort: task.effort.or_else(|| parent.effort.clone()),
                directory: task.directory.unwrap_or_else(|| parent.directory.clone()),
                mode: parent.mode,
            },
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        Ok(())
    }

    pub fn start_next(&mut self) -> Option<Child> {
        if self.stopped || self.active.len() >= self.limit.get() {
            return None;
        }
        let child = self.queue.pop_front()?;
        self.active
            .insert(child.id.clone(), child.cancelled.clone());
        self.states.insert(child.id.clone(), State::Running);
        Some(child)
    }

    pub fn stop(&mut self, id: &str) {
        if let Some(token) = self.active.get(id) {
            token.store(true, Ordering::Release);
            self.states.insert(id.to_owned(), State::Cancelling);
        } else if let Some(index) = self.queue.iter().position(|c| c.id == id) {
            self.queue.remove(index);
            self.states.insert(id.to_owned(), State::Stopped);
        }
    }

    pub fn stop_all(&mut self) {
        self.stopped = true;
        for child in self.queue.drain(..) {
            self.states.insert(child.id, State::Stopped);
        }
        for (id, token) in &self.active {
            token.store(true, Ordering::Release);
            self.states.insert(id.clone(), State::Cancelling);
        }
    }

    pub fn finish(&mut self, id: &str, success: bool) -> Result<(), &'static str> {
        let token = self.active.remove(id).ok_or("task not running")?;
        let state = if token.load(Ordering::Acquire) {
            State::Stopped
        } else if success {
            State::Completed
        } else {
            State::Failed
        };
        self.states.insert(id.to_owned(), state);
        Ok(())
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.stop_all()
    }
}
