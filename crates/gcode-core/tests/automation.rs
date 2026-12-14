mod common;
use common::{receive, respond, Project};
use gcode_agent::Delivery;
use gcode_ai::Message;
use gcode_automation::{Schedule, SessionPolicy, Status, Task};
use gcode_core::{driver::ScheduledEvent, Application, Submission};
use gcode_sessions::history::history;
use serde_json::json;
use std::{
    fs, io,
    net::{TcpListener, TcpStream},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::oneshot, time::timeout};
impl Project {
    fn task(&self, session: SessionPolicy) -> Task {
        Task {
            id: "job".into(),
            name: "scheduled check".into(),
            project: self.0.clone(),
            model: "connection/vendor/model".into(),
            effort: None,
            prompt: "检查项目".into(),
            timezone: "UTC".into(),
            schedule: Schedule::Interval(60),
            session,
            enabled: true,
        }
    }
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[tokio::test]
async fn missing_connection_fails_once_and_rearms_from_completion() -> io::Result<()> {
    let (dir, app, _listener) = Project::open()?;
    let mut task = dir.task(SessionPolicy::New);
    task.model = "missing/vendor/model".into();
    let dispatch = app.schedule(|s| {
        s.save(task, now() - 120)?;
        s.claim_due(now())?
            .ok_or_else(|| io::Error::other("expected scheduled run"))
    })?;
    let id = dispatch.run.id.clone();
    assert!(
        timeout(Duration::from_secs(5), app.dispatch(dispatch, |_| {}))
            .await?
            .is_err()
    );
    drop(app);
    let reopened = Application::open(&dir.0)?;
    reopened.schedule(|s| {
        assert_eq!(s.runs().len(), 1);
        let run = &s.runs()[0];
        assert_eq!(run.id, id);
        assert_eq!(run.status, Status::Failed);
        let finished = run.finished_at.unwrap();
        assert_eq!(s.next_wake(), Some(finished + 60));
        assert!(s.claim_due(finished + 59)?.is_none());
        assert_ne!(s.claim_due(finished + 60)?.unwrap().run.id, id);
        Ok(())
    })
}

#[tokio::test]
async fn timer_dispatch_uses_tools_and_reopens_the_same_session_without_replay() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let worker = tokio::task::spawn_blocking(move || -> io::Result<()> {
        let (stream, req) = receive(&listener)?;
        let last = req["messages"].as_array().unwrap().last().unwrap();
        assert!(last["content"].to_string().contains("检查项目"));
        let args = json!({"path":"任务.txt","content":"写入成功"});
        respond(
            stream,
            json!({"tool_calls":[{"index":0,"id":"write-task","type":"function","function":{"name":"write","arguments":args.to_string()}}]}),
        )?;
        let (stream, req) = receive(&listener)?;
        assert_eq!(
            req["messages"].as_array().unwrap().last().unwrap()["tool_call_id"],
            "write-task"
        );
        respond(stream, json!({"content":"finished"}))?;
        let (stream, req) = receive(&listener)?;
        let messages = req["messages"].as_array().unwrap();
        assert!(messages.iter().any(|msg| msg["content"] == "finished"));
        assert_eq!(
            messages.iter().filter(|msg| msg["role"] == "tool").count(),
            1
        );
        respond(stream, json!({"content":"continued"}))
    });
    let mut task = dir.task(SessionPolicy::New);
    task.schedule = Schedule::Once(now() - 1);
    app.schedule(|scheduler| scheduler.save(task, now() - 60))?;
    let dispatch = timeout(Duration::from_secs(3), app.next_dispatch()).await??;
    let id = dispatch.run.id.clone();
    assert_eq!(
        timeout(Duration::from_secs(8), app.dispatch(dispatch, |_| {})).await??,
        "finished"
    );
    let session_id = app.schedule(|s| {
        assert!(!s.jobs()["job"].task.enabled);
        let run = &s.runs()[0];
        assert_eq!(run.id, id);
        assert_eq!(run.status, Status::Completed);
        Ok(run.session_id.clone().unwrap())
    })?;
    assert_eq!(fs::read_to_string(dir.0.join("任务.txt"))?, "写入成功");
    assert!(app.running(&session_id)?.is_none());
    drop(app);
    let app = Application::open(&dir.0)?;
    assert_eq!(history(&app.sessions.resume(&session_id)?)?.len(), 4);
    fs::write(dir.0.join("任务.txt"), "之后的用户编辑")?;
    let dispatch = app.schedule(|s| {
        assert!(s.claim_due(now())?.is_none());
        s.save(dir.task(SessionPolicy::Continue(session_id.clone())), now())?;
        s.run_now("job", now())
    })?;
    assert!(app.stop_task("job", &id).is_err());
    assert_eq!(
        timeout(Duration::from_secs(8), app.dispatch(dispatch, |_| {})).await??,
        "continued"
    );
    worker.await??;
    assert_eq!(history(&app.sessions.resume(&session_id)?)?.len(), 6);
    assert_eq!(
        fs::read_to_string(dir.0.join("任务.txt"))?,
        "之后的用户编辑"
    );
    let interrupted = app.schedule(|s| s.run_now("job", now()))?;
    drop(app);
    let reopened = Application::open(&dir.0)?;
    reopened.schedule(|s| {
        let run = s.runs().last().unwrap();
        assert_eq!(run.id, interrupted.run.id);
        assert_eq!(run.status, Status::Interrupted);
        assert!(s.claim_due(now())?.is_none());
        Ok(())
    })?;
    Ok(())
}

