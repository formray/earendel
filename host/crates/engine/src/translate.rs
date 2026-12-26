//! Ollama's `/api/chat`, `/api/generate` and `/api/embed` over llama-server's OpenAI-compatible
//! `/v1/chat/completions` and `/v1/embeddings`.
//!
//! Requests: messages keep their roles; `images` become `image_url` parts (data URLs); an
//! assistant's `thinking` becomes `reasoning_content` and its `tool_calls` carry the arguments as
//! the JSON string OpenAI expects, with ids the following `tool` messages answer; `think` becomes
//! the template's `enable_thinking`, and `preserve_thinking` keeps earlier turns' reasoning in the
//! prompt (so each prompt is a prefix of the next); `format` becomes `response_format`; `options` override the
//! model's Modelfile params, which are the sampling defaults exactly as in Ollama. `num_ctx` is
//! not a request field here: the loaded model's preset fixes the actual context window.
//!
//! Responses: `reasoning_content` deltas become `message.thinking`, content deltas
//! `message.content`; tool calls are collected and sent once, complete, with object arguments
//! (Ollama emits a call only when it is complete); the last frame is `done: true` with Ollama's
//! counts and durations (nanoseconds) from llama-server's `timings` and `usage`.

use earendel_core::openai_stream::CallDeltas;
use earendel_core::thinking::{self, Applied, Control};
use serde_json::{json, Map, Value};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// The sampling options passed through by name (llama-server reads them on the OpenAI endpoint).
const SAMPLING: [&str; 14] = [
    "temperature",
    "top_p",
    "top_k",
    "min_p",
    "typical_p",
    "repeat_penalty",
    "repeat_last_n",
    "presence_penalty",
    "frequency_penalty",
    "seed",
    "stop",
    "mirostat",
    "mirostat_tau",
    "mirostat_eta",
];

/// RFC 3339 UTC with nanoseconds, as Ollama's `created_at`.
pub fn now_rfc3339() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    rfc3339(d.as_secs() as i64, d.subsec_nanos())
}

