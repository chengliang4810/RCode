use super::settings_document;
use serde_json::{Value, json};
use std::{io, path::Path, sync::Mutex};

static WRITES: Mutex<()> = Mutex::new(());
const FILE: &str = "magic-prompts.json";

pub(super) enum Operation {
    Read,
    Save(String),
    Reset(String),
    ResetAll,
}

pub(super) fn operation(method: &str, route: &str) -> Option<Operation> {
    if route == "/api/magic-prompts" {
        return match method {
            "GET" => Some(Operation::Read),
            "DELETE" => Some(Operation::ResetAll),
            _ => None,
        };
    }
    let id = route.strip_prefix("/api/magic-prompts/")?;
    if !known_field(id) {
        return None;
    }
    match method {
        "PUT" => Some(Operation::Save(id.into())),
        "DELETE" => Some(Operation::Reset(id.into())),
        _ => None,
    }
}

fn known_field(id: &str) -> bool {
    let Some((key, field)) = id.rsplit_once('.') else {
        return false;
    };
    matches!(field, "visible" | "instructions")
        && matches!(
            key,
            "git.commit.generate"
                | "git.pr.generate"
                | "git.conflict.resolve"
                | "git.integrate.cherrypick.resolve"
                | "github.pr.review"
                | "github.issue.review"
                | "github.pr.checks.review"
                | "github.pr.comments.review"
                | "github.pr.comment.single"
                | "session.explore"
                | "session.summary"
                | "session.review"
                | "session.craftGoal"
                | "session.catchup"
                | "session.debug"
                | "session.weigh"
                | "session.fusion"
        )
}

impl Operation {
    pub(super) fn run(self, root: &Path, patch: Option<&Value>) -> io::Result<Value> {
        let invalid = || io::Error::from(io::ErrorKind::InvalidData);
        let _guard = WRITES
            .lock()
            .map_err(|_| io::Error::other("settings lock unavailable"))?;
        let doc = settings_document(root, FILE, None)?;
        let mut data = if doc["revision"] == "missing" {
            json!({"version":1,"overrides":{}})
        } else {
            serde_json::from_str(doc["content"].as_str().ok_or_else(invalid)?)
                .map_err(|_| invalid())?
        };
        if data["version"] != 1 {
            return Err(invalid());
        }
        let overrides = data["overrides"].as_object_mut().ok_or_else(invalid)?;
        if !overrides.values().all(Value::is_string) {
            return Err(invalid());
        }
        match self {
            Self::Read => {
                overrides.retain(|key, _| known_field(key));
                return Ok(data);
            }
            Self::ResetAll => overrides.retain(|key, _| !known_field(key)),
            Self::Reset(id) => {
                overrides.remove(&id);
            }
            Self::Save(id) => {
                let text = patch
                    .and_then(|body| body["text"].as_str())
                    .filter(|s| !id.ends_with(".visible") || !s.trim().is_empty())
                    .ok_or(io::ErrorKind::InvalidInput)?;
                overrides.insert(id, text.into());
            }
        }
        let content = serde_json::to_string_pretty(&data)? + "\n";
        settings_document(
            root,
            FILE,
            Some(&json!({"content":content,"revision":doc["revision"]})),
        )?;
        data["overrides"]
            .as_object_mut()
            .unwrap()
            .retain(|key, _| known_field(key));
        Ok(data)
    }
}
