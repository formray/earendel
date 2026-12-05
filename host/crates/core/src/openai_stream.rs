//! The job's direct wire to the embedded engine (0.5.0, session 4): one `/v1/chat/completions` stream,
//! llama-server's own chunks relayed by the engine facade, decoded into the same reply and metrics as
//! the Ollama wire's [`ChatStream`].
//!
//! The facade relays llama-server's chunks as they are (tool calls as native argument deltas, the
//! reasoning as `reasoning_content`), names the model that answers in each, sends an SSE comment as
//! its heartbeat while llama-server works with nothing to send, and closes every answer with one chunk
//! of its own, `{"choices": [], "earendel": {"done_reason", "reasoning", "stalled"}}`, before
//! `[DONE]`. Only a stream with that closing chunk is an answer (Ollama's `done: true`).
//!
//! Counting, bounds, the live view and repetition are [`ChatStream`]'s own (`absorb`): the two
//! wires cannot drift apart there.

use crate::developer_context::pyobj::{self, PyStr};
use crate::ollama_stream::{code, dict_get, ChatStream, Fail, Sink, INCOMPLETE, MODEL_FAILED, MODEL_INVALID};
use serde_json::{json, Map, Value};

/// The key of the facade's closing chunk.
pub const CLOSING: &str = "earendel";

/// A tool call's arguments as the object the model meant: as written when they parse, else with the raw
/// control characters inside its strings escaped (a model writing a file's lines unescaped), else `None`.
pub fn arguments_value(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text)
        .ok()
        .or_else(|| serde_json::from_str::<Value>(&escape_raw_controls(text)).ok())
        .filter(Value::is_object)
}

/// The arguments sent back to llama-server, which rejects the whole request when one call's arguments
/// do not parse: repaired as [`arguments_value`], else the text kept inside `{"arguments": text}` so the
/// model sees what it wrote.
pub fn arguments_text(text: &str) -> String {
    if serde_json::from_str::<Value>(text).is_ok_and(|v| v.is_object()) {
        return text.to_string();
    }
    match arguments_value(text) {
        Some(v) => v.to_string(),
        None => json!({"arguments": text}).to_string(),
    }
}

/// `text` with control characters inside JSON string literals escaped; outside strings untouched.
fn escape_raw_controls(text: &str) -> String {
    let (mut out, mut in_string, mut escaped) = (String::with_capacity(text.len() + 16), false, false);
    for ch in text.chars() {
        if in_string && !escaped && (ch as u32) < 0x20 {
            match ch {
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c => out.push_str(&format!("\\u{:04x}", c as u32)),
            }
            continue;
        }
        if in_string && escaped {
            escaped = false;
        } else if in_string && ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            in_string = !in_string;
        }
        out.push(ch);
    }
    out
}

/// The `"path"` argument of a tool call whose arguments are still arriving, once its string has ended.
pub fn path_so_far(arguments: &str) -> Option<String> {
    let at = arguments.find("\"path\"")? + 6;
    let rest = arguments[at..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut escaped = false;
    for (i, c) in rest.char_indices() {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => return serde_json::from_str::<String>(&format!("\"{}\"", &rest[..i])).ok(),
            _ => escaped = false,
        }
    }
    None
}

/// The messages of a chat as llama-server's OpenAI endpoint reads them, from the tool loop's shape
/// (Ollama's: `thinking`, tool calls with object arguments, results named by `tool_name`, `images`) or
/// from messages already in OpenAI's shape, which come out unchanged: the host builds the direct wire's
/// messages with it and the engine facade applies it again, so both wires send llama-server the same.
/// Tool results are paired with the last assistant's calls by id, else in order.
pub fn openai_messages(messages: &[Value]) -> Result<Vec<Value>, String> {
    let mut pending = vec![];
    messages.iter().enumerate().map(|(i, m)| openai_message(m, i, &mut pending)).collect()
}