pub fn rfc3339(secs: i64, nanos: u32) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{nanos:09}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Every answer is bounded (2026-10-30, task 28804: Heavy generated 78,000 tokens for 38 minutes
/// on a chat request that set none; llama-server runs with context shift, so without a bound a loop
/// never ends). Founder, 2026-11-29: the bound is the model's maximum, not a smaller number of ours:
/// the context it is served with (the facade lowers this to the level's `ctx`). A caller's own bound
/// is kept up to it. Thinking has no cap of ours: a caller's own (the host's internal calls) is kept.
pub const MAX_OUTPUT_TOKENS: i64 = crate::catalog::NATIVE_CTX as i64;
pub const DEFAULT_OUTPUT_TOKENS: i64 = MAX_OUTPUT_TOKENS;

/// The caller's own output bound (`num_predict` > 0), from its options or the model's params.
fn caller_bound(body: &Value, defaults: &Map<String, Value>) -> Option<i64> {
    let options = body["options"].as_object();
    let predict = options.and_then(|o| o.get("num_predict")).or_else(|| defaults.get("num_predict"));
    predict.and_then(Value::as_f64).filter(|n| *n >= 1.0).map(|n| n.min(MAX_OUTPUT_TOKENS as f64) as i64)
}

/// True when the facade, not the caller, bounds this answer (then a cut answer says so).
pub fn default_cap(body: &Value, defaults: &Map<String, Value>) -> bool {
    caller_bound(body, defaults).is_none()
}

/// An OpenAI-style request passed through: bounded like the Ollama ones. True when the facade set
/// the bound (the caller gave none).
pub fn bound_openai(v: &mut Value) -> bool {
    let keys = ["max_tokens", "max_completion_tokens", "n_predict"];
    let given = keys.iter().filter_map(|k| v[*k].as_f64()).find(|n| *n >= 1.0);
    for k in keys {
        if let Some(map) = v.as_object_mut() {
            map.remove(k);
        }
    }
    v["max_tokens"] = json!(given.map_or(DEFAULT_OUTPUT_TOKENS, |n| n.min(MAX_OUTPUT_TOKENS as f64) as i64));
    given.is_none()
}

/// Ollama's options merged over the model's params, as OpenAI fields.
fn sampling(out: &mut Map<String, Value>, body: &Value, defaults: &Map<String, Value>) -> Result<(), String> {
    let options = match &body["options"] {
        Value::Object(o) => o.clone(),
        Value::Null => Map::new(),
        _ => return Err("options must be an object".into()),
    };
    for key in SAMPLING {
        if let Some(v) = options.get(key).or_else(|| defaults.get(key)) {
            if !v.is_null() {
                out.insert(key.into(), v.clone());
            }
        }
    }
    // A cap on the thinking the caller set itself (the host's own internal calls).
    for key in ["thinking_budget_tokens", "reasoning_budget_message"] {
        if let Some(v) = options.get(key).filter(|v| !v.is_null()) {
            out.insert(key.into(), v.clone());
        }
    }
    match caller_bound(body, defaults) {
        Some(n) => {
            out.insert("max_tokens".into(), json!(n));
        }
        None => {
            out.insert("max_tokens".into(), json!(DEFAULT_OUTPUT_TOKENS));
        }
    }
    Ok(())
}

/// The reasoning an effort template with a floor (Inkling 2 Mini) gets on the router's compact call, measured
/// live on b12977 (run13, 2026-12-09): 64 gave the route in 88-111 tokens; 0 and 1 ran to the cap, none took 772.
pub const EFFORT_ROUTE_THINKING: u64 = 64;

/// The host's compact classification call and its primer share this schema name in the slot cache.
pub(crate) const ROUTE_SCHEMA: &str = "earendel_route";

fn compact_route(body: &Value) -> bool {
    body["options"]["earendel_internal"] == true && body["think"] == false && body["format"].is_object()
}

fn common(out: &mut Map<String, Value>, body: &Value, defaults: &Map<String, Value>, router_model: &str, control: Control) -> Result<Applied, String> {
    out.insert("model".into(), json!(router_model));
    let stream = body["stream"].as_bool().unwrap_or(true);
    out.insert("stream".into(), json!(stream));
    if stream {
        out.insert("stream_options".into(), json!({"include_usage": true}));
    }
    // Qwen 3.5/3.6 templates drop the reasoning of every assistant turn before the last user
    // message unless `preserve_thinking` is set: the next question would lose what the model
    // worked out, and the prompt would stop matching the cached one at the first answer.
    let mut kwargs = Map::new();
    kwargs.insert("preserve_thinking".into(), json!(true));
    // Templates that read the effort instead (Inkling 2: `reasoning_effort`, default 0.9, "none"
    // off) get it as a template variable too; Qwen's ignore it.
    // Known cost (lavori-veloci 2026-11-24): Inkling 2 writes the effort before the first user
    // message and Qwen3.8 drops its reasoning line from the first system message when
    // `enable_thinking` is false, so switching reasoning within a conversation re-reads the prompt.
    // Stopping reasoning in the sampler instead was measured unreliable on llama.cpp b12649 for
    // Inkling 2 Mini Q8_0 (budgets 0, 8 and 16 ran to the output cap with no answer; 1 and 64 did
    // not): the template switch stays, the only one that turns reasoning off for every family.
    // What this template reads (earendel_core::thinking): only that is sent, and the level that
    // holds is reported back.
    let cap = body["options"]["thinking_budget_tokens"].as_u64().or_else(|| body["thinking_budget_tokens"].as_u64());
    let applied = thinking::apply(control, &body["think"], cap);
    kwargs.extend(applied.vars.clone());
    if let Some(effort) = &applied.effort {
        out.insert("reasoning_effort".into(), json!(effort));
    }
    out.insert("chat_template_kwargs".into(), Value::Object(kwargs));
    // Reuse the slot's cached prefix (llama-server's default, stated so it cannot drift).
    out.insert("cache_prompt".into(), json!(true));
    match &body["format"] {
        Value::String(s) if s == "json" => {
            out.insert("response_format".into(), json!({"type": "json_object"}));
        }
        schema @ Value::Object(_) => {
            out.insert("response_format".into(), json!({"type": "json_schema", "json_schema": {"name": if compact_route(body) { ROUTE_SCHEMA } else { "response" }, "schema": schema, "strict": true}}));
        }
        Value::Null => {}
        Value::String(s) if s.is_empty() => {}
        other => return Err(format!("invalid format: {other}")),
    }
    sampling(out, body, defaults)?;
    // Inkling can still reason at «none», including in an answer-prefilled schema call.
    // Reserve its measured allowance for live decisions. Idle schema primers stay short.
    if let (Control::Effort { off_floor, .. }, Some(bound)) = (control, caller_bound(body, defaults)) {
        if applied.level == thinking::OFF && off_floor > 0 && (!compact_route(body) || crate::facade::selected_router(body)) {
            out.insert("max_tokens".into(), json!((bound + i64::from(off_floor)).min(MAX_OUTPUT_TOKENS)));
        }
    }
    // The level's cap holds over the caller's looser one; none when thinking is off.
    match applied.tokens {
        Some(tokens) if applied.level != thinking::OFF => {
            out.insert("thinking_budget_tokens".into(), json!(tokens));
        }
        _ if applied.level == thinking::OFF => {
            // The router's zero (rc.13, for Gemma 4 E4B under a schema) is not Inkling's: its sampler at 0 (and 1)
            // runs to the cap with no answer, and with no budget it reasoned 772 tokens before the JSON (run13,
            // b12977, the router's real prompt). At 64 it gave the route in 88-111 tokens.
            let effort_floor = matches!(control, Control::Effort { off_floor: 1.., .. });
            let zero = body["options"]["thinking_budget_tokens"].as_u64() == Some(0);
            if zero && effort_floor && compact_route(body) {
                out.insert("thinking_budget_tokens".into(), json!(EFFORT_ROUTE_THINKING));
            } else if !body["options"]["thinking_budget_tokens"].is_u64() {
                out.remove("thinking_budget_tokens");
            }
        }
        _ => {}
    }
    Ok(applied)
}

/// The mark [`envelope_of_openai`] leaves on a direct-wire request: the facade answers it with
/// llama-server's own chunks ([`SseRelay`]) instead of Ollama's frames.
pub const DIRECT_WIRE: &str = "earendel_wire";

/// A job's direct-wire request (`/v1/chat/completions`: OpenAI's chat body, the job's marks and controls
/// beside it) as the envelope the facade's admission reads, which [`chat_request_with`] turns into
/// llama-server's request: the same one the Ollama wire's body gives. Messages and tools stay as they
/// are (already OpenAI's); the bound, the sampling, the window and the schema go where Ollama keeps
/// them (`options`, `format`).
pub fn envelope_of_openai(body: &Value) -> Result<Value, String> {
    let Value::Object(input) = body else { return Err("the request must be a JSON object".into()) };
    let mut out = input.clone();
    let mut options = match out.remove("options") {
        Some(Value::Object(o)) => o,
        None | Some(Value::Null) => Map::new(),
        Some(_) => return Err("options must be an object".into()),
    };
    if let Some(ctx) = out.remove("num_ctx") {
        options.insert("num_ctx".into(), ctx);
    }
    let bound = ["max_tokens", "max_completion_tokens"].iter().filter_map(|k| out.remove(*k)).find(|v| !v.is_null());
    if let Some(n) = bound {
        options.insert("num_predict".into(), n);
    }
    for key in SAMPLING {
        if let Some(v) = out.remove(key) {
            options.insert(key.into(), v);
        }
    }
    match out.remove("response_format") {
        None | Some(Value::Null) => {}
        Some(f) if f["type"] == "json_object" => {
            out.insert("format".into(), json!("json"));
        }
        Some(f) if f["type"] == "json_schema" && f["json_schema"]["schema"].is_object() => {
            out.insert("format".into(), f["json_schema"]["schema"].clone());
        }
        Some(f) if f["type"] == "text" => {}
        Some(f) => return Err(format!("invalid response_format: {f}")),
    }
    out.insert("options".into(), Value::Object(options));
    out.insert(DIRECT_WIRE.into(), json!("direct"));
    Ok(Value::Object(out))
}

pub fn chat_request(body: &Value, defaults: &Map<String, Value>, router_model: &str) -> Result<Value, String> {
    chat_request_with(body, defaults, router_model, Control::Unknown).map(|(v, _)| v)
}

/// [`chat_request`] for a model whose template's reasoning control is known (`control`), with the
/// level the request runs at.
pub fn chat_request_with(body: &Value, defaults: &Map<String, Value>, router_model: &str, control: Control) -> Result<(Value, Applied), String> {
    let messages = body["messages"].as_array().ok_or("messages must be a list")?;
    let mut out = Map::new();
    let applied = common(&mut out, body, defaults, router_model, control)?;
    // Optional per-chat budget from the developer job. Existing explicit sampling
    // options take precedence over this portable envelope field.
    if let Some(tokens) = body["thinking_budget_tokens"].as_u64() {
        // An effort template with a measured reasoning floor still emits reasoning at "none".
        // Forcing its sampler to zero can exhaust max_tokens before the first content byte.
        let template_handles_off = tokens == 0 && applied.level == thinking::OFF && matches!(control, Control::Effort { off_floor: 1.., .. });
        if !template_handles_off && body["options"].get("thinking_budget_tokens").is_none() && !out.contains_key("thinking_budget_tokens") {
            out.insert("thinking_budget_tokens".into(), json!(tokens));
        }
    }
    let mut converted = earendel_core::openai_stream::openai_messages(messages)?;
    // Inkling's b12649 schema grammar permits any number of thinking blocks before the
    // structured answer. Continuing in its content channel puts the grammar directly at the
    // JSON value. The empty prefix leaves the entire JSON object in the response.
    let job_brief = body[earendel_job::ollama::JOB_MARK] == true && body["think"] == false
        && (&body["format"] == earendel_job::developer_brief::brief_schema()
            || &body["format"] == earendel_job::developer_brief::check_schema());
    if (compact_route(body) || job_brief) && matches!(control, Control::Effort { off_floor: 1.., .. }) {
        converted.push(json!({"role":"assistant","content":""}));
        out.insert("add_generation_prompt".into(), json!(false));
        out.insert("continue_final_message".into(), json!("content"));
    }
    out.insert("messages".into(), Value::Array(converted));
    if let Some(tools) = body["tools"].as_array().filter(|t| !t.is_empty()) {
        out.insert("tools".into(), Value::Array(tools.clone()));
        // The facade's answer-now stop for a cloud model (`answer_now`): no further call.
        if body["tool_choice"] == "none" {
            out.insert("tool_choice".into(), json!("none"));
        }
    }
    Ok((Value::Object(out), applied))
}

/// `/api/generate` with a prompt: the model's template applies, as in Ollama (no `raw`).
pub fn generate_request(body: &Value, defaults: &Map<String, Value>, router_model: &str) -> Result<Value, String> {
    generate_request_with(body, defaults, router_model, Control::Unknown).map(|(v, _)| v)
}

/// [`generate_request`] with the template's reasoning control, as [`chat_request_with`].
pub fn generate_request_with(body: &Value, defaults: &Map<String, Value>, router_model: &str, control: Control) -> Result<(Value, Applied), String> {
    let mut messages = vec![];
    if let Some(s) = body["system"].as_str().filter(|s| !s.is_empty()) {
        messages.push(json!({"role": "system", "content": s}));
    }
    let mut user = json!({"role": "user", "content": text_of(&body["prompt"])});
    if let Some(images) = body["images"].as_array() {
        user["images"] = Value::Array(images.clone());
    }
    messages.push(user);
    let mut b = body.clone();
    b["messages"] = Value::Array(messages);
    let (mut out, applied) = chat_request_with(&b, defaults, router_model, control)?;
    // The setup probe's 16 tokens include reasoning. With mandatory effort
    // Muse Q8 produced no answer at 16, then stopped at 33 with room for 256.
    // Only the internal probe may grow. Keep normal callers' exact bounds.
    if body["think"] == false && crate::facade::readiness_probe(body)
        && applied.level != thinking::OFF && applied.effort.is_some()
        && out["max_tokens"].as_i64().is_some_and(|n| n < 256)
    {
        out["max_tokens"] = json!(256);
    }
    Ok((out, applied))
}

pub fn embed_request(body: &Value, router_model: &str) -> Result<Value, String> {
    let input = match (&body["input"], &body["prompt"]) {
        (Value::String(s), _) => vec![json!(s)],
        (Value::Array(items), _) => items.clone(),
        (Value::Null, Value::String(s)) => vec![json!(s)],
        _ => return Err("input must be a string or a list of strings".into()),
    };
    Ok(json!({"model": router_model, "input": input, "encoding_format": "float"}))
}

/// `/api/embed` (`legacy` false) or `/api/embeddings` (`legacy` true).
pub fn embed_response(up: &Value, model: &str, legacy: bool) -> Value {
    let mut data: Vec<&Value> = up["data"].as_array().map(|d| d.iter().collect()).unwrap_or_default();
    data.sort_by_key(|d| d["index"].as_u64().unwrap_or(0));
    let vectors: Vec<Value> = data.iter().map(|d| d["embedding"].clone()).collect();
    if legacy {
        return json!({"embedding": vectors.first().cloned().unwrap_or(json!([]))});
    }
    json!({"model": model, "embeddings": vectors, "prompt_eval_count": up["usage"]["prompt_tokens"].as_i64().unwrap_or(0)})
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Chat,
    Generate,
}

/// An OpenAI-style stream (`/v1/chat/completions` or `/v1/completions`) gathered into the whole answer
/// its caller asked for: the facade streams every answer from llama-server, so a server still working is
/// never taken for a stuck one (founder, 2026-11-29).
#[derive(Default)]
pub struct OpenAiGather {
    head: Map<String, Value>,
    chat: bool,
    choices: Vec<GatheredChoice>,
    usage: Option<Value>,
    timings: Option<Value>,
}

#[derive(Default)]
struct GatheredChoice {
    role: Option<String>,
    content: String,
    reasoning: String,
    text: String,
    calls: Vec<(Option<String>, String, String)>,
    finish: Option<Value>,
}

impl OpenAiGather {
    /// One parsed `data:` object of the stream.
    pub fn push(&mut self, v: &Value) {
        for key in ["id", "created", "model", "system_fingerprint"] {
            if let Some(x) = v.get(key).filter(|x| !x.is_null()) {
                self.head.entry(key.to_string()).or_insert_with(|| x.clone());
            }
        }
        if v["usage"].is_object() {
            self.usage = Some(v["usage"].clone());
        }
        if v["timings"].is_object() {
            self.timings = Some(v["timings"].clone());
        }
        for (n, c) in v["choices"].as_array().into_iter().flatten().enumerate() {
            let i = c["index"].as_u64().map_or(n, |i| i as usize);
            while self.choices.len() <= i {
                self.choices.push(GatheredChoice::default());
            }
            let choice = &mut self.choices[i];
            let delta = &c["delta"];
            if delta.is_object() {
                self.chat = true;
                if let Some(r) = delta["role"].as_str() {
                    choice.role = Some(r.into());
                }
                choice.content.push_str(delta["content"].as_str().unwrap_or(""));
                choice.reasoning.push_str(delta["reasoning_content"].as_str().unwrap_or(""));
                for (m, call) in delta["tool_calls"].as_array().into_iter().flatten().enumerate() {
                    let k = call["index"].as_u64().map_or(m, |k| k as usize);
                    while choice.calls.len() <= k {
                        choice.calls.push((None, String::new(), String::new()));
                    }
                    let slot = &mut choice.calls[k];
                    if let Some(id) = call["id"].as_str() {
                        slot.0 = Some(id.into());
                    }
                    slot.1.push_str(call["function"]["name"].as_str().unwrap_or(""));
                    slot.2.push_str(call["function"]["arguments"].as_str().unwrap_or(""));
                }
            }
            choice.text.push_str(c["text"].as_str().unwrap_or(""));
            if !c["finish_reason"].is_null() {
                choice.finish = Some(c["finish_reason"].clone());
            }
        }
    }

    /// Whether any choice arrived (a stream with none is not an empty answer).
    pub fn answered(&self) -> bool {
        !self.choices.is_empty()
    }

    /// Every choice ended with a `finish_reason` (a stream that closed without one was cut short).
    pub fn finished(&self) -> bool {
        self.choices.iter().all(|c| c.finish.is_some())
    }

    /// The whole answer, as the server would have sent it without `stream`.
    pub fn response(&self) -> Value {
        let mut out = self.head.clone();
        out.insert("object".into(), json!(if self.chat { "chat.completion" } else { "text_completion" }));
        let choices: Vec<Value> = self
            .choices
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let finish = c.finish.clone().unwrap_or(Value::Null);
                if !self.chat {
                    return json!({"index": i, "text": c.text, "finish_reason": finish});
                }
                let mut message = json!({"role": c.role.clone().unwrap_or_else(|| "assistant".into()), "content": c.content});
                if !c.reasoning.is_empty() {
                    message["reasoning_content"] = json!(c.reasoning);
                }
                if !c.calls.is_empty() {
                    message["tool_calls"] = Value::Array(
                        c.calls
                            .iter()
                            .map(|(id, name, args)| json!({"id": id, "type": "function", "function": {"name": name, "arguments": args}}))
                            .collect(),
                    );
                }
                json!({"index": i, "message": message, "finish_reason": finish})
            })
            .collect();
        out.insert("choices".into(), Value::Array(choices));
        if let Some(u) = &self.usage {
            out.insert("usage".into(), u.clone());
        }
        if let Some(t) = &self.timings {
            out.insert("timings".into(), t.clone());
        }
        Value::Object(out)
    }
}