fn hold_request(listener: TcpListener) -> oneshot::Receiver<TcpStream> {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let (socket, _) = receive(&listener).unwrap();
        let _ = tx.send(socket);
    });
    rx
}

#[tokio::test]
async fn idle_driver_wakes_for_edits_and_drains_concurrent_requests_before_exit() -> io::Result<()>
{
    let (dir, app, listener) = Project::open()?;
    let app = std::sync::Arc::new(app);
    let (shutdown, exit) = oneshot::channel();
    let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
    let driver = tokio::spawn(
        app.clone()
            .drive(exit, move |event| events.send(event).unwrap()),
    );
    tokio::task::yield_now().await;
    let accepted = tokio::task::spawn_blocking(move || -> io::Result<_> {
        let (a, _) = receive(&listener)?;
        let (b, _) = receive(&listener)?;
        Ok((a, b))
    });
    let start = now();
    app.schedule(|scheduler| {
        for id in ["one", "two", "invalid"] {
            let mut task = dir.task(SessionPolicy::New);
            task.id = id.into();
            if id == "invalid" {
                task.model = "missing-connection".into();
            }
            task.schedule = Schedule::Once(start - 1);
            scheduler.save(task, start - 10)?;
        }
        Ok(())
    })?;
    let (_a, _b) = timeout(Duration::from_secs(6), accepted).await???;
    let mut started = std::collections::BTreeMap::new();
    let mut finished = std::collections::BTreeMap::new();
    let mut shutdown = Some(shutdown);
    timeout(Duration::from_secs(6), async {
        while let Some(event) = received.recv().await {
            match event {
                ScheduledEvent::Started { task_id, run_id } => {
                    assert!(started.insert(task_id, run_id).is_none());
                }
                ScheduledEvent::Finished {
                    task_id,
                    run_id,
                    session_id,
                    status,
                    result,
                } => {
                    assert_eq!(started[&task_id], run_id);
                    if task_id == "invalid" {
                        assert_eq!(status, Status::Failed);
                        assert!(result.is_err());
                        shutdown.take().unwrap().send(()).unwrap();
                    } else {
                        assert_eq!(status, Status::Stopped);
                        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
                        let id = session_id.unwrap();
                        assert!(app.running(&id).unwrap().is_none());
                        assert_eq!(
                            history(&app.sessions.resume(&id).unwrap()).unwrap().len(),
                            1
                        );
                    }
                    assert!(finished.insert(task_id, status).is_none());
                }
                ScheduledEvent::Agent {
                    task_id, run_id, ..
                } => assert_eq!(started[&task_id], run_id),
            }
        }
    })
    .await?;
    driver.await??;
    assert_eq!(started.len(), 3);
    assert_eq!(finished.len(), 3);
    drop(app);
    let reopened = Application::open(&dir.0)?;
    reopened.schedule(|s| {
        assert_eq!(s.runs().len(), 3);
        for run in s.runs() {
            assert_eq!(finished[&run.task_id], run.status);
            assert!(run.finished_at.is_some());
        }
        assert!(s.claim_due(now())?.is_none());
        Ok(())
    })?;
    Ok(())
}

