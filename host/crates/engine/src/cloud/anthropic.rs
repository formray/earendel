//! Anthropic's native Messages API (`POST /v1/messages`, `anthropic-version: 2026-10-21`), not its
//! OpenAI-compatible layer, which Anthropic describes as meant to test and compare and not for
//! production (https://platform.claude.com/docs/en/api/openai-sdk).
//!
//! Requests: Ollama's chat (or generate) body becomes a Messages body. System messages are hoisted
//! into `system`; images become base64 `image` blocks; an assistant's tool calls become `tool_use`
//! blocks and the `tool` messages that follow become `tool_result` blocks in a user message, with
//! ids pairing them; consecutive turns of one role are merged, as the API wants roles to
//! alternate. On API version 2026-10-21 `temperature`, `top_p` and `top_k` are refused (400), so no
//! sampling option is sent; thinking is adaptive by default on the Claude 5 models, so no
//! `thinking` field either (`think: false` lowers the effort instead). The model's own replayed
//! thinking is not sent back (Ollama keeps no signature for it).
//!
//! Responses: the server-sent events are turned into the OpenAI-style chunks that
//! [`crate::translate::Stream`] already turns into Ollama frames.

use earendel_i18n::tr;
use serde_json::{json, Map, Value};

pub const VERSION: &str = "2026-10-21";
/// Earendel's conservative Messages API ceiling also applies when the
/// caller omits num_predict. Local context capacity is not an output cap.
pub const MAX_TOKENS: i64 = 64_000;

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn mime_of(b64: &str) -> &'static str {
    match b64.get(..4) {
        Some("/9j/") => "image/jpeg",
        Some("R0lG") => "image/gif",
        Some("UklG") => "image/webp",
        _ => "image/png",
    }
}

fn image_block(img: &Value) -> Result<Value, String> {
    let s = img.as_str().ok_or("images must be base64 strings")?;
    // A data URL keeps its own type.
    if let Some(rest) = s.strip_prefix("data:") {
        let (media, data) = rest.split_once(";base64,").ok_or("unsupported image data URL")?;
        return Ok(json!({"type": "image", "source": {"type": "base64", "media_type": media, "data": data}}));
    }
    Ok(json!({"type": "image", "source": {"type": "base64", "media_type": mime_of(s), "data": s}}))
}

fn push(messages: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut() {
        if last["role"] == role {
            if let Some(content) = last["content"].as_array_mut() {
                content.extend(blocks);
                return;
            }
        }
    }
    messages.push(json!({"role": role, "content": blocks}));
}