/// llama-server's stream (or one whole answer) turned into Ollama's frames.
pub struct Stream {
    model: String,
    mode: Mode,
    started: Instant,
    content: String,
    thinking: String,
    calls: Vec<CallDeltas>,
    finish: Option<String>,
    prompt_n: Option<i64>,
    /// Prompt tokens llama-server reused from the slot's cache (`timings.cache_n`).
    cached_n: Option<i64>,
    predicted_n: Option<i64>,
    prompt_ms: Option<f64>,
    predicted_ms: Option<f64>,
    calls_sent: bool,
    /// The level the request ran at (`earendel_reasoning` in the done frame).
    reasoning: Option<Value>,
    /// Each piece of a tool call as it arrives (`earendel_call`), for the host's internal calls.
    call_progress: bool,
    /// A named file call received new arguments since the last heartbeat.
    file_advanced: bool,
}

impl Stream {
    pub fn new(model: &str, mode: Mode) -> Stream {
        Stream {
            model: model.into(),
            mode,
            started: Instant::now(),
            content: String::new(),
            thinking: String::new(),
            calls: vec![],
            finish: None,
            prompt_n: None,
            cached_n: None,
            predicted_n: None,
            prompt_ms: None,
            predicted_ms: None,
            calls_sent: false,
            reasoning: None,
            call_progress: false,
            file_advanced: false,
        }
    }