#[tokio::test]
async fn driver_reports_success_then_stops_on_closed_shutdown_sender() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let app = std::sync::Arc::new(app);
    let (shutdown, exit) = oneshot::channel();
    let (events, mut received) = tokio::sync::mpsc::unbounded_channel();
    let mut task = dir.task(SessionPolicy::New);
    let start = now();
    task.schedule = Schedule::Once(start - 1);
    app.schedule(|s| s.save(task, start - 60))?;
    let driver = tokio::spawn(
        app.clone()
            .drive(exit, move |event| events.send(event).unwrap()),
    );
    let stream = timeout(Duration::from_secs(4), hold_request(listener))
        .await?
        .unwrap();
    respond(stream, json!({"content":"task complete"}))?;
    let session = timeout(Duration::from_secs(4), async {
        loop {
            if let ScheduledEvent::Finished {
                status,
                result,
                session_id,
                ..
            } = received.recv().await.unwrap()
            {
                assert_eq!(status, Status::Completed);
                assert_eq!(result.unwrap(), "task complete");
                break session_id.unwrap();
            }
        }
    })
    .await?;
    drop(shutdown);
    timeout(Duration::from_secs(4), driver).await???;
    assert_eq!(history(&app.sessions.resume(&session)?)?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn stopping_or_pausing_an_active_request_interrupts_the_network_and_releases_the_session(
) -> io::Result<()> {
    for pause in [false, true] {
        let (dir, app, listener) = Project::open()?;
        let dispatch = app.schedule(|s| {
            s.save(dir.task(SessionPolicy::New), now())?;
            s.run_now("job", now())
        })?;
        let run_id = dispatch.run.id.clone();
        let accepted = hold_request(listener);
        let cancel = async {
            let socket = accepted.await.unwrap();
            if pause {
                app.schedule(|s| s.set_enabled("job", false, now()))
                    .unwrap();
            } else {
                app.stop_task("job", &run_id).unwrap();
            }
            socket
        };
        let (result, _socket) = timeout(Duration::from_secs(4), async {
            tokio::join!(app.dispatch(dispatch, |_| {}), cancel)
        })
        .await?;
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        let session = app.schedule(|s| {
            assert_eq!(s.runs()[0].status, Status::Stopped);
            assert_eq!(s.jobs()["job"].task.enabled, !pause);
            Ok(s.runs()[0].session_id.clone().unwrap())
        })?;
        assert!(app.running(&session)?.is_none());
        assert_eq!(history(&app.sessions.resume(&session)?)?.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn cancelling_claimed_task_does_not_stop_manual_run_on_shared_session() -> io::Result<()> {
    let (dir, app, listener) = Project::open()?;
    let session = app.sessions.create(&dir.0)?;
    let session_id = session.header().id.clone();
    let dispatch = app.schedule(|s| {
        s.save(dir.task(SessionPolicy::Continue(session_id.clone())), now())?;
        s.run_now("job", now())
    })?;
    let accepted = hold_request(listener);
    let cancel = async {
        let stream = accepted.await.unwrap();
        app.stop_task("job", &dispatch.run.id).unwrap();
        assert!(!app.running(&session_id).unwrap().unwrap().stopped());
        respond(stream, json!({"content":"manual result"})).unwrap();
    };
    let submission = Submission {
        session,
        connection: "connection".into(),
        model: "vendor/model".into(),
        effort: None,
        input: Message::User {
            text: "manual".into(),
            images: vec![],
        },
        delivery: Delivery::Steer,
    };
    let (result, ()) = timeout(Duration::from_secs(4), async {
        tokio::join!(app.submit(submission, |_| {}), cancel)
    })
    .await?;
    assert_eq!(result?, "manual result");
    assert_eq!(
        app.dispatch(dispatch, |_| {}).await.unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert_eq!(history(&app.sessions.resume(&session_id)?)?.len(), 2);
    Ok(())
}
