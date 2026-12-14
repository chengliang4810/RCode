use super::settings_document;
use serde_json::{Map, Value, json};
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
    let (key, field) = id.rsplit_once('.')?;
    if !matches!(field, "visible" | "instructions")
        || !matches!(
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
    {
        return None;
    }
    match method {
        "PUT" => Some(Operation::Save(id.into())),
        "DELETE" => Some(Operation::Reset(id.into())),
        _ => None,
    }
}

fn split_legacy(overrides: &mut Map<String, Value>, id: &str) {
    let Some((key @ ("git.commit.generate" | "git.pr.generate"), _)) = id.rsplit_once('.') else {
        return;
    };
    let Some(Value::String(legacy)) = overrides.remove(key) else {
        return;
    };
    let (first, rest) = legacy.split_once('\n').unwrap_or((&legacy, ""));
    for (field, text) in [("visible", first.trim()), ("instructions", rest.trim())] {
        if !text.is_empty() {
            overrides
                .entry(format!("{key}.{field}"))
                .or_insert_with(|| text.into());
        }
    }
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
            Self::Read => return Ok(data),
            Self::ResetAll => overrides.clear(),
            Self::Reset(id) => {
                split_legacy(overrides, &id);
                overrides.remove(&id);
            }
            Self::Save(id) => {
                let text = patch
                    .and_then(|body| body["text"].as_str())
                    .filter(|s| !id.ends_with(".visible") || !s.trim().is_empty())
                    .ok_or(io::ErrorKind::InvalidInput)?;
                split_legacy(overrides, &id);
                overrides.insert(id, text.into());
            }
        }
        let content = serde_json::to_string_pretty(&data)? + "\n";
        settings_document(
            root,
            FILE,
            Some(&json!({"content":content,"revision":doc["revision"]})),
        )?;
        Ok(data)
    }
}