    /// Send each piece of a tool call as it arrives, in a frame with no text (`earendel_call`: its name
    /// and argument pieces): Ollama shows a call only once it is whole, and the classifier must tell a
    /// long call being written from one written in a loop (review of 2026-11-29). Only for the host's
    /// internal calls (`options.earendel_internal`): the person's chat never gets them.
    pub fn with_call_progress(mut self, on: bool) -> Stream {
        self.call_progress = on;
        self
    }

    /// The model the frames name.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The level the request runs at, for the done frame (thinking::Applied::record).
    pub fn with_reasoning(mut self, record: Option<Value>) -> Stream {
        self.reasoning = record;
        self
    }

    fn frame(&self, content: &str, thinking: &str, calls: Option<Value>, done: bool) -> Value {
        let mut f = Map::new();
        f.insert("model".into(), json!(self.model));
        f.insert("created_at".into(), json!(now_rfc3339()));
        match self.mode {
            Mode::Chat => {
                let mut m = Map::new();
                m.insert("role".into(), json!("assistant"));
                m.insert("content".into(), json!(content));
                if !thinking.is_empty() {
                    m.insert("thinking".into(), json!(thinking));
                }
                if let Some(c) = calls {
                    m.insert("tool_calls".into(), c);
                }
                f.insert("message".into(), Value::Object(m));
            }
            Mode::Generate => {
                f.insert("response".into(), json!(content));
                if !thinking.is_empty() {
                    f.insert("thinking".into(), json!(thinking));
                }
            }
        }
        f.insert("done".into(), json!(done));
        Value::Object(f)
    }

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

