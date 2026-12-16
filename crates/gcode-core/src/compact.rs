use super::{lock, Active, Application, Lease};
use gcode_agent::{Delivery, Inbox};
use gcode_ai::Request;
use gcode_coding_agent::{Control, Event, Pending};
use serde_json::{json, Value};
use std::{
    io::{Error, ErrorKind, Result},
    sync::Arc,
};

pub(super) fn receipt(sid: &str, id: &str, mode: Delivery) -> Value {
    let delivery = if mode == Delivery::Steer {
        "steer"
    } else {
        "queue"
    };
    json!({"sessionID":sid,"id":id,"type":"compaction","delivery":delivery})
}

impl Application {
    pub(super) fn delivery_status(&self, sid: &str) -> Result<Value> {
        let Some(control) = self.running(sid)? else {
            self.sessions.snapshot(sid)?;
            return Ok(json!({"compactionRunning":false,"data":[]}));
        };
        let queue = lock(&control.inbox)?;
        let data: Vec<_> = queue
            .pending
            .pending()
            .filter(|(_, p)| p.input.is_none())
            .map(|(mode, p)| receipt(sid, &p.id, *mode))
            .collect();
        Ok(json!({"compactionRunning":queue.compacting,"data":data}))
    }

    pub(super) async fn start_compact(
        self: &Arc<Self>,
        sid: &str,
        body: &Value,
        emit: impl Fn(String, Event) + Send + Sync + 'static,
    ) -> Result<Value> {
        let mode = match body.get("delivery") {
            None => self.default_delivery()?,
            Some(v) if v == "queue" => Delivery::FollowUp,
            Some(v) if v == "steer" => Delivery::Steer,
            _ => return Err(ErrorKind::InvalidInput.into()),
        };
        let id = gcode_sessions::new_message_id()?;
        let item = receipt(sid, &id, mode);
        if let Some(control) = self.running(sid)? {
            let mut queue = lock(&control.inbox)?;
            if control.is_child()
                || control.stopped()
                || !queue.accepting
                || queue.compacting
                || queue.pending.pending().any(|(_, p)| p.input.is_none())
            {
                return Err(ErrorKind::WouldBlock.into());
            }
            queue.pending.enqueue(
                Pending {
                    id,
                    input: None,
                    source: None,
                    goal: None,
                    payload: Value::Null,
                },
                Some(mode),
            );
            drop(queue);
            control.inbox_changed();
            emit(sid.into(), Event::Enqueued(item.clone()));
            return Ok(item);
        }
        let mut session = self.sessions.resume(sid)?;
        if !gcode_sessions::projection::session_info(&session)?["revert"].is_null() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "resolve pending revert before compacting",
            ));
        }
        let (connection, model, effort) = self.session_model(&session).await?;
        let (client, config) = self
            .models
            .read()
            .await
            .resolve(&connection, &model)
            .map_err(Error::other)?;
        let request = Request {
            model,
            effort,
            system: String::new(),
            messages: vec![],
            tools: vec![],
            max_output: config
                .metadata
                .max_output
                .try_into()
                .map_err(Error::other)?,
        };
        let control = Arc::new(Control::new(Inbox::new(mode)));
        lock(&control.inbox)?.compacting = true;
        let sid = sid.to_owned();
        {
            let mut active = lock(&self.active)?;
            if active.contains_key(&sid) || active.values().any(|p| p.children.contains_key(&sid)) {
                return Err(ErrorKind::WouldBlock.into());
            }
            active.insert(
                sid.clone(),
                Active {
                    exploring: false,
                    goal_boot: None,
                    recovery: None,
                    run_id: gcode_sessions::new_run_id()?,
                    control: control.clone(),
                    children: Default::default(),
                    stopped: vec![],
                    cancellation: None,
                },
            );
        }
        let app = self.clone();
        let ack = item.clone();
        tokio::spawn(async move {
            let lease = Lease {
                app: &app,
                id: sid.clone(),
            };
            emit(sid.clone(), Event::Enqueued(ack));
            let outcome = control
                .compact_context(
                    &mut session,
                    &client,
                    &request,
                    config.metadata.pricing.as_ref(),
                    gcode_coding_agent::Compaction::Manual {
                        id,
                        context_window: config.metadata.context_window,
                    },
                    |e| emit(sid.clone(), e),
                )
                .await;
            drop(session);
            drop(lease);
            let cancelled = control.stopped();
            emit(
                sid,
                Event::Finished {
                    cancelled,
                    error: outcome.err().filter(|_| !cancelled).map(|e| e.to_string()),
                },
            );
        });
        Ok(item)
    }
}
