use crate::Application;
use gcode_tools::TurnChanges;
use serde_json::{json, Value};
use std::{
    io::{Error, ErrorKind, Result},
    path::Path,
};

impl Application {
    pub fn undo_changes(
        &self,
        project: &Path,
        method: &str,
        uri: &str,
        body: &Value,
    ) -> Option<Result<Value>> {
        self.undo_changes_with_events(project, method, uri, body, |_, _| {})
    }

    pub fn undo_changes_with_events(
        &self,
        project: &Path,
        method: &str,
        uri: &str,
        body: &Value,
        publish: impl FnOnce(&str, Value),
    ) -> Option<Result<Value>> {
        let path = uri.split('?').next()?;
        let id = path
            .strip_prefix("/api/session/")?
            .strip_suffix("/changes/undo")?;
        if method != "POST" || id.is_empty() || id.contains('/') {
            return None;
        }
        Some(self.undo_turn(project, id, body, publish))
    }

    fn undo_turn(
        &self,
        project: &Path,
        id: &str,
        body: &Value,
        publish: impl FnOnce(&str, Value),
    ) -> Result<Value> {
        let message_id = body["messageID"]
            .as_str()
            .ok_or_else(|| Error::from(ErrorKind::InvalidInput))?;
        if self.running(id)?.is_some() {
            return Err(ErrorKind::WouldBlock.into());
        }
        let session = self.sessions.resume(id)?;
        if session.project_root()?.canonicalize()? != project.canonicalize()? {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let turn = session.undo_code_turn(message_id)?;
        let missing = || {
            Error::new(
                ErrorKind::NotFound,
                "no file changes recorded for this turn",
            )
        };
        let changes =
            TurnChanges::find(&self.sessions.data_roots(), id, turn)?.ok_or_else(missing)?;
        let paths = changes.undo()?;
        if paths.is_empty() {
            return Err(missing());
        }
        publish(
            &session.header().cwd.to_string_lossy(),
            json!({
                "type":"session.changes.undone",
                "properties":{"sessionID":id,"messageID":message_id,"turnID":turn}
            }),
        );
        Ok(json!({"success":true,"messageID":message_id,"turnID":turn,"paths":paths}))
    }
}