    fn calls_value(&self) -> Value {
        CallDeltas::host_shape(&self.calls)
    }

    /// One parsed SSE `data:` object; returns the frames to send now.
    pub fn push(&mut self, v: &Value) -> Vec<Value> {
        self.take_metrics(v);
        let mut out = vec![];
        let Some(choice) = v["choices"].as_array().and_then(|c| c.first()) else { return out };
        let delta = if choice["delta"].is_object() { &choice["delta"] } else { &choice["message"] };
        let thinking = delta["reasoning_content"].as_str().unwrap_or("");
        let content = delta["content"].as_str().unwrap_or("");
        if !thinking.is_empty() || !content.is_empty() {
            self.thinking.push_str(thinking);
            self.content.push_str(content);
            out.push(self.frame(content, thinking, None, false));
        }
        if let Some(calls) = delta["tool_calls"].as_array() {
            // Only already announced file calls count. Keep the heartbeat independent
            // of argument contents and never repeat an update on a silent connection.
            if self.mode == Mode::Chat && !self.calls_sent {
                self.file_advanced |= calls.iter().enumerate().any(|(n, delta)| {
                    let index = delta["index"].as_u64().map(|i| i as usize).unwrap_or(n);
                    delta["function"]["arguments"].as_str().is_some_and(|s| !s.is_empty())
                        && self.calls.get(index).is_some_and(|c| c.announced
                            && matches!(c.name.as_str(), "write_file" | "apply_edit" | "notebook_edit"))
                });
            }
            let piece = CallDeltas::add(&mut self.calls, calls);
            if self.call_progress && !piece.is_empty() && self.mode == Mode::Chat {
                let mut f = self.frame("", "", None, false);
                f["earendel_call"] = json!(piece);
                out.push(f);
            }
        }
        // A tool call is named as soon as its name and path are known, before its arguments end
        // (audit 2026-11-29: the host can refuse a whole-file rewrite before the model writes it).
        if self.mode == Mode::Chat && !self.calls_sent {
            for i in 0..self.calls.len() {
                let Some(path) = self.calls[i].ready_to_announce() else { continue };
                let mut f = self.frame("", "", None, false);
                f["earendel_call"] = json!({"index": i, "name": self.calls[i].name, "path": path});
                self.calls[i].announced = true;
                self.file_advanced = false;
                out.push(f);
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.finish = Some(reason.into());
            if !self.calls.is_empty() && !self.calls_sent && self.mode == Mode::Chat {
                self.calls_sent = true;
                out.push(self.frame("", "", Some(self.calls_value()), false));
            }
        }
        out
    }

    /// Content remains empty. A single flag distinguishes new file data from a keepalive.
    pub fn heartbeat(&mut self) -> Value {
        let mut frame = self.frame("", "", None, false);
        if std::mem::take(&mut self.file_advanced) && !self.calls_sent && self.finish.is_none() {
            frame["earendel_file_advanced"] = json!(true);
        }
        frame
    }

    /// The answer stopped at its bound (llama-server's "length").
    pub fn cut(&self) -> bool {
        self.finish.as_deref() == Some("length")
    }

    /// llama-server said why the answer ended (a `finish_reason`), or the facade cut it.
    pub fn finished(&self) -> bool {
        self.finish.is_some()
    }

    /// The facade ended the answer itself (its time limit): it reads as cut.
    pub fn mark_cut(&mut self) {
        self.finish = Some("length".into());
    }

    /// The model's server went silent mid-answer and was stopped: the answer reads as cut, and a tool
    /// call not sent yet (its arguments may stop halfway) is dropped, never handed on as if whole.
    pub fn stall(&mut self) {
        self.mark_cut();
        if !self.calls_sent {
            self.calls.clear();
        }
    }

    fn done_reason(&self) -> &str {
        match self.finish.as_deref() {
            Some("length") => "length",
            _ => "stop",
        }
    }

    fn metrics(&self, f: &mut Value) {
        let ns = |ms: Option<f64>| (ms.unwrap_or(0.0) * 1e6) as i64;
        f["done_reason"] = json!(self.done_reason());
        f["total_duration"] = json!(self.started.elapsed().as_nanos() as i64);
        f["load_duration"] = json!(0);
        f["prompt_eval_count"] = json!(self.prompt_n.unwrap_or(0));
        if let Some(cached) = self.cached_n {
            f["prompt_cached_count"] = json!(cached);
        }
        f["prompt_eval_duration"] = json!(ns(self.prompt_ms));
        f["eval_count"] = json!(self.predicted_n.unwrap_or(0));
        f["eval_duration"] = json!(ns(self.predicted_ms));
        if let Some(r) = &self.reasoning {
            f["earendel_reasoning"] = r.clone();
        }
    }

    /// The closing `done: true` frame (after any tool calls not sent yet).
    pub fn finish(&mut self) -> Value {
        let calls = (!self.calls.is_empty() && !self.calls_sent && self.mode == Mode::Chat).then(|| self.calls_value());
        self.calls_sent = true;
        let mut f = self.frame("", "", calls, true);
        self.metrics(&mut f);
        f
    }

    /// Everything as one non-streamed answer.
    pub fn response(&mut self) -> Value {
        let calls = (!self.calls.is_empty() && self.mode == Mode::Chat).then(|| self.calls_value());
        let mut f = self.frame(&self.content.clone(), &self.thinking.clone(), calls, true);
        self.metrics(&mut f);
        f
    }
}

/// llama-server's stream relayed on the job's direct wire (`/v1/chat/completions`): its own chunks, each
/// named for the model asked (a stand-in names itself, as on the Ollama wire), an SSE comment as the
/// heartbeat, the facade's notes as content deltas, and one closing chunk of the facade's own
/// (`earendel_core::openai_stream::CLOSING`: why it ended, the level it ran at, whether the server was
/// stopped for its silence) before `[DONE]`. Decoded by the host's `earendel_core::openai_stream::ChatSse`.
pub struct SseRelay {
    model: String,
    started: Instant,
    finish: Option<String>,
    stalled: bool,
    reasoning: Option<Value>,
}

impl SseRelay {
    pub fn new(model: &str) -> SseRelay {
        SseRelay { model: model.into(), started: Instant::now(), finish: None, stalled: false, reasoning: None }
    }

