use crate::{invalid, Body, Session};
use gcode_ai::{Image, Message, Reply, ToolCall};
use serde_json::{json, Value};
use std::io::Result;

pub struct PromptSource {
    pub text: String,
    pub skills: Vec<String>,
    pub agents: Vec<String>,
}

pub fn record(session: &mut Session, message: &Message) -> Result<String> {
    record_with_id(session, message, &crate::new_message_id()?)
}

pub fn record_with_id(session: &mut Session, message: &Message, id: &str) -> Result<String> {
    record_with_parts(session, message, id, None)
}

pub fn record_partial(
    session: &mut Session,
    id: &str,
    text: &str,
    cancelled: bool,
) -> Result<String> {
    let (reason, error) = if cancelled {
        ("aborted", "cancelled")
    } else {
        ("error", "model stream failed")
    };
    let message = json!({
        "role":"assistant", "stopReason":reason, "errorMessage":error,
        "content":[{"type":"text","text":text}],
        "timestamp":chrono::Utc::now().timestamp_millis()
    });
    session.append_with_id(Body::Message { message }, id.into())
}

pub fn record_with_parts(
    session: &mut Session,
    message: &Message,
    id: &str,
    parts: Option<&Value>,
) -> Result<String> {
    record_message(session, message, id, parts, None, None, None)
}

pub fn record_delivery(
    session: &mut Session,
    input: &Message,
    id: &str,
    parts: Option<&Value>,
    turn: &str,
    source: Option<&PromptSource>,
) -> Result<String> {
    record_message(session, input, id, parts, Some(turn), source, None)
}

pub fn record_submission(
    session: &mut Session,
    input: &Message,
    id: Option<&str>,
    parts: Option<&Value>,
    source: Option<&PromptSource>,
) -> Result<String> {
    let generated;
    let id = if let Some(id) = id {
        id
    } else {
        generated = crate::new_message_id()?;
        &generated
    };
    record_delivery(session, input, id, parts, id, source)
}

/// Measured with a monotonic clock. History timestamps otherwise only tell
/// us when the completed response was appended, after generation.
pub fn record_timed_reply(
    session: &mut Session,
    message: &Message,
    id: &str,
    elapsed: std::time::Duration,
    first_token: Option<std::time::Duration>,
    parts: Option<&Value>,
) -> Result<String> {
    let timing = json!({
        "requestMs": elapsed.as_millis(),
        "firstTokenMs": first_token.map(|d| d.as_millis()),
    });
    record_message(session, message, id, parts, None, None, Some(timing))
}

fn record_message(
    session: &mut Session,
    message: &Message,
    id: &str,
    parts: Option<&Value>,
    turn: Option<&str>,
    source: Option<&PromptSource>,
    timing: Option<Value>,
) -> Result<String> {
    if id.len() > 256
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(invalid("invalid message ID"));
    }
    let blocks =
        |text: &str, images: &[Image]| {
            let mut blocks = vec![json!({"type":"text","text":text})];
            blocks.extend(images.iter().map(
                |image| json!({"type":"image","mimeType":image.media_type,"data":image.data}),
            ));
            blocks
        };
    let mut value = match message {
        Message::User { text, images } => {
            let visible = source.map_or(text.as_str(), |s| s.text.as_str());
            let mut user = json!({"role":"user","content":blocks(visible,images)});
            if let Some(source) = source {
                user["gcodeModelText"] = text.as_str().into();
                if !source.agents.is_empty() {
                    user["gcodeAgents"] = json!(source.agents);
                }
                if !source.skills.is_empty() {
                    user["gcodeSkills"] = json!(source.skills);
                }
            }
            user
        }
        Message::Assistant(reply) => {
            let mut content = Vec::new();
            if !reply.thinking.is_empty() {
                content.push(json!({"type":"thinking","thinking":reply.thinking}));
            }
            if !reply.text.is_empty() {
                content.push(json!({"type":"text","text":reply.text}));
            }
            for call in &reply.calls {
                content.push(json!({"type":"toolCall","id":call.id,"name":call.name,"arguments":call.arguments}));
            }
            let stop = if reply.truncated {
                "length"
            } else if !reply.calls.is_empty() {
                "toolUse"
            } else {
                "stop"
            };
            json!({"role":"assistant","content":content,"usage":reply.usage,"stopReason":stop,"replay":reply.replay})
        }
        Message::ToolResult {
            id,
            content,
            is_error,
            images,
        } => {
            json!({"role":"toolResult","toolCallId":id,"content":blocks(content,images),"isError":is_error})
        }
    };
    if let Some(timing) = timing {
        value["gcodeTiming"] = timing;
    }
    value["timestamp"] = chrono::Utc::now().timestamp_millis().into();
    if let Some(parts) = parts {
        value["contactParts"] = parts.clone();
    }
    if let Some(turn) = turn {
        if !matches!(message, Message::User { .. }) {
            return Err(invalid("expected a user message for the code turn"));
        }
        value["gcodeTurnId"] = turn.into();
        value["gcodeAwaitingReply"] = session.header().id.as_str().into();
    }
    session.append_with_id(Body::Message { message: value }, id.into())
}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .ok_or_else(|| invalid(format!("invalid message field {key}")))
}

