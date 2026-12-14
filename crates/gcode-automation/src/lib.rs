mod cron;
mod zone;

use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Result},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use zone::Zone;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Schedule {
    Once(i64),
    Interval(u64),
    Cron(String),
    Calendar {
        times: Vec<String>,
        weekdays: Vec<u8>,
    },
    #[serde(untagged)]
    Invalid(serde_json::Value),
}

impl Schedule {
    fn missing() -> Self {
        Self::Invalid(serde_json::Value::Null)
    }

    pub fn once_local(date: &str, time: &str, timezone: &str) -> Result<Self> {
        let wall =
            chrono::NaiveDateTime::parse_from_str(&format!("{date} {time}"), "%Y-%m-%d %H:%M")
                .map_err(|_| invalid("invalid local date"))?;
        Ok(Self::Once(
            Zone::open(timezone)?.resolve(wall.and_utc().timestamp())?,
        ))
    }
    pub fn next_after(&self, now: i64, timezone: &str) -> Result<Option<i64>> {
        let mut zone = Zone::open(timezone)?;
        match self {
            Self::Once(at) => Ok((*at > now).then_some(*at)),
            Self::Interval(seconds) if (60..=366 * 86400).contains(seconds) => now
                .checked_add(*seconds as i64)
                .map(Some)
                .ok_or_else(|| invalid("interval overflow")),
            Self::Interval(_) => Err(invalid("interval must be between 60 seconds and 366 days")),
            Self::Cron(expr) => cron::next(expr, &mut zone, now).map(Some),
            Self::Calendar { times, weekdays } => {
                use chrono::Timelike;
                if times.is_empty()
                    || times.len() > 1440
                    || weekdays.is_empty()
                    || weekdays.iter().any(|d| *d > 6)
                {
                    return Err(invalid("invalid calendar"));
                }
                let days = weekdays
                    .iter()
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let mut next = i64::MAX;
                for time in times {
                    let t = chrono::NaiveTime::parse_from_str(time, "%H:%M")
                        .map_err(|_| invalid("invalid local time"))?;
                    next = next.min(cron::next(
                        &format!("{} {} * * {days}", t.minute(), t.hour()),
                        &mut zone,
                        now,
                    )?);
                }
                Ok(Some(next))
            }
            Self::Invalid(_) => Err(invalid("unrecognized schedule")),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SessionPolicy {
    New,
    Continue(String),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub name: String,
    pub project: PathBuf,
    pub model: String,
    pub effort: Option<String>,
    pub prompt: String,
    #[serde(default)]
    pub timezone: String,
    #[serde(default = "Schedule::missing")]
    pub schedule: Schedule,
    pub session: SessionPolicy,
    pub enabled: bool,
}

impl Task {
    fn validate(&self, now: i64) -> Result<Option<i64>> {
        if [&self.id, &self.name, &self.model, &self.prompt]
            .iter()
            .any(|s| s.trim().is_empty())
            || !self.project.is_absolute()
            || matches!(&self.session,SessionPolicy::Continue(id) if id.trim().is_empty())
        {
            return Err(invalid("missing task field or invalid project path"));
        }
        let next = self.schedule.next_after(now, &self.timezone)?;
        Ok(next.filter(|_| self.enabled))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    #[serde(default)]
    pub presentation: serde_json::Value,
    pub task: Task,
    pub next_at: Option<i64>,
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    invalid_definition: Option<serde_json::Value>,
}

impl Job {
    fn restore(id: &str, raw: serde_json::Value) -> Self {
        if let Ok(job) = Self::deserialize(&raw) {
            return job;
        }
        let task = &raw["task"];
        let text = |key: &str| task[key].as_str().unwrap_or_default().to_owned();
        Self {
            task: Task {
                id: id.into(),
                name: task["name"].as_str().unwrap_or(id).into(),
                project: text("project").into(),
                model: text("model"),
                effort: None,
                prompt: text("prompt"),
                timezone: text("timezone"),
                schedule: Schedule::missing(),
                session: SessionPolicy::New,
                enabled: false,
            },
            presentation: raw["presentation"].clone(),
            next_at: None,
            error: Some("invalid persisted task definition".into()),
            invalid_definition: Some(raw),
        }
    }
    fn reschedule(&mut self, now: i64) {
        self.rearm(self.task.validate(now));
    }

    fn rearm(&mut self, next: Result<Option<i64>>) {
        self.next_at = None;
        self.error = None;
        match next {
            Ok(Some(next)) => self.next_at = Some(next),
            Ok(None) => self.task.enabled = false,
            Err(e) => {
                self.task.enabled = false;
                self.error = Some(e.to_string());
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Running,
    Stopping,
    Completed,
    Failed,
    Stopped,
    Interrupted,
}

impl Status {
    fn active(self) -> bool {
        matches!(self, Self::Running | Self::Stopping)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    #[serde(default)]
    pub adhoc: bool,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub manual: bool,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub directory: Option<PathBuf>,
    #[serde(default)]
    pub name: Option<String>,
    pub id: String,
    pub task_id: String,
    pub session_id: Option<String>,
    pub status: Status,
    pub started_at: i64,
    pub finished_at: Option<i64>,
}

pub struct Dispatch {
    pub task: Task,
    pub run: Run,
    pub presentation: serde_json::Value,
    pub cancelled: Arc<AtomicBool>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    #[serde(deserialize_with = "restore_jobs")]
    jobs: BTreeMap<String, Job>,
    runs: Vec<Run>,
}

fn restore_jobs<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<BTreeMap<String, Job>, D::Error> {
    let raw = BTreeMap::<String, serde_json::Value>::deserialize(input)?;
    Ok(raw
        .into_iter()
        .map(|(id, definition)| {
            let job = Job::restore(&id, definition);
            (id, job)
        })
        .collect())
}

pub struct Scheduler {
    ready: std::collections::VecDeque<Dispatch>,
    _lock: File,
    path: PathBuf,
    state: State,
    cancellations: BTreeMap<String, Arc<AtomicBool>>,
}

impl Scheduler {
    pub fn open(directory: &Path, now: i64) -> Result<Self> {
        fs::create_dir_all(directory)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(directory.join("automation.lock"))?;
        lock.try_lock()?;
        let path = directory.join("automation.json");
        let mut state: State = match File::open(&path) {
            Ok(file) => serde_json::from_reader(io::BufReader::new(file))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => State::default(),
            Err(error) => return Err(error),
        };
        for run in &mut state.runs {
            if run.status.active() {
                run.status = Status::Interrupted;
                run.finished_at = Some(now);
            }
        }
        for (id, job) in &mut state.jobs {
            if id != &job.task.id {
                job.task.enabled = false;
                job.next_at = None;
                job.error = Some("task identifier mismatch".into());
                continue;
            }
            if !job.task.enabled {
                job.next_at = None;
                continue;
            }
            let saved = job.next_at;
            job.reschedule(now);
            if job.task.enabled && saved.is_some_and(|t| t > now) {
                job.next_at = saved;
            }
        }
        let mut scheduler = Self {
            ready: Default::default(),
            _lock: lock,
            path,
            state: State::default(),
            cancellations: BTreeMap::new(),
        };
        scheduler.commit(state)?;
        Ok(scheduler)
    }

    fn commit(&mut self, state: State) -> Result<()> {
        let tmp = self.path.with_extension("json.new");
        let bytes = serde_json::to_vec(&state)?;
        let mut options = File::options();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        if tmp.try_exists()? {
            fs::remove_file(&tmp)?;
        }
        let mut file = options.open(&tmp)?;
        io::Write::write_all(&mut file, &bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(tmp, &self.path)?;
        self.state = state;
        Ok(())
    }

    pub fn jobs(&self) -> &BTreeMap<String, Job> {
        &self.state.jobs
    }
    pub fn runs(&self) -> &[Run] {
        &self.state.runs
    }
    pub fn next_wake(&self) -> Option<i64> {
        self.state.jobs.values().filter_map(|j| j.next_at).min()
    }

    pub fn save(&mut self, task: Task, now: i64) -> Result<()> {
        let presentation = self
            .jobs()
            .get(&task.id)
            .map(|j| j.presentation.clone())
            .unwrap_or_default();
        self.save_presented(task, now, presentation)
    }
    pub fn save_presented(
        &mut self,
        task: Task,
        now: i64,
        presentation: serde_json::Value,
    ) -> Result<()> {
        let mut next_at = task.validate(now)?;
        if task.enabled && next_at.is_none() {
            return Err(invalid("scheduled time must be in the future"));
        }
        let cancellation = self.cancellations.get(&task.id).cloned();
        if cancellation.is_some() && task.enabled {
            return Err(invalid("task already running"));
        }
        let mut state = self.state.clone();
        if cancellation.is_some() {
            let run = state
                .runs
                .iter_mut()
                .rev()
                .find(|r| r.task_id == task.id && r.status.active())
                .ok_or_else(|| invalid("task run missing"))?;
            run.status = Status::Stopping;
        }
        if task.enabled && matches!(task.schedule, Schedule::Interval(_)) {
            if let Some(previous) = state
                .jobs
                .get(&task.id)
                .filter(|j| j.task.enabled && j.task.schedule == task.schedule)
            {
                next_at = previous.next_at.or(next_at);
            }
        }
        state.jobs.insert(
            task.id.clone(),
            Job {
                presentation,
                task,
                next_at,
                error: None,
                invalid_definition: None,
            },
        );
        self.commit(state)?;
        if let Some(cancelled) = cancellation {
            cancelled.store(true, Ordering::Release);
        }
        Ok(())
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool, now: i64) -> Result<()> {
        let mut task = self.job(id)?.task.clone();
        if task.enabled == enabled && (enabled || !self.cancellations.contains_key(id)) {
            return Ok(());
        }
        task.enabled = enabled;
        self.save(task, now)
    }

    pub fn remove(&mut self, id: &str) -> Result<()> {
        self.job(id)?;
        if self.cancellations.contains_key(id) {
            return Err(invalid("stop task before removal"));
        }
        let mut state = self.state.clone();
        state.jobs.remove(id);
        self.commit(state)
    }

    fn job(&self, id: &str) -> Result<&Job> {
        self.state
            .jobs
            .get(id)
            .ok_or_else(|| invalid("task not found"))
    }

    pub fn claim_due(&mut self, now: i64) -> Result<Option<Dispatch>> {
        if let Some(job) = self.ready.pop_front() {
            return Ok(Some(job));
        }
        loop {
            let Some((due, id)) = self
                .state
                .jobs
                .iter()
                .filter_map(|(id, job)| job.next_at.filter(|t| *t <= now).map(|time| (time, id)))
                .min()
            else {
                return Ok(None);
            };
            let job = &self.state.jobs[id];
            let next = match job
                .task
                .validate(now)
                .and_then(|next| self.repeated_slot(&job.task, due).map(|skip| (skip, next)))
            {
                Ok((false, _)) => return self.start(job.clone(), now, false, false).map(Some),
                Ok((true, next)) => Ok(next),
                Err(error) => Err(error),
            };
            let mut state = self.state.clone();
            state.jobs.get_mut(id).unwrap().rearm(next);
            self.commit(state)?;
        }
    }

    fn repeated_slot(&self, task: &Task, due: i64) -> Result<bool> {
        if !matches!(task.schedule, Schedule::Cron(_) | Schedule::Calendar { .. }) {
            return Ok(false);
        }
        let mut zone = Zone::open(&task.timezone)?;
        let local = due
            .checked_add(zone.offset(due)?)
            .ok_or_else(|| invalid("invalid clock"))?;
        Ok(zone.resolve(local)? < due)
    }

    pub fn run_now(&mut self, id: &str, now: i64) -> Result<Dispatch> {
        self.start(self.job(id)?.clone(), now, true, false)
    }
    pub fn enqueue(&mut self, id: &str, now: i64) -> Result<()> {
        let dispatch = self.run_now(id, now)?;
        self.ready.push_back(dispatch);
        Ok(())
    }
    pub fn enqueue_adhoc(
        &mut self,
        mut task: Task,
        now: i64,
        presentation: serde_json::Value,
    ) -> Result<()> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|e| io::Error::other(e.to_string()))?;
        task.id = format!("adhoc_{:032x}", u128::from_be_bytes(random));
        let dispatch = self.start(
            Job {
                task,
                presentation,
                next_at: None,
                error: None,
                invalid_definition: None,
            },
            now,
            true,
            true,
        )?;
        self.ready.push_back(dispatch);
        Ok(())
    }
    fn start(&mut self, job: Job, now: i64, manual: bool, adhoc: bool) -> Result<Dispatch> {
        let task = job.task;
        let id = &task.id;
        if self.cancellations.contains_key(id) {
            return Err(invalid("task already running"));
        }
        if manual {
            task.validate(now)?;
        }
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
        let run = Run {
            manual,
            adhoc,
            source: job.presentation["execution"]["source"]
                .as_str()
                .map(String::from),
            project_id: job.presentation["projectId"].as_str().map(String::from),
            name: Some(task.name.clone()),
            directory: Some(task.project.clone()),
            id: format!("{:032x}", u128::from_be_bytes(bytes)),
            task_id: id.to_owned(),
            session_id: match &task.session {
                SessionPolicy::Continue(id) => Some(id.clone()),
                SessionPolicy::New => None,
            },
            status: Status::Running,
            started_at: now,
            finished_at: None,
        };
        let mut state = self.state.clone();
        if let Some(job) = state.jobs.get_mut(id) {
            job.next_at = None;
            if matches!(job.task.schedule, Schedule::Once(_)) {
                job.task.enabled = false;
            }
        }
        state.runs.push(run.clone());
        self.commit(state)?;
        let cancelled = Arc::new(AtomicBool::new(false));
        self.cancellations.insert(id.to_owned(), cancelled.clone());
        Ok(Dispatch {
            task,
            run,
            presentation: job.presentation,
            cancelled,
        })
    }

    fn active_run(&self, id: &str, run_id: &str) -> Result<usize> {
        self.state
            .runs
            .iter()
            .rposition(|r| r.task_id == id && r.id == run_id && r.status.active())
            .ok_or_else(|| invalid("run is not active for this task"))
    }

    pub fn bind_session(&mut self, id: &str, run_id: &str, session_id: &str) -> Result<()> {
        let i = self.active_run(id, run_id)?;
        if session_id.trim().is_empty()
            || self.state.runs[i]
                .session_id
                .as_ref()
                .is_some_and(|s| s != session_id)
        {
            return Err(invalid("invalid session binding"));
        }
        let mut state = self.state.clone();
        state.runs[i].session_id = Some(session_id.to_owned());
        self.commit(state)
    }

    pub fn stop(&mut self, id: &str, run_id: &str) -> Result<()> {
        let i = self.active_run(id, run_id)?;
        let mut state = self.state.clone();
        state.runs[i].status = Status::Stopping;
        self.commit(state)?;
        self.cancellations[id].store(true, Ordering::Release);
        Ok(())
    }

    pub fn finish(&mut self, id: &str, run_id: &str, status: Status, now: i64) -> Result<()> {
        let i = self.active_run(id, run_id)?;
        if status.active() {
            return Err(invalid("finish requires a terminal status"));
        }
        let mut state = self.state.clone();
        let run = &mut state.runs[i];
        run.status = if run.status == Status::Stopping {
            Status::Stopped
        } else {
            status
        };
        run.finished_at = Some(now);
        if let Some(job) = state.jobs.get_mut(id) {
            job.reschedule(now.max(run.started_at));
        }
        self.commit(state)?;
        self.cancellations.remove(id);
        Ok(())
    }
}

impl Drop for Scheduler {
    fn drop(&mut self) {
        for flag in self.cancellations.values() {
            flag.store(true, Ordering::Release);
        }
    }
}
