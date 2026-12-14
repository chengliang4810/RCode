use crate::{
    invalid,
    projection::{session_info, UserDraft},
    Body, Entry, Session,
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{Error, ErrorKind, Result},
};

fn bad_request(message: &'static str) -> Error {
    Error::new(ErrorKind::InvalidInput, message)
}

fn kind(entry: &Entry) -> &'static str {
    match &entry.body {
        Body::Message { .. } => "message",
        Body::Custom { .. } => "custom",
        Body::ThinkingLevelChange { .. } => "thinking_level_change",
        Body::ModelChange { .. } => "model_change",
        Body::SessionInfo { .. } => "session_info",
        Body::Label { .. } => "label",
        Body::Compaction { .. } => "compaction",
    }
}

impl Session {
    fn navigation_position(&self, id: &str) -> Result<usize> {
        self.tree
            .position(id)
            .map_err(|_| bad_request("unknown session entry"))
    }

    pub(super) fn tree_page(&self, cursor: Option<&str>, limit: usize) -> Result<Value> {
        let offset = cursor
            .map(|id| self.navigation_position(id).map(|i| i + 1))
            .transpose()?
            .unwrap_or(0);
        let entries = self.entries();
        let end = entries.len().min(offset.saturating_add(limit));
        let active: HashSet<_> = self.branch().into_iter().map(|e| e.id.as_str()).collect();
        let mut rows = Vec::with_capacity(end - offset);
        for entry in &entries[offset..end] {
            let mut row = json!({"id":entry.id,"parentID":entry.parent_id,"type":kind(entry),
                "timestamp":entry.timestamp,"onBranch":active.contains(entry.id.as_str())});
            match &entry.body {
                Body::Message { message } => row["role"] = message["role"].clone(),
                Body::Label { target_id, label } => {
                    row["targetId"] = target_id.as_str().into();
                    row["label"] = json!(label);
                }
                Body::Custom { custom_type, .. } => row["customType"] = custom_type.as_str().into(),
                _ => {}
            }
            rows.push(row);
        }
        let next = (end < entries.len()).then(|| &entries[end - 1].id);
        Ok(
            json!({"data":rows,"total":entries.len(),"leafID":self.leaf().map(|e| &e.id),"cursor":{"next":next}}),
        )
    }

    pub(super) fn navigate(&mut self, body: &Value) -> Result<Value> {
        let mut draft = None;
        let target = match body.get("entryID") {
            Some(Value::Null) => None,
            Some(Value::String(id)) => {
                let index = self.navigation_position(id)?;
                let entry = &self.entries()[index];
                match &entry.body {
                    Body::Message { message } if message["role"] == "user" => {
                        draft = Some(UserDraft::read(message)?);
                        entry.parent_id.clone()
                    }
                    Body::Message { message } if message["role"] != "assistant" => {
                        return Err(bad_request("cannot navigate to a tool result"))
                    }
                    _ => Some(self.entries()[self.tree.reply_end(index)].id.clone()),
                }
            }
            _ => return Err(bad_request("expected entryID or null")),
        };
        let leaf = self.tree.lookup(target.as_deref())?;
        self.validate_tool_boundary(leaf)?;
        self.switch_to(target.as_deref())?;
        let mut info = session_info(self)?;
        info["leafID"] = json!(target);
        if let Some(draft) = draft {
            draft.attach(&mut info, "editorText", "editorFiles");
        }
        Ok(info)
    }

    pub(super) fn validate_tool_boundary(&self, leaf: Option<usize>) -> Result<()> {
        let mut pending = HashSet::new();
        for entry in self.tree.path(leaf) {
            if let Body::Custom { custom_type, data } = &entry.body {
                if custom_type == crate::recovery::INTERRUPTED
                    || (custom_type == "gcode.child.end" && data["status"] == "interrupted")
                {
                    pending.clear();
                }
            }
            let Body::Message { message } = &entry.body else {
                continue;
            };
            if message["role"] == "user" {
                // A later user turn seals interrupted calls, as in history::history.
                pending.clear();
                continue;
            }
            if message["role"] == "toolResult" {
                let id = message["toolCallId"]
                    .as_str()
                    .ok_or_else(|| invalid("invalid tool result"))?;
                if !pending.remove(id) {
                    return Err(invalid("unexpected tool result"));
                }
            } else {
                if !pending.is_empty() {
                    return Err(bad_request("incomplete tool call"));
                }
                for call in message["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|block| block["type"] == "toolCall")
                {
                    let id = call["id"]
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .ok_or_else(|| invalid("missing tool call ID"))?;
                    if !pending.insert(id) {
                        return Err(invalid("duplicate tool call ID"));
                    }
                }
            }
        }
        if !pending.is_empty() {
            return Err(bad_request("incomplete tool call"));
        }
        Ok(())
    }
}
