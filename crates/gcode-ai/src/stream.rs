use super::{Delta, Error, Protocol, Reply, ToolCall, Usage};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub(crate) fn context_overflow(protocol: Protocol, payload: &Value) -> bool {
    let error = if protocol == Protocol::Responses && payload["type"] == "response.failed" {
        &payload["response"]["error"]
    } else if protocol == Protocol::Responses
        && payload["type"] == "error"
        && payload["error"].is_null()
    {
        payload
    } else {
        &payload["error"]
    };
    match protocol {
        Protocol::Chat | Protocol::Responses => error["code"] == "context_length_exceeded",
        Protocol::Anthropic => {
            if error["type"] != "invalid_request_error" {
                return false;
            }
            let Some((used, limit)) = error["message"]
                .as_str()
                .and_then(|s| s.strip_prefix("prompt is too long: "))
                .and_then(|s| s.strip_suffix(" maximum"))
                .and_then(|s| s.split_once(" tokens > "))
            else {
                return false;
            };
            matches!((used.parse::<u64>(), limit.parse::<u64>()), (Ok(n),Ok(max)) if n>max && max>0)
        }
    }
}

pub(crate) struct Stream {
    interrupted: Option<Arc<Mutex<Vec<Usage>>>>,
    protocol: Protocol,
    reply: Reply,
    items: BTreeMap<u64, Value>,
    arguments: BTreeMap<u64, String>,
    stopped: bool,
    reported_input: Option<u64>,
    reported_write: Option<u64>,
    short_write: Option<u64>,
}

// Cancellation drops the in-flight future without returning an error to the parser.
impl Drop for Stream {
    fn drop(&mut self) {
        if let Some(sink) = self.interrupted.take() {
            sink.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(std::mem::take(&mut self.reply.usage));
        }
    }
}

