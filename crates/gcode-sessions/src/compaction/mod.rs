mod prompts;

use crate::{history::decode_model, invalid, Body, Session};
use gcode_ai::{Client, Message, Request, Usage};
use prompts::*;
use serde_json::json;
use std::{
    collections::BTreeSet,
    io::{Error, Result},
};

#[derive(Clone, Copy)]
pub enum Trigger {
    Manual,
    Automatic { context_window: u64 },
    Overflow,
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub reserve_tokens: u64,
    pub keep_recent_tokens: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            reserve_tokens: 16384,
            keep_recent_tokens: 20000,
        }
    }
}

impl Settings {
    pub fn for_window(window: u64) -> Self {
        let defaults = Self::default();
        Self {
            reserve_tokens: defaults.reserve_tokens.min(window / 2),
            keep_recent_tokens: defaults.keep_recent_tokens.min((window / 4).max(1)),
        }
    }
}

fn units(s: &str) -> u64 {
    s.encode_utf16().count() as u64
}

fn estimate(message: &Message) -> u64 {
    let chars = match message {
        Message::User { text, images } => units(text) + 4800 * images.len() as u64,
        Message::Assistant(reply) => {
            units(&reply.text)
                + units(&reply.thinking)
                + reply
                    .calls
                    .iter()
                    .map(|call| units(&call.name) + units(&call.arguments.to_string()))
                    .sum::<u64>()
        }
        Message::ToolResult {
            content, images, ..
        } => units(content) + 4800 * images.len() as u64,
    };
    chars.div_ceil(4)
}

fn observed(usage: &Usage) -> u64 {
    [
        usage.input,
        usage.output,
        usage.cache_read,
        usage.cache_write,
    ]
    .into_iter()
    .flatten()
    .fold(0, u64::saturating_add)
}

fn serialize(
    messages: &[(&str, Message)],
    read: &mut BTreeSet<String>,
    changed: &mut BTreeSet<String>,
) -> String {
    let mut parts = Vec::new();
    for (_, message) in messages {
        match message {
            Message::User { text, .. } if !text.is_empty() => parts.push(format!("[User]: {text}")),
            Message::Assistant(reply) => {
                if !reply.text.is_empty() {
                    parts.push(format!("[Assistant]: {}", reply.text));
                }
                let mut calls = Vec::new();
                for call in &reply.calls {
                    if let Some(path) = call.arguments["path"].as_str().filter(|s| !s.is_empty()) {
                        match call.name.as_str() {
                            "read" => {
                                read.insert(path.into());
                            }
                            "write" | "edit" => {
                                changed.insert(path.into());
                            }
                            _ => {}
                        }
                    }
                    let args = call
                        .arguments
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    calls.push(format!("{}({args})", call.name));
                }
                if !calls.is_empty() {
                    parts.push(format!("[Assistant tool calls]: {}", calls.join("; ")));
                }
            }
            Message::ToolResult { content, .. } if !content.is_empty() => {
                let len = units(content);
                if len <= 2000 {
                    parts.push(format!("[Tool result]: {content}"));
                    continue;
                }
                let mut budget = 2000;
                let head: String = content
                    .chars()
                    .take_while(|c| {
                        budget -= c.len_utf16() as i32;
                        budget >= 0
                    })
                    .collect();
                parts.push(format!(
                    "[Tool result]: {head}\n\n[... {} more characters truncated]",
                    len - 2000
                ));
            }
            _ => {}
        }
    }
    parts.join("\n\n")
}

pub struct Preparation {
    source: String,
    session: String,
    pub tokens_before: u64,
    pub first_kept_entry_id: String,
    pub history_request: Option<Request>,
    pub prefix_request: Option<Request>,
    previous: Option<String>,
    overflow_budget: Option<u64>,
    history_rest: Vec<String>,
    prefix_rest: Vec<String>,
    window: u64,
    read: Vec<String>,
    modified: Vec<String>,
}

fn request(base: &Request, text: String) -> Request {
    Request {
        model: base.model.clone(),
        system: SUMMARIZATION_SYSTEM_PROMPT.into(),
        messages: vec![Message::User {
            text,
            images: vec![],
        }],
        tools: vec![],
        max_output: base.max_output,
        effort: base.effort.clone(),
    }
}

