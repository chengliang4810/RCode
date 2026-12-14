use super::{lock, prompt::receipt, Application};
use gcode_agent::Inbox;
use gcode_coding_agent::{Event, Pending};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{Error, ErrorKind, Result},
};

pub(super) struct Claim {
    owner: String,
    token: String,
}

struct Batch {
    run: String,
    claim: Option<Claim>,
    items: Vec<Value>,
}

#[derive(Default)]
pub(super) struct Drafts {
    batches: Vec<Batch>,
    retired: HashSet<String>,
}

impl Drafts {
    pub(super) fn pending(&self) -> bool {
        self.batches.iter().any(|batch| !batch.items.is_empty())
    }

    pub(super) fn retain(
        &mut self,
        sid: &str,
        run: String,
        claim: Option<Claim>,
        inbox: &Inbox<Pending>,
    ) {
        let items = inbox
            .pending()
            .filter(|(_, p)| p.input.is_some())
            .map(|(mode, p)| {
                self.retired.insert(p.id.clone());
                let mut row = receipt(sid, &p.id, *mode, &p.payload);
                row["suspended"] = true.into();
                row["stoppedRunID"] = json!(&run);
                row
            })
            .collect::<Vec<_>>();
        if !items.is_empty() {
            self.batches.push(Batch { run, claim, items });
        }
    }

    pub(super) fn entries(&self) -> Vec<Value> {
        self.batches
            .iter()
            .flat_map(|b| b.items.iter().cloned())
            .collect()
    }

    pub(super) fn discard(&mut self, id: &str) -> Result<bool> {
        for batch in &mut self.batches {
            if let Some(index) = batch.items.iter().position(|item| item["id"] == id) {
                if batch.claim.is_some() {
                    return Err(Error::new(ErrorKind::WouldBlock, "draft recovery pending"));
                }
                batch.items.remove(index);
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Application {
    pub(super) fn check_retired(&self, sid: &str, id: &str) -> Result<()> {
        if lock(&self.drafts)?
            .get(sid)
            .is_some_and(|d| d.retired.contains(id))
        {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                "stopped input requires a new message ID",
            ));
        }
        Ok(())
    }

    pub(super) fn ack_stopped(
        &self,
        sid: &str,
        body: &Value,
        emit: impl Fn(String, Event),
    ) -> Result<Value> {
        let token = body["token"]
            .as_str()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "missing recovery token"))?;
        let items = {
            let mut drafts = lock(&self.drafts)?;
            let batch = drafts
                .get_mut(sid)
                .and_then(|d| {
                    d.batches
                        .iter_mut()
                        .find(|b| b.claim.as_ref().is_some_and(|c| c.token == token))
                })
                .ok_or_else(|| Error::new(ErrorKind::NotFound, "unknown recovery token"))?;
            std::mem::take(&mut batch.items)
        };
        for row in items {
            if let Some(id) = row["id"].as_str() {
                emit(sid.into(), Event::Cancelled(id.into()));
            }
        }
        Ok(json!({"ok":true}))
    }

    fn interrupted(
        &self,
        sid: &str,
        run: &str,
        owner: Option<&str>,
        stopped: bool,
    ) -> Result<Value> {
        if let Some(owner) = owner {
            let mut drafts = lock(&self.drafts)?;
            if let Some(batch) = drafts
                .get_mut(sid)
                .and_then(|d| d.batches.iter_mut().find(|b| b.run == run))
            {
                if batch.claim.is_none() && !batch.items.is_empty() {
                    batch.claim = Some(Claim {
                        owner: owner.to_owned(),
                        token: gcode_sessions::new_message_id()?,
                    });
                }
                if let Some(claim) = batch.claim.as_ref().filter(|c| c.owner == owner) {
                    if batch.items.is_empty() {
                        return Ok(json!({"interrupted":true,"stoppedInbox":[]}));
                    }
                    return Ok(
                        json!({"interrupted":true,"stoppedInbox":batch.items,"token":claim.token}),
                    );
                }
            }
        }
        Ok(json!({"interrupted":stopped}))
    }

    pub(super) async fn interrupt_prompt(
        &self,
        sid: &str,
        run_id: &str,
        owner: Option<&Value>,
    ) -> Result<Value> {
        let owner = owner
            .map(|v| {
                v.as_str()
                    .filter(|v| !v.trim().is_empty() && v.len() <= 256)
                    .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "invalid recovery ID"))
            })
            .transpose()?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        {
            let mut active = lock(&self.active)?;
            if let Some(run) = active.get_mut(sid).filter(|r| r.run_id == run_id) {
                if let Some(owner) = owner {
                    if run.recovery.is_none() {
                        run.recovery = Some(Claim {
                            owner: owner.to_owned(),
                            token: gcode_sessions::new_message_id()?,
                        });
                    }
                }
                let mut queue = lock(&run.control.inbox)?;
                queue.accepting = false;
                run.stopped.push(tx);
                run.control.stop();
            } else if let Some(child) = active
                .values_mut()
                .find_map(|r| r.children.get_mut(sid))
                .filter(|r| r.run_id == run_id)
            {
                child.stopped.push(tx);
                child.control.stop();
            } else {
                return self.interrupted(sid, run_id, owner, false);
            }
        }
        rx.await.map_err(Error::other)?;
        self.interrupted(sid, run_id, owner, true)
    }
}