fn mime_of(b64: &str) -> &'static str {
    match b64.get(..4) {
        Some("iVBO") => "image/png",
        Some("/9j/") => "image/jpeg",
        Some("R0lG") => "image/gif",
        Some("UklG") => "image/webp",
        _ => "image/png",
    }
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// One message (see [`openai_messages`]). `pending` holds the ids of the last assistant's tool calls
/// not answered yet.
fn openai_message(m: &Value, index: usize, pending: &mut Vec<String>) -> Result<Value, String> {
    let role = m["role"].as_str().ok_or_else(|| format!("message {index} has no role"))?;
    let mut out = Map::new();
    out.insert("role".into(), json!(role));
    match (m["images"].as_array(), &m["content"]) {
        (Some(images), content) if !images.is_empty() => {
            let mut parts = vec![json!({"type": "text", "text": text_of(content)})];
            for img in images {
                let b64 = img.as_str().ok_or("images must be base64 strings")?;
                let url = if b64.starts_with("data:") { b64.to_string() } else { format!("data:{};base64,{b64}", mime_of(b64)) };
                parts.push(json!({"type": "image_url", "image_url": {"url": url}}));
            }
            out.insert("content".into(), Value::Array(parts));
        }
        // Already OpenAI's parts (text and images).
        (_, Value::Array(parts)) => {
            out.insert("content".into(), Value::Array(parts.clone()));
        }
        (_, content) => {
            out.insert("content".into(), json!(text_of(content)));
        }
    }
    if role == "assistant" {
        if let Some(t) = m["thinking"].as_str().or_else(|| m["reasoning_content"].as_str()).filter(|t| !t.is_empty()) {
            out.insert("reasoning_content".into(), json!(t));
        }
        if let Some(calls) = m["tool_calls"].as_array().filter(|c| !c.is_empty()) {
            pending.clear();
            let mut converted = vec![];
            for (i, c) in calls.iter().enumerate() {
                let f = &c["function"];
                let id = c["id"].as_str().map(str::to_string).unwrap_or_else(|| format!("call_{index}_{i}"));
                let args = match &f["arguments"] {
                    Value::String(s) => arguments_text(s),
                    Value::Null => "{}".into(),
                    v => v.to_string(),
                };
                pending.push(id.clone());
                converted.push(json!({"id": id, "type": "function", "function": {"name": f["name"], "arguments": args}}));
            }
            out.insert("tool_calls".into(), Value::Array(converted));
        }
    }
    if role == "tool" {
        let id = match m["tool_call_id"].as_str() {
            Some(id) => {
                pending.retain(|p| p != id);
                id.to_string()
            }
            None if !pending.is_empty() => pending.remove(0),
            None => format!("call_{index}"),
        };
        out.insert("tool_call_id".into(), json!(id));
        if let Some(name) = m["tool_name"].as_str().or_else(|| m["name"].as_str()) {
            out.insert("name".into(), json!(name));
        }
    }
    Ok(Value::Object(out))
}

/// A tool call put together from its deltas.
#[derive(Debug, Default, Clone)]
pub struct CallDeltas {
    pub id: Option<String>,
    pub name: String,
    pub arguments: String,
    /// Named to the host already (`Sink::call_started`, the facade's `earendel_call`).
    pub announced: bool,
}

impl CallDeltas {
    /// One `tool_calls` delta (llama-server's `server_chat_msg_diff_to_json_oaicompat`) added to `calls`.
    /// Returns the text it added (name and argument pieces).
    pub fn add(calls: &mut Vec<CallDeltas>, deltas: &[Value]) -> String {
        let mut piece = String::new();
        for (n, c) in deltas.iter().enumerate() {
            let i = c["index"].as_u64().map(|i| i as usize).unwrap_or(n);
            while calls.len() <= i {
                calls.push(CallDeltas::default());
            }
            let slot = &mut calls[i];
            if let Some(id) = c["id"].as_str() {
                slot.id = Some(id.into());
            }
            if let Some(name) = c["function"]["name"].as_str() {
                slot.name.push_str(name);
                piece.push_str(name);
            }
            let args = match &c["function"]["arguments"] {
                Value::String(a) => a.clone(),
                Value::Null => String::new(),
                other => other.to_string(),
            };
            slot.arguments.push_str(&args);
            piece.push_str(&args);
        }
        piece
    }

    /// Whether this call can be named now: its name is whole and its path is known, or its arguments
    /// are long enough that no path is coming first.
    pub fn ready_to_announce(&self) -> Option<String> {
        if self.announced || self.name.is_empty() {
            return None;
        }
        match path_so_far(&self.arguments) {
            Some(path) => Some(path),
            None if self.arguments.len() >= 256 => Some(String::new()),
            None => None,
        }
    }

    /// The calls in the host's shape (the Ollama wire's): the arguments parsed when they parse, else
    /// kept as their text.
    pub fn host_shape(calls: &[CallDeltas]) -> Value {
        Value::Array(
            calls
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let args = arguments_value(&c.arguments).unwrap_or_else(|| json!(c.arguments));
                    let mut call = json!({"function": {"index": i, "name": c.name, "arguments": args}});
                    if let Some(id) = &c.id {
                        call["id"] = json!(id);
                    }
                    call
                })
                .collect(),
        )
    }
}