/// The Messages body for Ollama's chat `body` (or a generate body turned into one message).
pub fn request(body: &Value, model: &str) -> Result<Value, String> {
    let chat;
    let source = if body["messages"].is_array() {
        body
    } else {
        let mut messages = vec![];
        if let Some(s) = body["system"].as_str().filter(|s| !s.is_empty()) {
            messages.push(json!({"role": "system", "content": s}));
        }
        let mut user = json!({"role": "user", "content": text_of(&body["prompt"])});
        if let Some(images) = body["images"].as_array() {
            user["images"] = Value::Array(images.clone());
        }
        messages.push(user);
        chat = json!({"messages": messages});
        &chat
    };
    let list = source["messages"].as_array().ok_or("messages must be a list")?;
    let mut system: Vec<String> = vec![];
    let mut messages: Vec<Value> = vec![];
    let mut pending: Vec<String> = vec![];
    for (index, m) in list.iter().enumerate() {
        let role = m["role"].as_str().ok_or_else(|| format!("message {index} has no role"))?;
        let content = text_of(&m["content"]);
        match role {
            "system" => {
                if !content.trim().is_empty() {
                    system.push(content);
                }
            }
            "user" => {
                let mut blocks = vec![];
                if let Some(images) = m["images"].as_array() {
                    for img in images {
                        blocks.push(image_block(img)?);
                    }
                }
                if !content.is_empty() {
                    blocks.push(json!({"type": "text", "text": content}));
                }
                push(&mut messages, "user", blocks);
            }
            "assistant" => {
                let mut blocks = vec![];
                if !content.is_empty() {
                    blocks.push(json!({"type": "text", "text": content}));
                }
                if let Some(calls) = m["tool_calls"].as_array().filter(|c| !c.is_empty()) {
                    pending.clear();
                    for (i, c) in calls.iter().enumerate() {
                        let f = &c["function"];
                        let id = c["id"].as_str().filter(|s| id_ok(s)).map(str::to_string).unwrap_or_else(|| format!("call_{index}_{i}"));
                        let input = match &f["arguments"] {
                            Value::String(s) => serde_json::from_str::<Value>(s).ok().filter(Value::is_object).unwrap_or_else(|| json!({})),
                            v @ Value::Object(_) => v.clone(),
                            _ => json!({}),
                        };
                        pending.push(id.clone());
                        blocks.push(json!({"type": "tool_use", "id": id, "name": f["name"].as_str().unwrap_or(""), "input": input}));
                    }
                }
                push(&mut messages, "assistant", blocks);
            }
            "tool" => {
                let id = match m["tool_call_id"].as_str() {
                    Some(id) => {
                        pending.retain(|p| p != id);
                        id.to_string()
                    }
                    None if !pending.is_empty() => pending.remove(0),
                    None => format!("call_{index}"),
                };
                push(&mut messages, "user", vec![json!({"type": "tool_result", "tool_use_id": id, "content": content})]);
            }
            other => return Err(format!("unknown role {other}")),
        }
    }
    // The conversation starts with the person.
    if messages.first().is_some_and(|m| m["role"] != "user") {
        messages.insert(0, json!({"role": "user", "content": [{"type": "text", "text": "."}]}));
    }
    let mut out = Map::new();
    out.insert("model".into(), json!(model));
    let bound = body["options"]["num_predict"].as_f64().filter(|n| *n >= 1.0).map(|n| n as i64).unwrap_or(MAX_TOKENS).min(MAX_TOKENS);
    out.insert("max_tokens".into(), json!(bound));
    out.insert("stream".into(), json!(true));
    let mut system_text = system.join("\n\n");
    let mut output_config = Map::new();
    match &body["format"] {
        schema @ Value::Object(_) => {
            output_config.insert("format".into(), json!({"type": "json_schema", "schema": schema}));
        }
        Value::String(s) if s == "json" => {
            if !system_text.is_empty() {
                system_text.push_str("\n\n");
            }
            system_text.push_str(earendel_i18n::pick("Rispondi solo con un oggetto JSON valido, senza altro testo.", "Answer only with a valid JSON object, with no other text."));
        }
        _ => {}
    }
    if body["think"] == json!(false) {
        output_config.insert("effort".into(), json!("low"));
    }
    if !output_config.is_empty() {
        out.insert("output_config".into(), Value::Object(output_config));
    }
    if !system_text.is_empty() {
        out.insert("system".into(), json!(system_text));
    }
    out.insert("messages".into(), Value::Array(messages));
    if let Some(tools) = body["tools"].as_array().filter(|t| !t.is_empty()) {
        let converted: Vec<Value> = tools
            .iter()
            .filter_map(|t| {
                let f = if t["function"].is_object() { &t["function"] } else { t };
                let name = f["name"].as_str()?;
                let schema = if f["parameters"].is_object() { f["parameters"].clone() } else { json!({"type": "object", "properties": {}}) };
                let mut tool = json!({"name": name, "input_schema": schema});
                if let Some(d) = f["description"].as_str() {
                    tool["description"] = json!(d);
                }
                Some(tool)
            })
            .collect();
        out.insert("tools".into(), Value::Array(converted));
        // The facade's answer-now stop (`answer_now`): the tools stay defined beside the turn's
        // tool_use blocks, and no further call is allowed.
        if body["tool_choice"] == "none" {
            out.insert("tool_choice".into(), json!({"type": "none"}));
        }
    }
    Ok(Value::Object(out))
}

/// Tool ids Anthropic accepts.
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// One stream's state: which content block is which tool call, and the usage seen so far.
#[derive(Default)]
pub struct Events {
    tools: Vec<(u64, usize)>,
    pub input_tokens: u64,
    uncached: u64,
    read: u64,
    written: u64,
    written_hour: u64,
    pub output_tokens: u64,
    pub message_id: String,
    stop: Option<String>,
    pub refused: bool,
}

fn delta(d: Value) -> Value {
    json!({"choices": [{"index": 0, "delta": d}]})
}

impl Events {
    // Message deltas carry cumulative counters, not increments. Each category
    // can be absent, especially on the last event.
    fn update_usage(&mut self, u: &Value) {
        self.uncached = u["input_tokens"].as_u64().unwrap_or(self.uncached);
        self.read = u["cache_read_input_tokens"].as_u64().unwrap_or(self.read);
        self.written = u["cache_creation_input_tokens"].as_u64().unwrap_or(self.written);
        self.written_hour = u["cache_creation"]["ephemeral_1h_input_tokens"].as_u64().unwrap_or(self.written_hour);
        self.input_tokens = self.uncached.saturating_add(self.read).saturating_add(self.written);
        self.output_tokens = u["output_tokens"].as_u64().unwrap_or(self.output_tokens);
    }