fn prompt_cost(text: &str) -> u64 {
    text.chars()
        .map(|c| if c.is_ascii() { 1u64 } else { 4 })
        .sum::<u64>()
        .div_ceil(4)
}

fn segment_prompt(text: &str, prior: Option<&str>, prefix: bool) -> String {
    let mut input = if prefix {
        format!("# Conversation\n{text}\n\n")
    } else {
        format!("<conversation>\n{text}\n</conversation>\n\n")
    };
    if let Some(previous) = prior {
        input.push_str(&format!(
            "<previous-summary>\n{previous}\n</previous-summary>\n\n"
        ));
    }
    if prefix {
        input.push_str("# Instructions\n");
        input.push_str(TURN_PREFIX_SUMMARIZATION_PROMPT);
    } else if prior.is_some() {
        input.push_str(UPDATE_SUMMARIZATION_PROMPT);
    } else {
        input.push_str(SUMMARIZATION_PROMPT);
    }
    input
}

const MAX_SEGMENTS: usize = 32;

fn segments(
    entries: &[(&str, Message)],
    budget: u64,
    read: &mut BTreeSet<String>,
    changed: &mut BTreeSet<String>,
) -> Result<Vec<String>> {
    let mut chunks = Vec::new();
    let mut text = String::new();
    let mut used = 0u64;
    for entry in entries {
        let part = serialize(std::slice::from_ref(entry), read, changed);
        if part.is_empty() {
            continue;
        }
        let size = prompt_cost(&part) + 1;
        if size > budget {
            return Err(invalid("single message exceeds compaction input budget"));
        }
        if used + size > budget {
            chunks.push(std::mem::take(&mut text));
            if chunks.len() >= MAX_SEGMENTS {
                return Err(invalid("too many compaction segments"));
            }
            used = 0;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&part);
        used += size;
    }
    if !entries.is_empty() {
        chunks.push(text);
    }
    Ok(chunks)
}

pub fn prepare_for_window(
    session: &Session,
    base: &Request,
    trigger: Trigger,
    window: u64,
) -> Result<Option<Preparation>> {
    prepare_inner(session, base, trigger, Settings::for_window(window), window)
}

pub fn prepare(
    session: &Session,
    base: &Request,
    trigger: Trigger,
    settings: Settings,
) -> Result<Option<Preparation>> {
    prepare_inner(session, base, trigger, settings, u64::MAX)
}