/// The SSE lines of one direct `/v1/chat/completions` turn, decoded into a [`ChatStream`]'s reply.
#[derive(Debug)]
pub struct ChatSse {
    /// The reply as the Ollama wire's decoder holds it: content, reasoning, calls, counts.
    pub base: ChatStream,
    model: String,
    pending: Vec<u8>,
    calls: Vec<CallDeltas>,
    calls_taken: bool,
    /// The bytes of the calls' pieces counted as they arrived.
    calls_counted: usize,
    finish: Option<String>,
    done_seen: bool,
    prompt_n: Option<i64>,
    cached_n: Option<i64>,
    predicted_n: Option<i64>,
    prompt_ms: Option<f64>,
    predicted_ms: Option<f64>,
}

impl ChatSse {
    pub fn new(model: &str, think_budget: Option<f64>, max_plan_bytes: usize) -> Self {
        ChatSse {
            base: ChatStream::new(model, think_budget, max_plan_bytes).counting_written_bytes_only(),
            model: model.to_string(),
            pending: Vec::new(),
            calls: Vec::new(),
            calls_taken: false,
            calls_counted: 0,
            finish: None,
            done_seen: false,
            prompt_n: None,
            cached_n: None,
            predicted_n: None,
            prompt_ms: None,
            predicted_ms: None,
        }
    }

    /// The text is the delivery (no tool offered): only the reasoning is watched for repetition.
    pub fn without_content_check(mut self) -> Self {
        self.base = self.base.without_content_check();
        self
    }

    /// Feed one decoded body piece; its complete lines are decoded at once.
    pub fn feed(&mut self, body: &[u8], elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        self.pending.extend_from_slice(body);
        let mut start = 0;
        while let Some(newline) = self.pending[start..].iter().position(|&b| b == b'\n') {
            let end = start + newline;
            let raw = self.pending[start..end].to_vec();
            start = end + 1;
            if let Err(e) = self.decode_line(&raw, elapsed_ms, sink) {
                self.pending.drain(..start);
                return Err(e);
            }
        }
        self.pending.drain(..start);
        Ok(())
    }

    /// End of body: the last unterminated line, then the facade's closing chunk is required.
    pub fn finish(&mut self, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        if !self.pending.is_empty() {
            let raw = std::mem::take(&mut self.pending);
            self.decode_line(&raw, elapsed_ms, sink)?;
        }
        if self.base.final_frame.is_none() {
            return Err(code(INCOMPLETE));
        }
        Ok(())
    }

    fn decode_line(&mut self, raw: &[u8], elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        let line = crate::ollama_stream::trim_ascii(raw);
        // Blank lines end events; a comment (`:`) is the facade's heartbeat; no other field is used.
        let Some(data) = line.strip_prefix(b"data:") else { return Ok(()) };
        let data = crate::ollama_stream::trim_ascii(data);
        if self.done_seen {
            return Err(code(MODEL_INVALID));
        }
        if data == b"[DONE]" {
            self.done_seen = true;
            return Ok(());
        }
        if self.base.final_frame.is_some() {
            return Err(code(MODEL_INVALID));
        }
        let chunk = pyobj::loads_bytes(data, &pyobj::Loads::default()).map_err(|_| code(MODEL_INVALID))?;
        if !pyobj::is_dict(&chunk) {
            return Err(code(MODEL_INVALID));
        }
        if let Some(error) = dict_get(&chunk, "error") {
            let message = match error {
                Value::Object(m) => m.get("message").cloned().unwrap_or_else(|| error.clone()),
                other => other.clone(),
            };
            self.base.upstream_error = Some(crate::ollama_stream::upstream_error(&message));
            return Err(code(MODEL_FAILED));
        }
        if dict_get(&chunk, "model").is_some_and(|m| m.as_str() != Some(self.model.as_str())) {
            return Err(code(MODEL_INVALID));
        }
        self.take_metrics(&chunk);
        if let Some(closing) = dict_get(&chunk, CLOSING) {
            return self.close(closing, elapsed_ms, sink);
        }
        let choice = match dict_get(&chunk, "choices") {
            Some(Value::Array(choices)) => match choices.first() {
                Some(c) if pyobj::is_dict(c) => c,
                Some(_) => return Err(code(MODEL_INVALID)),
                // The usage chunk (`include_usage`): counts only.
                None => return Ok(()),
            },
            _ => return Err(code(MODEL_INVALID)),
        };
        let delta = dict_get(choice, "delta").unwrap_or(&crate::py::NULL);
        if !delta.is_null() && !pyobj::is_dict(delta) {
            return Err(code(MODEL_INVALID));
        }
        let fragment = text_or_null(dict_get(delta, "content"))?;
        let thinking = text_or_null(dict_get(delta, "reasoning_content"))?;
        if let Some(deltas) = dict_get(delta, "tool_calls") {
            let Value::Array(deltas) = deltas else { return Err(code(MODEL_INVALID)) };
            // A tool call's pieces count as they arrive: a long write_file shows its progress (the chat's
            // live line), and its bound holds before the call ends.
            let piece = CallDeltas::add(&mut self.calls, deltas);
            if !self.calls_taken && !piece.is_empty() {
                self.calls_counted += piece.len();
                self.base.count_call_piece(piece.len(), elapsed_ms, sink)?;
            }
        }
        self.base.absorb(fragment, thinking, Vec::new(), elapsed_ms, sink)?;
        for i in 0..self.calls.len() {
            if let Some(path) = self.calls[i].ready_to_announce() {
                self.calls[i].announced = true;
                let name = self.calls[i].name.clone();
                sink.call_started(&name, &path)?;
            }
        }
        if let Some(reason) = dict_get(choice, "finish_reason").and_then(Value::as_str) {
            self.finish = Some(reason.to_string());
            self.take_calls(elapsed_ms, sink)?;
        }
        Ok(())
    }