pub(crate) fn decode_model(value: &Value) -> Result<Message> {
    let mut message = decode(value)?;
    if let (Message::User { text, .. }, Some(expanded)) =
        (&mut message, value.get("gcodeModelText"))
    {
        *text = expanded
            .as_str()
            .ok_or_else(|| invalid("invalid model text"))?
            .to_owned();
    }
    Ok(message)
}

pub(crate) fn decode(value: &Value) -> Result<Message> {
    let role = string(value, "role")?;
    let mut text = String::new();
    let mut images = Vec::new();
    let mut reply = Reply::default();
    match &value["content"] {
        Value::String(s) => text.push_str(s),
        Value::Array(blocks) => {
            for block in blocks {
                match (role, string(block, "type")?) {
                    (_, "text") => text.push_str(string(block, "text")?),
                    ("user" | "toolResult", "image") => images.push(Image {
                        media_type: string(block, "mimeType")?.into(),
                        data: string(block, "data")?.into(),
                    }),
                    ("assistant", "thinking") => {
                        reply.thinking.push_str(string(block, "thinking")?)
                    }
                    ("assistant", "toolCall") => reply.calls.push(ToolCall {
                        id: string(block, "id")?.into(),
                        name: string(block, "name")?.into(),
                        arguments: block
                            .get("arguments")
                            .ok_or_else(|| invalid("missing tool arguments"))?
                            .clone(),
                    }),
                    _ => return Err(invalid("unsupported message content")),
                }
            }
        }
        _ => return Err(invalid("invalid message content")),
    }
    Ok(match role {
        "user" => Message::User { text, images },
        "assistant" => {
            reply.text = text;
            reply.truncated = value["stopReason"] == "length";
            if let Some(usage) = value.get("usage") {
                reply.usage = serde_json::from_value(usage.clone())?;
            }
            reply.replay = serde_json::from_value(value["replay"].clone())?;
            Message::Assistant(reply)
        }
        "toolResult" => Message::ToolResult {
            id: string(value, "toolCallId")?.into(),
            content: text,
            images,
            is_error: value["isError"]
                .as_bool()
                .ok_or_else(|| invalid("invalid tool result status"))?,
        },
        _ => return Err(invalid("unsupported history role")),
    })
}

fn flush_results(messages: &mut Vec<Message>, pending: &mut Vec<(String, Option<Message>)>) {
    messages.extend(pending.drain(..).map(|(id, result)| result.unwrap_or_else(|| Message::ToolResult {
        id,
        content:"No result provided. Execution was interrupted; check existing changes before retrying.".into(),
        is_error:true,
        images:Vec::new(),
    })));
}

pub fn history(session: &Session) -> Result<Vec<Message>> {
    let branch = session.branch();
    let mut messages = Vec::new();
    let mut pending: Vec<(String, Option<Message>)> = Vec::new();
    let mut start = 0;
    if let Some(Body::Compaction {
        summary,
        first_kept_entry_id,
        ..
    }) = branch
        .iter()
        .rev()
        .map(|e| &e.body)
        .find(|body| matches!(body, Body::Compaction { .. }))
    {
        start = branch
            .iter()
            .position(|entry| &entry.id == first_kept_entry_id)
            .ok_or_else(|| invalid("invalid compaction boundary"))?;
        messages.push(Message::User {
            text:format!("The conversation history before this point was compacted into the following summary:\n\n<summary>\n{summary}\n</summary>"),
            images:Vec::new()
        });
    }
    for entry in &branch[start..] {
        let Body::Message { message } = &entry.body else {
            continue;
        };
        let item = decode_model(message)?;
        if let Message::ToolResult { id, .. } = &item {
            let (_, result) = pending
                .iter_mut()
                .find(|(call, result)| call == id && result.is_none())
                .ok_or_else(|| invalid("unexpected or duplicate tool result"))?;
            *result = Some(item);
            continue;
        }
        flush_results(&mut messages, &mut pending);
        if let Message::Assistant(reply) = &item {
            for call in &reply.calls {
                if call.id.is_empty() || pending.iter().any(|(id, _)| id == &call.id) {
                    return Err(invalid("empty or duplicate tool call ID"));
                }
                pending.push((call.id.clone(), None));
            }
        }
        messages.push(item);
    }
    flush_results(&mut messages, &mut pending);
    Ok(messages)
}