    /// The level the request runs at, for the closing chunk (thinking::Applied::record).
    pub fn with_reasoning(mut self, record: Option<Value>) -> SseRelay {
        self.reasoning = record;
        self
    }

    fn data(v: &Value) -> String {
        format!("data: {v}\n\n")
    }

    /// One parsed llama-server chunk (reading progress already taken out); the events to send now.
    pub fn push(&mut self, v: &Value) -> Vec<String> {
        let mut v = v.clone();
        if let Some(reason) = v["choices"].as_array().and_then(|c| c.first()).and_then(|c| c["finish_reason"].as_str()) {
            self.finish = Some(reason.into());
        }
        if v.is_object() {
            v["model"] = json!(self.model);
        }
        vec![Self::data(&v)]
    }

    /// Nothing to send while llama-server works on it: a comment, which no reader takes for an answer.
    pub fn heartbeat(&self) -> String {
        ": earendel\n\n".into()
    }

    /// A note of the facade's own (a stand-in, a cut, a stop) as a piece of the answer's text.
    pub fn note(&self, text: &str) -> String {
        Self::data(&json!({"model": self.model, "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {"content": text}, "finish_reason": null}]}))
    }

    /// The answer cannot go on; no closing chunk follows.
    pub fn error(message: &str) -> String {
        Self::data(&json!({"error": message}))
    }

    /// The answer stopped at its bound (llama-server's "length").
    pub fn cut(&self) -> bool {
        self.finish.as_deref() == Some("length")
    }

    /// llama-server said why the answer ended (a `finish_reason`), or the facade cut it.
    pub fn finished(&self) -> bool {
        self.finish.is_some()
    }

    /// The model's server went silent mid-answer and was stopped: the answer reads as cut, and its
    /// reader drops a tool call llama-server did not finish (its arguments may stop halfway).
    pub fn stall(&mut self) {
        if self.finish.is_none() {
            self.stalled = true;
        }
        self.finish = Some("length".into());
    }

    /// The closing chunk, then `[DONE]`.
    pub fn finish(&mut self) -> String {
        let mut closing = json!({"done_reason": if self.cut() { "length" } else { "stop" }, "total_duration": self.started.elapsed().as_nanos() as i64});
        if self.stalled {
            closing["stalled"] = json!(true);
        }
        if let Some(r) = &self.reasoning {
            closing["reasoning"] = r.clone();
        }
        let chunk = json!({"model": self.model, "object": "chat.completion.chunk", "choices": [], earendel_core::openai_stream::CLOSING: closing});
        format!("{}data: [DONE]\n\n", Self::data(&chunk))
    }
}
