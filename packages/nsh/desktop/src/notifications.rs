mod stream;
use gcode_core::Application;
use serde_json::{Value, json};
use std::{
    io::Result,
    sync::{Arc, Mutex},
};
pub(crate) use stream::Feed;
use tokio::sync::broadcast::Sender;

type Events = Sender<(String, Arc<Value>)>;

pub struct Publisher {
    app: Arc<Application>,
    events: Events,
    feed: Feed,
    goal: Mutex<Option<Value>>,
}

fn valid(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn admission(kind: &str, target: &str, id: &str, source: Value, parts: &[&str]) -> Option<Value> {
    let mut key = format!("admitted_{kind}");
    for part in parts {
        if !valid(part) {
            return None;
        }
        key.push_str(&format!("_{}_{part}", part.len()));
    }
    (key.len()<=384).then(|| json!({"v":1,"eventID":key,"kind":kind,"target":{"kind":target,"id":id},"source":source}))
}

enum Boundary {
    Session {
        session: String,
        id: String,
        failed: bool,
        goal: Option<Value>,
    },
    Assistant {
        session: String,
        assistant: String,
        turn: String,
    },
    Schedule(String),
}

impl Boundary {
    fn resolve(self, app: &Application) -> Result<Option<Value>> {
        match self {
            Self::Session {
                session,
                id,
                failed,
                goal,
            } => {
                if !valid(&session) {
                    return Ok(None);
                }
                let Some(meta) =
                    app.sessions
                        .route("GET", &format!("/api/session/{session}"), &Value::Null)
                else {
                    return Ok(None);
                };
                let meta = meta?;
                let dir = meta["directory"].as_str().unwrap_or_default();
                if dir.trim().is_empty()
                    || dir.encode_utf16().count() > 4096
                    || !meta["time"]["archived"].is_null()
                {
                    return Ok(None);
                }
                let parent = &meta["parentID"];
                let (kind, boundary) = if !parent.is_null() {
                    if failed || !parent.as_str().is_some_and(valid) {
                        return Ok(None);
                    }
                    ("subtask", id.as_str())
                } else if failed {
                    ("error", id.as_str())
                } else if let Some(goal) = goal.as_ref() {
                    if goal["status"] != "complete" {
                        return Ok(None);
                    }
                    ("goal", goal["id"].as_str().unwrap_or_default())
                } else {
                    ("completion", id.as_str())
                };
                Ok(admission(
                    kind,
                    "session",
                    &session,
                    json!({"type":"session","sessionID":session,"directory":dir,"parentID":parent,"boundaryID":boundary}),
                    &[&session, boundary],
                ))
            }
            Self::Assistant {
                session,
                assistant,
                turn,
            } => {
                if !app.published_reply(&assistant, &session, &turn)? {
                    return Ok(None);
                }
                Ok(admission(
                    "assistant",
                    "assistant",
                    &assistant,
                    json!({"type":"assistant","assistantID":assistant,"turnID":turn,"publication":"published","status":"complete"}),
                    &[&assistant, &turn],
                ))
            }
            Self::Schedule(run) => {
                if !valid(&run) {
                    return Ok(None);
                }
                let Some(rows) = app.schedule_route(
                    "GET",
                    &format!("/api/gcode/scheduled-task-runs?runId={run}"),
                    &Value::Null,
                ) else {
                    return Ok(None);
                };
                let rows = rows?;
                let row = &rows["runs"][0];
                if row["id"] != run
                    || row["trigger"] != "scheduled"
                    || !matches!(row["status"].as_str(), Some("success" | "error"))
                {
                    return Ok(None);
                }
                let project = row["projectId"].as_str().unwrap_or_default();
                let task = row["taskId"].as_str().unwrap_or_default();
                Ok(admission(
                    "schedule",
                    "schedule",
                    task,
                    json!({"type":"schedule","taskID":task,"projectID":project,"runID":run,"trigger":"scheduled","resultOwner":"unowned","status":row["status"]}),
                    &[project, task, &run],
                ))
            }
        }
    }
}

impl Publisher {
    pub fn new(app: Arc<Application>, events: Events, feed: Feed) -> Self {
        Self {
            app,
            events,
            feed,
            goal: Mutex::new(None),
        }
    }
    pub fn schedule(&self, id: String) {
        self.enqueue(Boundary::Schedule(id));
    }
    pub fn observe(&self, event: &Value) {
        let props = &event["properties"];
        let Some(session) = props["sessionID"].as_str() else {
            return;
        };
        match event["type"].as_str() {
            Some("rpc.gcode.goal.changed") => {
                let goal = &props["goal"];
                *self.goal.lock().unwrap_or_else(|e| e.into_inner()) = goal
                    .is_object()
                    .then(|| json!({"status":goal["status"],"id":goal["id"]}));
            }
            Some("session.execution.succeeded" | "session.execution.failed") => {
                let Some(id) = event["id"].as_str() else {
                    return;
                };
                let goal = self.goal.lock().unwrap_or_else(|e| e.into_inner()).take();
                self.enqueue(Boundary::Session {
                    session: session.into(),
                    id: id.into(),
                    failed: event["type"] == "session.execution.failed",
                    goal,
                });
            }
            Some("gcode:contact-turn-end") => {
                let (Some(assistant), Some(turn)) =
                    (props["assistantID"].as_str(), props["turnID"].as_str())
                else {
                    return;
                };
                self.enqueue(Boundary::Assistant {
                    session: session.into(),
                    assistant: assistant.into(),
                    turn: turn.into(),
                });
            }
            _ => {}
        }
    }
    fn enqueue(&self, boundary: Boundary) {
        let app = self.app.clone();
        let events = self.events.clone();
        let feed = self.feed.clone();
        tokio::task::spawn_blocking(move || {
            if let Err(err) = publish(&app, &events, &feed, boundary) {
                log::warn!("Notification decision failed: {:?}", err.kind());
            }
        });
    }
}

fn publish(app: &Application, events: &Events, feed: &Feed, boundary: Boundary) -> Result<()> {
    let settings = app.settings("GET", &Value::Null)?;
    let enabled = |key: &str, default: bool| settings.get(key).map_or(default, |v| v == true);
    if !enabled("nativeNotificationsEnabled", true) {
        return Ok(());
    }
    let Some(proof) = boundary.resolve(app)? else {
        return Ok(());
    };
    let flag = match proof["kind"].as_str() {
        Some("completion") => "notifyOnCompletion",
        Some("error") => "notifyOnError",
        Some("goal") => "notifyOnGoals",
        Some("subtask") => "notifyOnSubtasks",
        Some("assistant") => "notifyOnAssistants",
        Some("schedule") => "notifyOnScheduledTasks",
        _ => return Ok(()),
    };
    if !enabled(flag, flag != "notifyOnSubtasks") {
        return Ok(());
    }
    feed.record(&proof);
    let source = &proof["source"];
    let payload = json!({"title":"GCode","kind":proof["kind"],"eventID":proof["eventID"],"sessionId":source["sessionID"],"assistantID":source["assistantID"],"directory":source["directory"],"requireHidden":settings["notificationMode"]!="always"});
    if let Some(host) = crate::local_server::LocalServerManager::current()
        && host.notify(payload.clone()).is_err()
    {
        log::debug!("Native notification callback unavailable");
    }
    for (kind, properties) in [
        ("gcode:notification", payload),
        ("gcode:notification-admitted", proof),
    ] {
        let _ = events.send((
            "global".into(),
            Arc::new(json!({"type":kind,"properties":properties})),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completion_respects_preferences_and_uses_private_event_identity() -> Result<()> {
        let dir = std::env::temp_dir().join(crate::os::random_uuid());
        std::fs::create_dir(&dir)?;
        let app = Application::open(&dir)?;
        let mut session = app.sessions.create(&dir)?;
        let id = session.header().id.clone();
        session.rename("sensitive-title")?;
        drop(session);
        let feed = Feed::default();
        let (events, mut rx) = tokio::sync::broadcast::channel(4);
        let boundary = || Boundary::Session {
            session: id.clone(),
            id: "evt_1".into(),
            failed: false,
            goal: None,
        };
        app.settings("PATCH", &json!({"notifyOnCompletion":false}))?;
        publish(&app, &events, &feed, boundary())?;
        assert!(rx.try_recv().is_err());
        app.settings(
            "PATCH",
            &json!({"notifyOnCompletion":true,"notificationMode":"always"}),
        )?;
        publish(&app, &events, &feed, boundary())?;
        let (_, local) = rx.try_recv().unwrap();
        let (_, mobile) = rx.try_recv().unwrap();
        assert_eq!(local["properties"]["requireHidden"], false);
        assert_eq!(mobile["type"], "gcode:notification-admitted");
        assert_eq!(
            mobile["properties"]["eventID"],
            format!("admitted_completion_{}_{id}_5_evt_1", id.len())
        );
        assert_eq!(
            local["properties"]["eventID"],
            mobile["properties"]["eventID"]
        );
        assert!(
            !local.to_string().contains("sensitive-title")
                && !mobile.to_string().contains("sensitive-title")
        );
        app.settings("PATCH", &json!({"notificationMode":"hidden-only"}))?;
        let goal = |status: &str| Boundary::Session {
            session: id.clone(),
            id: "evt_2".into(),
            failed: false,
            goal: Some(json!({"id":"goal_3","status":status})),
        };
        publish(&app, &events, &feed, goal("paused"))?;
        assert!(rx.try_recv().is_err());
        publish(&app, &events, &feed, goal("complete"))?;
        let (_, desktop) = rx.try_recv().unwrap();
        let (_, admitted) = rx.try_recv().unwrap();
        assert_eq!(desktop["properties"]["requireHidden"], true);
        assert_eq!(admitted["properties"]["kind"], "goal");
        assert_eq!(admitted["properties"]["source"]["boundaryID"], "goal_3");
        let mut child = app.sessions.create(&dir)?;
        child.set_parent(&id, "worker")?;
        let sid = child.header().id.clone();
        drop(child);
        let subtask = || Boundary::Session {
            session: sid.clone(),
            id: "evt_child".into(),
            failed: false,
            goal: None,
        };
        publish(&app, &events, &feed, subtask())?;
        assert!(rx.try_recv().is_err());
        app.settings("PATCH", &json!({"notifyOnSubtasks":true}))?;
        publish(&app, &events, &feed, subtask())?;
        let (_, desktop) = rx.try_recv().unwrap();
        let (_, admitted) = rx.try_recv().unwrap();
        assert_eq!(desktop["properties"]["kind"], "subtask");
        assert_eq!(admitted["properties"]["source"]["parentID"], id);
        app.settings("PATCH", &json!({"nativeNotificationsEnabled":false}))?;
        publish(&app, &events, &feed, boundary())?;
        assert!(rx.try_recv().is_err());
        drop(app);
        std::fs::remove_dir_all(dir)
    }
}