    /// The calls written so far become the reply's, once (at the model's finish, or at the close).
    fn take_calls(&mut self, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        if self.calls_taken || self.calls.is_empty() {
            return Ok(());
        }
        self.calls_taken = true;
        let Value::Array(calls) = CallDeltas::host_shape(&self.calls) else { unreachable!() };
        self.base.absorb_counted(PyStr::Plain(""), PyStr::Plain(""), calls, self.calls_counted, elapsed_ms, sink)
    }

    /// The facade's closing chunk: the answer is complete. A stalled server's half-written call is dropped.
    fn close(&mut self, closing: &Value, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        if !pyobj::is_dict(closing) {
            return Err(code(MODEL_INVALID));
        }
        if closing["stalled"] != true {
            self.take_calls(elapsed_ms, sink)?;
        }
        let ns = |ms: Option<f64>| (ms.unwrap_or(0.0) * 1e6) as i64;
        let mut frame = Map::new();
        frame.insert("model".into(), json!(self.model));
        frame.insert("done".into(), json!(true));
        frame.insert("done_reason".into(), closing.get("done_reason").cloned().unwrap_or_else(|| json!("stop")));
        frame.insert("total_duration".into(), closing.get("total_duration").cloned().unwrap_or(json!(0)));
        frame.insert("load_duration".into(), json!(0));
        frame.insert("prompt_eval_count".into(), json!(self.prompt_n.unwrap_or(0)));
        if let Some(cached) = self.cached_n {
            frame.insert("prompt_cached_count".into(), json!(cached));
        }
        frame.insert("prompt_eval_duration".into(), json!(ns(self.prompt_ms)));
        frame.insert("eval_count".into(), json!(self.predicted_n.unwrap_or(0)));
        frame.insert("eval_duration".into(), json!(ns(self.predicted_ms)));
        if let Some(reasoning) = closing.get("reasoning").filter(|r| r.is_object()) {
            frame.insert("earendel_reasoning".into(), reasoning.clone());
        }
        self.base.final_frame = Some(Value::Object(frame));
        Ok(())
    }

    /// llama-server's counts: `timings` first (`prompt_n` is the prompt read now, `cache_n` the prompt
    /// reused); `usage.prompt_tokens` holds both, so it is read only when no `timings` came.
    fn take_metrics(&mut self, v: &Value) {
        let t = &v["timings"];
        if t.is_object() {
            self.prompt_n = t["prompt_n"].as_i64().or(self.prompt_n);
            self.cached_n = t["cache_n"].as_i64().or(self.cached_n);
            self.predicted_n = t["predicted_n"].as_i64().or(self.predicted_n);
            self.prompt_ms = t["prompt_ms"].as_f64().or(self.prompt_ms);
            self.predicted_ms = t["predicted_ms"].as_f64().or(self.predicted_ms);
        }
        let u = &v["usage"];
        if u.is_object() {
            self.prompt_n = self.prompt_n.or(u["prompt_tokens"].as_i64());
            self.predicted_n = self.predicted_n.or(u["completion_tokens"].as_i64());
        }
    }

    /// Why llama-server ended the answer (`stop`, `length`, `tool_calls`), when it said.
    pub fn finish_reason(&self) -> Option<&str> {
        self.finish.as_deref()
    }
}

/// A delta's text: a string, or `null` (llama-server's first chunk: `"content": null`).
fn text_or_null(v: Option<&Value>) -> Result<PyStr<'_>, Fail> {
    match v {
        None | Some(Value::Null) => Ok(PyStr::Plain("")),
        Some(v) => pyobj::py_str(v).ok_or_else(|| code(MODEL_INVALID)),
    }
}

#[cfg(test)]
mod tests;
