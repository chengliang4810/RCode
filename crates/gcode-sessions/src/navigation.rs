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

fn preview(message: &Value) -> String {
    const LIMIT: usize = 160;
    let mut text = String::new();
    let mut remaining = LIMIT;
    let mut gap = false;
    let blocks = message["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str());
    for part in message["content"].as_str().into_iter().chain(blocks) {
        for ch in part.chars() {
            if ch.is_whitespace() || ch.is_control() {
                gap = !text.is_empty();
                continue;
            }
            let required = 1 + usize::from(gap);
            if remaining < required {
                if remaining == 0 {
                    text.pop();
                }
                text.push('…');
                return text;
            }
            if gap {
                text.push(' ');
                gap = false;
            }
            text.push(ch);
            remaining -= required;
        }
    }
    text
}

fn leaf_field(value: &Value) -> Result<Option<&str>> {
    match value {
        Value::Null => Ok(None),
        Value::String(id) if !id.is_empty() => Ok(Some(id)),
        _ => Err(bad_request("expected a leaf ID or null")),
    }
}

impl Session {
    fn message_target(&self, index: usize, message: &Value) -> Option<&str> {
        let entries = self.entries();
        if message["role"] == "user" {
            return Some(&entries[index].id);
        }
        if message["role"] != "assistant" {
            return None;
        }
        let mut pending = HashSet::new();
        for block in message["content"].as_array().into_iter().flatten() {
            if block["type"] == "toolCall" {
                let id = block["id"].as_str()?;
                if id.is_empty() || !pending.insert(id) {
                    return None;
                }
            }
        }
        if pending.is_empty() {
            return Some(&entries[self.tree.reply_end(index)].id);
        }
        // Only follow the original contiguous chain. A later fork must not supply a missing result.
        let mut previous = &entries[index].id;
        for entry in &entries[index + 1..] {
            if entry.parent_id.as_ref() != Some(previous) {
                break;
            }
            if let Body::Message { message } = &entry.body {
                if message["role"] != "toolResult"
                    || !pending.remove(message["toolCallId"].as_str()?)
                {
                    break;
                }
                if pending.is_empty() {
                    return Some(&entry.id);
                }
            }
            previous = &entry.id;
        }
        None
    }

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
        for (idx, entry) in entries[offset..end].iter().enumerate() {
            let mut row = json!({"id":entry.id,"parentID":entry.parent_id,"type":kind(entry),
                "timestamp":entry.timestamp,"onBranch":active.contains(entry.id.as_str())});
            match &entry.body {
                Body::Message { message } => {
                    row["role"] = message["role"].clone();
                    if matches!(message["role"].as_str(), Some("user" | "assistant")) {
                        row["preview"] = preview(message).into();
                        let target = self.message_target(offset + idx, message);
                        row["navigable"] = target.is_some().into();
                        row["leafID"] = json!(target);
                    }
                }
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
        if self.tree.staged.is_some() {
            return Err(Error::new(ErrorKind::WouldBlock, "session revert pending"));
        }
        let exact = body.get("leafID");
        if exact.is_some() == body.get("entryID").is_some() {
            return Err(bad_request("expected exactly one of leafID or entryID"));
        }
        if let Some(expected) = body.get("expectedLeafID") {
            if leaf_field(expected)? != self.leaf().map(|e| e.id.as_str()) {
                return Err(Error::new(
                    ErrorKind::AlreadyExists,
                    "session branch changed",
                ));
            }
        } else if exact.is_some() {
            return Err(bad_request("missing expectedLeafID"));
        }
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
            None => leaf_field(&body["leafID"])?.map(str::to_owned),
            _ => return Err(bad_request("expected entryID or null")),
        };
        let leaf = target
            .as_deref()
            .map(|id| self.navigation_position(id))
            .transpose()?;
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
