use super::{lock, now, Application, Event, Status};
use std::{
    collections::HashMap,
    io::{Error, Result},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::{
    sync::oneshot,
    task::{Id, JoinError, JoinSet},
};

pub enum ScheduledEvent {
    Started {
        task_id: String,
        run_id: String,
    },
    Agent {
        directory: String,
        session_id: String,
        task_id: String,
        run_id: String,
        event: Box<Event>,
    },
    Finished {
        task_id: String,
        run_id: String,
        session_id: Option<String>,
        status: Status,
        result: Result<String>,
    },
}

struct Pending {
    task_id: String,
    run_id: String,
    cancelled: Arc<AtomicBool>,
}

type Completion = std::result::Result<(Id, Result<String>), JoinError>;

impl Application {
    pub async fn drive(
        self: Arc<Self>,
        mut shutdown: oneshot::Receiver<()>,
        emit: impl Fn(ScheduledEvent) + Sync + Send + 'static,
    ) -> Result<()> {
        let emit = Arc::new(emit);
        let mut workers = JoinSet::new();
        let mut pending = HashMap::new();
        let mut outcome = loop {
            tokio::select! {
                biased;
                _ = &mut shutdown => break Ok(()),
                Some(done) = workers.join_next_with_id(), if !workers.is_empty() => {
                    if let Err(error) = self.report(done, &mut pending, &*emit) {
                        break Err(error);
                    }
                }
                next = self.next_dispatch() => {
                    let dispatch = match next {
                        Ok(dispatch) => dispatch,
                        Err(error) => break Err(error),
                    };
                    let app = self.clone();
                    let callback = emit.clone();
                    let task_id = dispatch.task.id.clone();
                    let run_id = dispatch.run.id.clone();
                    let run = Pending {
                        task_id: task_id.clone(),
                        run_id: run_id.clone(),
                        cancelled: dispatch.cancelled.clone(),
                    };
                    callback(ScheduledEvent::Started {
                        task_id: task_id.clone(),
                        run_id: run_id.clone(),
                    });
                    let handle = workers.spawn(async move {
                        let directory = dispatch.task.project.to_string_lossy().into_owned();
                        app.dispatch_session(dispatch, |session_id,event| {
                            callback(ScheduledEvent::Agent {
                                directory: directory.clone(),
                                session_id: session_id.into(),
                                task_id: task_id.clone(),
                                run_id: run_id.clone(),
                                event: Box::new(event),
                            })
                        }).await
                    });
                    pending.insert(handle.id(), run);
                }
            }
        };
        // Shutdown must still reach in-flight requests if persistence fails.
        for run in pending.values() {
            run.cancelled.store(true, Ordering::Release);
        }
        if let Ok(active) = self.active.lock() {
            for run in active.values() {
                if run
                    .cancellation
                    .as_ref()
                    .is_some_and(|c| c.load(Ordering::Acquire))
                {
                    run.control.stop();
                }
            }
        }
        while let Some(done) = workers.join_next_with_id().await {
            let result = self.report(done, &mut pending, &*emit);
            if outcome.is_ok() {
                outcome = result;
            }
        }
        outcome
    }

    fn report(
        &self,
        done: Completion,
        pending: &mut HashMap<Id, Pending>,
        emit: &impl Fn(ScheduledEvent),
    ) -> Result<()> {
        let (id, result) = match done {
            Ok(done) => done,
            Err(error) => (
                error.id(),
                Err(Error::other("scheduled worker terminated unexpectedly")),
            ),
        };
        let Pending {
            task_id, run_id, ..
        } = pending
            .remove(&id)
            .ok_or_else(|| Error::other("unknown scheduled worker"))?;
        let mut scheduler = lock(&self.scheduler)?;
        let run = scheduler
            .runs()
            .iter()
            .rev()
            .find(|run| run.id == run_id && run.task_id == task_id)
            .ok_or_else(|| Error::other("scheduled run missing"))?;
        let session_id = run.session_id.clone();
        let mut status = run.status;
        if matches!(status, Status::Running | Status::Stopping) {
            status = if status == Status::Stopping {
                Status::Stopped
            } else {
                Status::Failed
            };
            scheduler.finish(&task_id, &run_id, status, now())?;
        }
        drop(scheduler);
        emit(ScheduledEvent::Finished {
            task_id,
            run_id,
            session_id,
            status,
            result,
        });
        Ok(())
    }
}