fn string(v: &Value) -> Result<&str, Error> {
    v.as_str().ok_or(Error::Malformed)
}
fn index(v: &Value) -> Result<u64, Error> {
    v.as_u64().ok_or(Error::Malformed)
}
fn append(v: &mut Value, delta: &str) -> Result<(), Error> {
    if v.is_null() {
        *v = json!("")
    }
    match v {
        Value::String(s) => {
            s.push_str(delta);
            Ok(())
        }
        _ => Err(Error::Malformed),
    }
}
impl Stream {
    pub fn new(protocol: Protocol, interrupted: Option<Arc<Mutex<Vec<Usage>>>>) -> Self {
        Self {
            interrupted,
            protocol,
            reply: Reply::default(),
            items: BTreeMap::new(),
            arguments: BTreeMap::new(),
            stopped: false,
            reported_input: None,
            reported_write: None,
            short_write: None,
        }
    }
    pub fn event(
        &mut self,
        data: &str,
        failed: bool,
        emit: &mut impl FnMut(Delta),
    ) -> Result<bool, Error> {
        if !failed && data == "[DONE]" {
            if self.protocol != Protocol::Chat || !self.stopped {
                return Err(Error::Interrupted);
            }
            return Ok(true);
        }
        let v: Value = serde_json::from_str(data).map_err(|_| {
            if failed {
                Error::Provider
            } else {
                Error::Malformed
            }
        })?;
        let usage = match self.protocol {
            Protocol::Responses if v["response"]["usage"].is_object() => &v["response"]["usage"],
            Protocol::Anthropic if v["type"] == "message_start" => &v["message"]["usage"],
            _ => &v["usage"],
        };
        if usage.is_object() {
            self.count(usage);
            if self.protocol == Protocol::Anthropic && v["type"] == "message_start" {
                self.reply.usage.output = None;
            }
        }
        if (failed
            || !v["error"].is_null()
            || matches!(v["type"].as_str(), Some("error" | "response.failed")))
            && context_overflow(self.protocol, &v)
        {
            return Err(Error::ContextOverflow);
        }
        if failed || !v["error"].is_null() || v["type"] == "error" {
            return Err(Error::Provider);
        }
        match self.protocol {
            Protocol::Chat => self.chat(&v, emit),
            Protocol::Responses => self.responses(&v, emit),
            Protocol::Anthropic => self.anthropic(&v, emit),
        }
    }
    fn count(&mut self, v: &Value) {
        let u = &mut self.reply.usage;
        let (input, output) = if self.protocol == Protocol::Chat {
            ("prompt_tokens", "completion_tokens")
        } else {
            ("input_tokens", "output_tokens")
        };
        let details = &v[format!("{input}_details")];
        u.cache_read = match self.protocol {
            Protocol::Chat => details["cached_tokens"]
                .as_u64()
                .or(v["prompt_cache_hit_tokens"].as_u64())
                .or(v["cached_tokens"].as_u64())
                .or(v["cache_read_input_tokens"].as_u64()),
            _ => v["cache_read_input_tokens"]
                .as_u64()
                .or(details["cached_tokens"].as_u64()),
        }
        .or(u.cache_read);
        self.reported_write = v["cache_creation_input_tokens"]
            .as_u64()
            .or(details["cache_write_tokens"].as_u64())
            .or(self.reported_write);
        u.cache_write = self.reported_write;
        if self.protocol == Protocol::Anthropic {
            let creation = &v["cache_creation"];
            u.cache_write_1h = creation["ephemeral_1h_input_tokens"]
                .as_u64()
                .or(u.cache_write_1h);
            self.short_write = creation["ephemeral_5m_input_tokens"]
                .as_u64()
                .or(self.short_write);
            if self.reported_write.is_none() {
                u.cache_write = match (self.short_write, u.cache_write_1h) {
                    (Some(short), Some(long)) => short.checked_add(long),
                    (short, long) => short.or(long),
                };
            }
        }
        self.reported_input = v[input].as_u64().or(self.reported_input);
        if let Some(n) = self.reported_input {
            u.input = if self.protocol == Protocol::Anthropic {
                Some(n)
            } else {
                n.checked_sub(u.cache_read.unwrap_or_default())
                    .and_then(|n| n.checked_sub(u.cache_write.unwrap_or_default()))
            };
        }
        u.output = v[output].as_u64().or(u.output);
        u.reasoning = v[format!("{output}_details")]["reasoning_tokens"]
            .as_u64()
            .or(v["reasoning_tokens"].as_u64())
            .or(u.reasoning);
    }
    fn text(&mut self, text: &str, thinking: bool, emit: &mut impl FnMut(Delta)) {
        if text.is_empty() {
            return;
        }
        if thinking {
            self.reply.thinking.push_str(text);
            emit(Delta::Thinking(text.to_string()))
        } else {
            self.reply.text.push_str(text);
            emit(Delta::Text(text.to_string()))
        }
    }
    fn argument(&mut self, index: u64, fragment: &str, emit: &mut impl FnMut(Delta)) {
        self.arguments.entry(index).or_default().push_str(fragment);
        if !fragment.is_empty() {
            emit(Delta::Arguments {
                index,
                fragment: fragment.to_string(),
            })
        }
    }
    fn chat(&mut self, v: &Value, emit: &mut impl FnMut(Delta)) -> Result<bool, Error> {
        let c = &v["choices"][0];
        let d = &c["delta"];
        if let Some(text) = d["content"].as_str() {
            self.text(text, false, emit)
        }
        if let Some(text) = d["reasoning_content"]
            .as_str()
            .or(d["reasoning"].as_str())
            .or(d["reasoning_text"].as_str())
        {
            self.text(text, true, emit)
        }
        if let Some(calls) = d["tool_calls"].as_array() {
            for call in calls {
                let i = index(&call["index"])?;
                let item = self
                    .items
                    .entry(i)
                    .or_insert_with(|| json!({"type":"tool_use"}));
                if let Some(id) = call["id"].as_str() {
                    item["id"] = json!(id)
                }
                let f = &call["function"];
                if let Some(name) = f["name"].as_str() {
                    append(&mut item["name"], name)?
                }
                if let Some(args) = f["arguments"].as_str() {
                    self.argument(i, args, emit)
                }
            }
        }
        match c["finish_reason"].as_str() {
            Some("length") => {
                self.stopped = true;
                self.reply.truncated = true
            }
            Some("stop" | "end" | "tool_calls") => self.stopped = true,
            Some(_) => return Err(Error::Provider),
            None => {}
        }
        Ok(false)
    }
    fn responses(&mut self, v: &Value, emit: &mut impl FnMut(Delta)) -> Result<bool, Error> {
        match string(&v["type"])? {
            "response.output_text.delta" | "response.refusal.delta" => {
                self.text(string(&v["delta"])?, false, emit)
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                self.text(string(&v["delta"])?, true, emit)
            }
            "response.output_item.added" | "response.output_item.done" => {
                let i = index(&v["output_index"])?;
                self.items.insert(i, v["item"].clone());
            }
            "response.function_call_arguments.delta" => {
                self.argument(index(&v["output_index"])?, string(&v["delta"])?, emit)
            }
            "response.function_call_arguments.done" => {
                self.arguments.insert(
                    index(&v["output_index"])?,
                    string(&v["arguments"])?.to_string(),
                );
            }
            "response.failed" | "response.cancelled" => return Err(Error::Provider),
            "response.completed" | "response.incomplete" => {
                let response = &v["response"];
                if !response.is_object()
                    || !response["error"].is_null()
                    || !matches!(
                        response["status"].as_str(),
                        None | Some("completed" | "incomplete")
                    )
                {
                    return Err(Error::Provider);
                }
                self.reply.truncated =
                    v["type"] == "response.incomplete" || response["status"] == "incomplete";
                if self.reply.truncated
                    && response["incomplete_details"]["reason"] != "max_output_tokens"
                {
                    return Err(Error::Provider);
                }
                if let Some(output) = response["output"].as_array() {
                    for (i, item) in output.iter().enumerate() {
                        self.items.insert(i as u64, item.clone());
                    }
                }
                if self.reply.thinking.is_empty() {
                    let thinking: String = self
                        .items
                        .values()
                        .filter(|item| item["type"] == "reasoning")
                        .filter_map(|item| item["summary"].as_array())
                        .flatten()
                        .filter_map(|part| part["text"].as_str())
                        .collect();
                    self.text(&thinking, true, emit);
                }
                if self.reply.text.is_empty() {
                    let text: String = self
                        .items
                        .values()
                        .filter(|item| item["type"] == "message")
                        .filter_map(|item| item["content"].as_array())
                        .flatten()
                        .filter_map(|part| part["text"].as_str().or(part["refusal"].as_str()))
                        .collect();
                    self.text(&text, false, emit);
                }
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }
    fn anthropic(&mut self, v: &Value, emit: &mut impl FnMut(Delta)) -> Result<bool, Error> {
        match string(&v["type"])? {
            "content_block_start" => {
                let i = index(&v["index"])?;
                let block = &v["content_block"];
                if let Some(t) = block["text"].as_str() {
                    self.text(t, false, emit)
                }
                if let Some(t) = block["thinking"].as_str() {
                    self.text(t, true, emit)
                }
                self.items.insert(i, block.clone());
            }
            "content_block_delta" => {
                let i = index(&v["index"])?;
                let item = self.items.get_mut(&i).ok_or(Error::Malformed)?;
                let d = &v["delta"];
                match string(&d["type"])? {
                    "text_delta" => {
                        let t = string(&d["text"])?;
                        append(&mut item["text"], t)?;
                        self.text(t, false, emit)
                    }
                    "thinking_delta" => {
                        let t = string(&d["thinking"])?;
                        append(&mut item["thinking"], t)?;
                        self.text(t, true, emit)
                    }
                    "signature_delta" => append(&mut item["signature"], string(&d["signature"])?)?,
                    "input_json_delta" => self.argument(i, string(&d["partial_json"])?, emit),
                    _ => {}
                }
            }
            "message_delta" => match v["delta"]["stop_reason"].as_str() {
                Some("max_tokens" | "model_context_window_exceeded") => {
                    self.reply.truncated = true;
                    self.stopped = true;
                }
                Some("end_turn" | "stop_sequence" | "pause_turn" | "tool_use") => {
                    self.stopped = true
                }
                Some(_) => return Err(Error::Provider),
                None => {}
            },
            "message_stop" => {
                return if self.stopped {
                    Ok(true)
                } else {
                    Err(Error::Interrupted)
                }
            }
            _ => {}
        }
        Ok(false)
    }
    pub fn finish(mut self) -> Result<Reply, Error> {
        let mut blocks = Vec::new();
        for (i, mut item) in std::mem::take(&mut self.items) {
            let function = item["type"] == "function_call";
            if function || item["type"] == "tool_use" {
                let raw = self.arguments.remove(&i).filter(|v| !v.is_empty());
                let final_args = item["arguments"].as_str().filter(|v| !v.is_empty());
                let args = match final_args.or(raw.as_deref()) {
                    Some(s) => serde_json::from_str(s).map_err(|_| Error::Malformed)?,
                    None => item["input"].clone(),
                };
                let id = string(&item[if function { "call_id" } else { "id" }])?.to_string();
                let name = string(&item["name"])?.to_string();
                if self.reply.truncated
                    || !args.is_object()
                    || id.is_empty()
                    || name.is_empty()
                    || self.reply.calls.iter().any(|c| c.id == id)
                {
                    return Err(Error::Malformed);
                }
                if function {
                    item["arguments"] = json!(args.to_string())
                } else {
                    item["input"] = args.clone()
                }
                self.reply.calls.push(ToolCall {
                    id,
                    name,
                    arguments: args,
                });
            }
            if self.protocol != Protocol::Chat {
                blocks.push(item)
            }
        }
        if !self.arguments.is_empty() {
            return Err(Error::Malformed);
        }
        if self.reply.text.is_empty()
            && self.reply.thinking.is_empty()
            && self.reply.calls.is_empty()
            && !self.reply.truncated
        {
            return Err(Error::Malformed);
        }
        self.reply.replay = Some((self.protocol, blocks));
        self.interrupted = None;
        Ok(std::mem::take(&mut self.reply))
    }
}