fn prepare_inner(
    session: &Session,
    base: &Request,
    trigger: Trigger,
    settings: Settings,
    window: u64,
) -> Result<Option<Preparation>> {
    let branch = session.branch();
    if matches!(
        branch.last().map(|e| &e.body),
        Some(Body::Compaction { .. })
    ) {
        return Ok(None);
    }
    let mut previous = None;
    let mut start = 0;
    let mut read = BTreeSet::new();
    let mut changed = BTreeSet::new();
    let last = branch
        .iter()
        .rposition(|e| matches!(e.body, Body::Compaction { .. }));
    if let Some(Body::Compaction {
        first_kept_entry_id,
        summary,
        extra,
        ..
    }) = last.map(|i| &branch[i].body)
    {
        start = branch
            .iter()
            .position(|e| e.id == *first_kept_entry_id)
            .ok_or_else(|| invalid("missing compaction boundary"))?;
        previous = Some(summary.clone());
        if let Some(details) = extra.get("details") {
            for (key, set) in [("readFiles", &mut read), ("modifiedFiles", &mut changed)] {
                if let Some(items) = details[key].as_array() {
                    set.extend(items.iter().filter_map(|v| v.as_str().map(str::to_owned)));
                }
            }
        }
    }
    let mut tokens = previous.as_deref().map_or(0, |v| units(v).div_ceil(4));
    let mut entries = Vec::new();
    for (index, entry) in branch.iter().enumerate().skip(start) {
        let Body::Message { message } = &entry.body else {
            continue;
        };
        let item = decode_model(message)?;
        let measured = match &item {
            Message::Assistant(reply) if last.is_none_or(|i| index > i) => observed(&reply.usage),
            _ => 0,
        };
        tokens = if measured > 0 {
            measured
        } else {
            tokens.saturating_add(estimate(&item))
        };
        entries.push((entry.id.as_str(), item));
    }
    if let Trigger::Automatic { context_window } = trigger {
        if context_window == 0 || tokens <= context_window.saturating_sub(settings.reserve_tokens) {
            return Ok(None);
        }
    }
    let mut recent = 0;
    let mut cut = 0;
    for (i, (_, m)) in entries.iter().enumerate().rev() {
        let size = estimate(m);
        if size == 0 {
            continue;
        }
        recent += size;
        if recent < settings.keep_recent_tokens {
            continue;
        }
        let valid = |(_, m): &(&str, Message)| !matches!(m, Message::ToolResult { .. });
        cut = entries[i..]
            .iter()
            .position(valid)
            .map(|p| i + p)
            .or_else(|| entries.iter().rposition(valid))
            .unwrap_or(0);
        break;
    }
    if matches!(trigger, Trigger::Overflow) {
        // Keep the active user request and its tool results together on retry.
        let Some(current) = entries
            .iter()
            .rposition(|(_, m)| matches!(m, Message::User { .. }))
        else {
            return Ok(None);
        };
        cut = if cut == 0 { current } else { cut.min(current) };
    }
    if cut == 0 {
        return Ok(None);
    }
    let overflow_budget = if matches!(trigger, Trigger::Overflow) {
        let replaced = entries[..cut].iter().map(|(_, m)| estimate(m)).sum::<u64>()
            + previous.as_deref().map_or(0, |s| units(s).div_ceil(4));
        // Leave room for the summary wrapper and never retry with a larger history.
        if replaced <= 32 {
            return Ok(None);
        }
        Some(replaced - 32)
    } else {
        None
    };
    let history_end = entries[..=cut]
        .iter()
        .rposition(|(_, m)| matches!(m, Message::User { .. }))
        .unwrap_or(cut);
    let output = u64::from(base.max_output).min(window / 8);
    let overhead = prompt_cost(SUMMARIZATION_SYSTEM_PROMPT)
        + prompt_cost(UPDATE_SUMMARIZATION_PROMPT).max(prompt_cost(SUMMARIZATION_PROMPT))
        + 128;
    let previous_size = previous.as_deref().map_or(0, prompt_cost);
    let budget = window.saturating_sub(overhead + output + output.max(previous_size));
    if budget == 0 || output == 0 {
        return Err(invalid("context window too small for compaction"));
    }
    let mut history_rest =
        segments(&entries[..history_end], budget, &mut read, &mut changed)?.into_iter();
    let mut prefix_rest =
        segments(&entries[history_end..cut], budget, &mut read, &mut changed)?.into_iter();
    if history_rest.len() + prefix_rest.len() > MAX_SEGMENTS {
        return Err(invalid("too many compaction segments"));
    }
    let first = |text: String, prior: Option<&str>, prefix: bool| {
        let mut req = request(base, segment_prompt(&text, prior, prefix));
        req.max_output = output as u32;
        req
    };
    let history_request = history_rest
        .next()
        .map(|text| first(text, previous.as_deref(), false));
    let prefix_request = prefix_rest.next().map(|text| first(text, None, true));
    Ok(Some(Preparation {
        source: session
            .leaf()
            .ok_or_else(|| invalid("missing compaction source"))?
            .id
            .clone(),
        session: session.header().id.clone(),
        tokens_before: tokens,
        first_kept_entry_id: entries[cut].0.into(),
        history_request,
        prefix_request,
        previous,
        overflow_budget,
        history_rest: history_rest.collect(),
        prefix_rest: prefix_rest.collect(),
        window,
        read: read.difference(&changed).cloned().collect(),
        modified: changed.into_iter().collect(),
    }))
}

