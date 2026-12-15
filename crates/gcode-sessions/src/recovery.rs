use crate::{repository::valid_id, Body, Repository, Session};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{ErrorKind, Result},
};

pub(super) const INTERRUPTED: &str = "gcode.execution.interrupted";
pub(super) const REQUEST_END: &str = "gcode.request.end";

impl Session {
    pub(super) fn awaiting_reply(&self) -> Option<&str> {
        if self.tree.control_time.is_some() || self.tree.staged.is_some() {
            return None;
        }
        // Only a contiguous journal tail can belong to the interrupted writer.
        let mut expected = self.leaf()?.id.as_str();
        for entry in self.entries().iter().rev() {
            if entry.id != expected {
                return None;
            }
            match &entry.body {
                Body::Message { message } => {
                    return (message["role"] == "user"
                        && message["gcodeAwaitingReply"] == self.header().id)
                        .then_some(entry.id.as_str());
                }
                Body::Custom { custom_type, .. }
                    if matches!(custom_type.as_str(), REQUEST_END | INTERRUPTED) =>
                {
                    return None;
                }
                _ => expected = entry.parent_id.as_deref()?,
            }
        }
        None
    }

    fn end_request(&mut self, status: &str) -> Result<()> {
        if let Some(request) = self.awaiting_reply() {
            self.append(Body::Custom {
                custom_type: REQUEST_END.into(),
                data: json!({"requestID":request,"status":status}),
            })?;
        }
        Ok(())
    }

    pub fn fail_pending_request(&mut self, stopped: bool) -> Result<()> {
        self.end_request(if stopped { "aborted" } else { "error" })
    }

    pub(super) fn recover_request(&mut self) -> Result<()> {
        if parent_id(self).is_none() {
            self.end_request("interrupted")?;
        }
        Ok(())
    }
}

fn parent_id(session: &Session) -> Option<&str> {
    session
        .entries()
        .iter()
        .rev()
        .find_map(|entry| match &entry.body {
            Body::Custom { custom_type, data }
                if custom_type == "gcode.parent" && data["child"] == session.header().id =>
            {
                data["parent"].as_str().filter(|id| valid_id(id))
            }
            _ => None,
        })
}

fn pending(session: &Session) -> BTreeMap<&str, &Value> {
    let mut starts = BTreeMap::new();
    for entry in session.branch() {
        let Body::Custom { custom_type, data } = &entry.body else {
            continue;
        };
        let Some(id) = data["sessionId"].as_str().filter(|id| valid_id(id)) else {
            continue;
        };
        match custom_type.as_str() {
            "gcode.child.start" => {
                starts.insert(id, data);
            }
            "gcode.child.end" => {
                starts.remove(id);
            }
            _ => {}
        }
    }
    starts
}

fn needs_outcome(session: &Session) -> bool {
    for entry in session.branch().into_iter().rev() {
        match &entry.body {
            Body::Custom { custom_type, .. } if custom_type == INTERRUPTED => return false,
            Body::Message { message } => {
                return message["role"] != "assistant" || message["stopReason"] == "toolUse";
            }
            _ => {}
        }
    }
    false
}

fn interrupt(parent: &mut Session, child: &mut Session, mut start: Value) -> Result<()> {
    if parent_id(child) != Some(parent.header().id.as_str()) {
        return Ok(());
    }
    start["status"] = "interrupted".into();
    if needs_outcome(child) {
        child.append(Body::Custom {
            custom_type: INTERRUPTED.into(),
            data: json!({"parent":parent.header().id,"task":start["id"]}),
        })?;
    }
    parent.append(Body::Custom {
        custom_type: "gcode.child.end".into(),
        data: start,
    })?;
    Ok(())
}

impl Repository {
    fn recovery_writer(&self, id: &str) -> Result<Option<Session>> {
        match self.load_session(id, true) {
            Ok(session) => Ok(Some(session)),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub(super) fn needs_recovery(snapshot: &Session) -> bool {
        Self::needs_delegation_recovery(snapshot) || snapshot.awaiting_reply().is_some()
    }

    pub(super) fn needs_delegation_recovery(snapshot: &Session) -> bool {
        !pending(snapshot).is_empty() || (parent_id(snapshot).is_some() && needs_outcome(snapshot))
    }

    pub(super) fn recovered_snapshot(&self, snapshot: Session) -> Result<Session> {
        if !Self::needs_recovery(&snapshot) {
            return Ok(snapshot);
        }
        let Some(mut writer) = self.recovery_writer(&snapshot.header().id)? else {
            return Ok(snapshot);
        };
        self.recover_execution(&mut writer)?;
        writer.lock.take();
        Ok(writer)
    }

    pub(super) fn recover_execution(&self, session: &mut Session) -> Result<()> {
        // A child writer can close before its parent records the outcome. Require both locks.
        if let Some(id) = parent_id(session) {
            if needs_outcome(session) {
                if let Some(mut parent) = self.recovery_writer(id)? {
                    let start = pending(&parent)
                        .get(session.header().id.as_str())
                        .copied()
                        .cloned();
                    if let Some(start) = start {
                        interrupt(&mut parent, session, start)?;
                    }
                }
            }
        } else {
            session.end_request("interrupted")?;
        }
        let tasks: Vec<_> = pending(session).into_values().cloned().collect();
        for task in tasks {
            if let Some(mut child) = self.recovery_writer(task["sessionId"].as_str().unwrap())? {
                interrupt(session, &mut child, task)?;
            }
        }
        Ok(())
    }
}