    /// https://platform.claude.com/docs/en/about-claude/pricing
    /// The tier uses all context tokens. Reads depend on the model, 5 min writes cost
    /// 1.25x and 1 h writes 2x. An hour write is part of the write total.
    pub fn cost(&self, base: &super::config::ModelPrice) -> f64 {
        let price = base.for_prompt(self.input_tokens);
        let hour = self.written_hour.min(self.written);
        let read_factor = match super::prices::known(super::Provider::Anthropic, &price.id).map(|p| p.id) {
            Some("claude-opus-5-6" | "claude-opus-5-5" | "claude-sonnet-5-6" | "claude-sonnet-5-5") => 0.05,
            _ => 0.1,
        };
        let cached = self.read as f64 * read_factor + (self.written - hour) as f64 * 1.25 + hour as f64 * 2.0;
        price.cost(self.uncached, self.output_tokens) + cached * price.input_per_mtok.unwrap_or_default() / 1e6
    }

    /// One event's `data` as OpenAI-style chunks; `Err` carries the provider's error message.
    pub fn push(&mut self, v: &Value) -> Result<Vec<Value>, String> {
        let mut out = vec![];
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                let m = &v["message"];
                self.message_id = m["id"].as_str().unwrap_or("").to_string();
                self.update_usage(&m["usage"]);
            }
            "content_block_start" => {
                let index = v["index"].as_u64().unwrap_or(0);
                let block = &v["content_block"];
                match block["type"].as_str() {
                    Some("tool_use") => {
                        let k = self.tools.len();
                        self.tools.push((index, k));
                        out.push(delta(json!({"tool_calls": [{"index": k, "id": block["id"], "type": "function",
                            "function": {"name": block["name"].as_str().unwrap_or(""), "arguments": ""}}]})));
                    }
                    Some("text") => {
                        if let Some(t) = block["text"].as_str().filter(|t| !t.is_empty()) {
                            out.push(delta(json!({"content": t})));
                        }
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                let index = v["index"].as_u64().unwrap_or(0);
                let d = &v["delta"];
                match d["type"].as_str() {
                    Some("text_delta") => out.push(delta(json!({"content": d["text"].as_str().unwrap_or("")}))),
                    Some("thinking_delta") => {
                        if let Some(t) = d["thinking"].as_str().filter(|t| !t.is_empty()) {
                            out.push(delta(json!({"reasoning_content": t})));
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(&(_, k)) = self.tools.iter().find(|(i, _)| *i == index) {
                            out.push(delta(json!({"tool_calls": [{"index": k, "function": {"arguments": d["partial_json"].as_str().unwrap_or("")}}]})));
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(r) = v["delta"]["stop_reason"].as_str() {
                    self.stop = Some(r.to_string());
                }
                self.update_usage(&v["usage"]);
            }
            "message_stop" => {
                let finish = match self.stop.as_deref() {
                    Some("tool_use") => "tool_calls",
                    Some("max_tokens") => "length",
                    _ => "stop",
                };
                if self.stop.as_deref() == Some("refusal") {
                    self.refused = true;
                    out.push(delta(json!({"content": tr("\n\n_Il fornitore ha rifiutato questa richiesta._")})));
                }
                out.push(json!({"choices": [{"index": 0, "delta": {}, "finish_reason": finish}],
                                "usage": {"prompt_tokens": self.input_tokens, "completion_tokens": self.output_tokens}}));
            }
            "error" => {
                return Err(v["error"]["message"].as_str().unwrap_or(tr("errore del fornitore")).to_string());
            }
            _ => {}
        }
        Ok(out)
    }

    /// True once `message_stop` arrived (the answer is whole).
    pub fn finished(&self) -> bool {
        self.stop.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_56_and_55_cache_reads_use_the_model_rate_without_changing_writes() {
        let mut events = Events::default();
        events.update_usage(&json!({"input_tokens":100, "cache_read_input_tokens":10000,
            "cache_creation_input_tokens":120, "cache_creation":{"ephemeral_1h_input_tokens":20}, "output_tokens":30}));
        for (model, input, output, read) in [
            ("claude-opus-5-5", 4.0, 20.0, 0.20),
            ("claude-opus-5-6", 4.0, 20.0, 0.20),
            ("claude-sonnet-5-5", 2.0, 10.0, 0.10),
            ("claude-sonnet-5-6", 2.0, 10.0, 0.10),
            ("claude-haiku-5-5", 0.10, 0.50, 0.01),
            ("claude-sonnet-4-6", 3.0, 15.0, 0.30),
        ] {
            let price = crate::cloud::prices::known(crate::cloud::Provider::Anthropic, model).unwrap().price();
            let expected = ((100.0 + 100.0 * 1.25 + 20.0 * 2.0) * input + 10000.0 * read + 30.0 * output) / 1e6;
            assert!((events.cost(&price) - expected).abs() < 1e-12, "{model}");
        }
    }

    #[test]
    fn omitted_and_unbounded_output_use_the_same_messages_limit_as_explicit_limits() {
        // The native chat normally omits num_predict. A local context window
        // of 262144 made Haiku 5.5 reject even a request for a single word.
        let model = "claude-haiku-5-5";
        let chat = json!({"messages": [{"role":"user", "content":"One word"}]});
        assert_eq!(request(&chat, model).unwrap()["max_tokens"], 64_000);
        for n in [-2, -1, 0, 262_144] {
            let body = json!({"prompt":"One word", "options":{"num_predict": n}});
            assert_eq!(request(&body, model).unwrap()["max_tokens"], 64_000, "{n}");
        }
        let small = json!({"prompt":"One word", "options":{"num_predict": 128}});
        assert_eq!(request(&small, model).unwrap()["max_tokens"], 128);
    }

    #[test]
    fn a_generate_body_becomes_one_user_message() {
        let r = request(&json!({"prompt": "ciao", "system": "Sii breve.", "images": ["/9j/abc"]}), "claude-haiku-5-5").unwrap();
        assert_eq!(r["system"], "Sii breve.");
        assert_eq!(r["messages"][0]["content"][0]["source"]["media_type"], "image/jpeg");
        assert_eq!(r["messages"][0]["content"][1], json!({"type": "text", "text": "ciao"}));
    }

    #[test]
    fn tool_results_pair_with_their_calls_in_order() {
        let body = json!({"messages": [
            {"role": "user", "content": "q"},
            {"role": "assistant", "content": "", "tool_calls": [
                {"function": {"name": "a", "arguments": "{\"x\": 1}"}}, {"function": {"name": "b", "arguments": {}}}]},
            {"role": "tool", "content": "ra"}, {"role": "tool", "content": "rb"},
        ]});
        let r = request(&body, "m").unwrap();
        let calls = r["messages"][1]["content"].as_array().unwrap();
        let results = r["messages"][2]["content"].as_array().unwrap();
        assert_eq!(calls[0]["input"], json!({"x": 1}));
        assert_eq!(results[0]["tool_use_id"], calls[0]["id"]);
        assert_eq!(results[1]["tool_use_id"], calls[1]["id"]);
        assert_eq!(r["messages"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn an_assistant_first_conversation_starts_with_the_person() {
        let r = request(&json!({"messages": [{"role": "assistant", "content": "ciao"}, {"role": "user", "content": "ehi"}]}), "m").unwrap();
        assert_eq!(r["messages"][0]["role"], "user");
        assert_eq!(r["messages"][1]["role"], "assistant");
    }

    #[test]
    fn json_without_a_schema_asks_in_the_system_text_and_think_false_lowers_effort() {
        let r = request(&json!({"format": "json", "think": false, "messages": [{"role": "user", "content": "x"}]}), "m").unwrap();
        assert!(r["system"].as_str().unwrap().contains("JSON"));
        assert_eq!(r["output_config"]["effort"], "low");
        assert!(r.get("thinking").is_none() && r.get("temperature").is_none());
    }

    #[test]
    fn a_refusal_says_so_and_ends_the_answer() {
        let mut e = Events::default();
        e.push(&json!({"type": "message_delta", "delta": {"stop_reason": "refusal"}, "usage": {"output_tokens": 0}})).unwrap();
        let out = e.push(&json!({"type": "message_stop"})).unwrap();
        assert!(e.refused);
        assert!(out[0]["choices"][0]["delta"]["content"].as_str().unwrap().contains("rifiutato"));
        assert_eq!(out[1]["choices"][0]["finish_reason"], "stop");
    }

    #[test]
    fn an_error_event_is_an_error() {
        let mut e = Events::default();
        assert_eq!(e.push(&json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})), Err("Overloaded".to_string()));
    }
}