async fn summarize(
    client: &Client,
    mut request: Request,
    rest: Vec<String>,
    prefix: bool,
    window: u64,
    requests: &mut Vec<Usage>,
) -> Result<String> {
    let mut remaining = rest.into_iter();
    loop {
        let Message::User { text, .. } = &request.messages[0] else {
            return Err(invalid("invalid summary request"));
        };
        if prompt_cost(text) + prompt_cost(&request.system) + u64::from(request.max_output) + 64
            > window
        {
            return Err(invalid("summary exceeds compaction context window"));
        }
        let reply = client
            .stream(&request, |_| {})
            .await
            .map_err(Error::other)?;
        requests.push(reply.usage);
        if reply.truncated || !reply.calls.is_empty() || reply.text.trim().is_empty() {
            return Err(invalid("incomplete or invalid compaction response"));
        }
        let Some(next) = remaining.next() else {
            return Ok(reply.text);
        };
        request.messages[0] = Message::User {
            text: segment_prompt(&next, Some(&reply.text), prefix),
            images: Vec::new(),
        };
    }
}

fn combine(a: Usage, b: Usage) -> Usage {
    let add = |x: Option<u64>, y: Option<u64>| x.into_iter().chain(y).reduce(u64::saturating_add);
    Usage {
        input: a.input.zip(b.input).and_then(|(x, y)| x.checked_add(y)),
        output: a.output.zip(b.output).and_then(|(x, y)| x.checked_add(y)),
        cache_read: add(a.cache_read, b.cache_read),
        cache_write: add(a.cache_write, b.cache_write),
        cache_write_1h: add(a.cache_write_1h, b.cache_write_1h),
        reasoning: add(a.reasoning, b.reasoning),
    }
}

pub async fn compact(
    session: &mut Session,
    client: &Client,
    request: &Request,
    trigger: Trigger,
    settings: Settings,
) -> Result<Option<Usage>> {
    let Some(plan) = prepare(session, request, trigger, settings)? else {
        return Ok(None);
    };
    compact_prepared(session, client, plan, crate::new_message_id()?)
        .await
        .map(Some)
}

pub async fn compact_prepared(
    session: &mut Session,
    client: &Client,
    plan: Preparation,
    id: String,
) -> Result<Usage> {
    compact_prepared_tracked(session, client, plan, id, &mut Vec::new()).await
}

pub async fn compact_prepared_tracked(
    session: &mut Session,
    client: &Client,
    plan: Preparation,
    id: String,
    requests: &mut Vec<Usage>,
) -> Result<Usage> {
    if session.leaf().map(|e| e.id.as_str()) != Some(plan.source.as_str())
        || session.header().id != plan.session
    {
        return Err(invalid("stale compaction input"));
    }
    if !id
        .strip_prefix("msg_")
        .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        || session.tree.position(&id).is_ok()
    {
        return Err(invalid("invalid compaction id"));
    }

    let start = requests.len();
    let mut summary = if let Some(req) = plan.history_request {
        summarize(client, req, plan.history_rest, false, plan.window, requests).await?
    } else {
        plan.previous.unwrap_or_else(|| "No prior history.".into())
    };
    if let Some(req) = plan.prefix_request {
        let text = summarize(client, req, plan.prefix_rest, true, plan.window, requests).await?;
        summary.push_str("\n\n---\n\n**Turn Context (split turn):**\n\n");
        summary.push_str(&text);
    }
    let usage = requests[start..]
        .iter()
        .cloned()
        .reduce(combine)
        .unwrap_or_default();
    for (tag, list) in [
        ("read-files", &plan.read),
        ("modified-files", &plan.modified),
    ] {
        if !list.is_empty() {
            summary.push_str(&format!("\n\n<{tag}>\n{}\n</{tag}>", list.join("\n")));
        }
    }
    if plan
        .overflow_budget
        .is_some_and(|limit| units(&summary).div_ceil(4) >= limit)
    {
        return Err(invalid("compaction did not reduce context"));
    }
    let extra = [
        ("usage".into(), json!(usage)),
        (
            "details".into(),
            json!({"readFiles":plan.read,"modifiedFiles":plan.modified}),
        ),
    ]
    .into_iter()
    .collect();
    session.append_with_id(
        Body::Compaction {
            summary,
            first_kept_entry_id: plan.first_kept_entry_id,
            tokens_before: plan.tokens_before,
            extra,
        },
        id,
    )?;
    Ok(usage)
}
