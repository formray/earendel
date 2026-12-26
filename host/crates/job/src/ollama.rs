//! The developer job's model transport, ported from `developer_tools.chat_turn`,
//! `developer_tools.thinking_supported` and the transport of `developer_jobs.generate_plan`
//! (its HTTP exchange and stream; plan schemas and validators stay with their own modules and
//! are reached through [`PlanHooks`]).
//!
//! Python's `asyncio` streams become a tokio `TcpStream` read in pieces of at most 64 KiB, as
//! `_read_http_body` reads them; the decoders are `earendel_core::ollama_stream`. Every outcome
//! is the exception the Python code raises, with the same `metrics` attached where Python
//! attaches them ([`Raised`]).

use earendel_sandbox::check_profile::CheckProfile;
use earendel_core::developer_context::pyobj;
use earendel_core::ollama_stream::{
    self as stream, code, dict_get, BodyReader, ChatStream, Fail, HookRaise, PlanStream, Sink, READER_LIMIT,
    READ_PIECE,
};
use earendel_core::py;
use pycompat::json::Dumps;
use pycompat::text;
use serde_json::{json, Map, Value};
use std::future::Future;
use std::io;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// The default; `developer_tools::actor_num_ctx()` is what chat_turn uses.
pub const ACTOR_NUM_CTX: i64 = 65536;
pub const KEEP_ALIVE: &str = "30m";
/// `urllib` sends its own version; the app ships CPython 3.12 (D6).
pub const URLLIB_AGENT: &str = "Python-urllib/3.12";
const SHOW_TIMEOUT: Duration = Duration::from_secs(5);
const MAXLINE: usize = 65536;
const MAXHEADERS: usize = 100;

/// Why a step stopped, before the Python except clauses decide what is raised.
#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    Fail(Fail),
    /// `asyncio.timeout` expired.
    Timeout,
    /// `asyncio.IncompleteReadError` / `LimitOverrunError` from the stream reader.
    Truncated,
    /// The awaiting task was cancelled.
    Cancelled,
    /// An `OSError` (`OSError(errno, strerror)` picks the subclass).
    Os { errno: i32, strerror: String },
    /// Any other Python exception, by class name and arguments.
    Py { kind: &'static str, args: Vec<Value> },
    /// A status other than 200: `local_model_failed`, with the status and the engine's words.
    Refused { status: i64, error: String },
}

impl From<Fail> for Stop {
    fn from(f: Fail) -> Self {
        Stop::Fail(f)
    }
}

/// The exception a call ends with, as `{kind, args, metrics?, object?, attrs?, …}` for the bridge.
#[derive(Debug, Clone, PartialEq)]
pub struct Raised(pub Value);

fn raised(kind: &str, args: Vec<Value>) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("kind".into(), Value::String(kind.into()));
    m.insert("args".into(), Value::Array(args));
    m
}

fn with_metrics(mut m: Map<String, Value>, metrics: Option<Map<String, Value>>) -> Raised {
    if let Some(metrics) = metrics {
        m.insert("metrics".into(), Value::Object(metrics));
    }
    Raised(Value::Object(m))
}

/// The Python except clauses shared by `chat_turn` and `generate_plan`:
/// `TimeoutError` → `TimeoutError('local_model_timeout')`, IncompleteRead/LimitOverrun →
/// `ValueError('local_model_truncated')`, any `ValueError` keeps its class; those three carry
/// the metrics, everything else propagates as it is. `cancel_metrics`: generate_plan also
/// attaches them to `CancelledError`.
fn raise_for(stop: Stop, metrics: Map<String, Value>, cancel_metrics: bool) -> Raised {
    match stop {
        Stop::Timeout => with_metrics(raised("TimeoutError", vec![json!("local_model_timeout")]), Some(metrics)),
        Stop::Os { errno, .. } if errno == libc_etimedout() => {
            with_metrics(raised("TimeoutError", vec![json!("local_model_timeout")]), Some(metrics))
        }
        Stop::Truncated => with_metrics(raised("ValueError", vec![json!(stream::TRUNCATED)]), Some(metrics)),
        Stop::Fail(Fail::Value(message)) => with_metrics(raised("ValueError", vec![Value::String(message)]), Some(metrics)),
        Stop::Fail(Fail::Encode { text, start, end }) => {
            let mut m = raised("UnicodeEncodeError", vec![]);
            m.insert("text".into(), pyobj::units_value(text));
            m.insert("start".into(), start.into());
            m.insert("end".into(), end.into());
            with_metrics(m, Some(metrics))
        }
        Stop::Fail(Fail::Hook(h)) => hook_raise(h, metrics),
        Stop::Cancelled => with_metrics(raised("CancelledError", vec![]), cancel_metrics.then_some(metrics)),
        Stop::Os { errno, strerror } => with_metrics(raised("OSError", vec![errno.into(), Value::String(strerror)]), None),
        Stop::Py { kind, args } => with_metrics(raised(kind, args), None),
        Stop::Refused { status, error } => {
            let mut metrics = metrics;
            metrics.insert("upstream_status".into(), json!(status));
            metrics.insert("upstream_error".into(), if error.is_empty() { Value::Null } else { Value::String(error) });
            let reason = if status == 413 { "project_context_too_large" } else { stream::MODEL_FAILED };
            with_metrics(raised("ValueError", vec![json!(reason)]), Some(metrics))
        }
    }
}

/// A callback's own exception, through the same except clauses.
fn hook_raise(h: HookRaise, metrics: Map<String, Value>) -> Raised {
    if h.timeout {
        return with_metrics(raised("TimeoutError", vec![json!("local_model_timeout")]), Some(metrics));
    }
    if h.incomplete {
        return with_metrics(raised("ValueError", vec![json!(stream::TRUNCATED)]), Some(metrics));
    }
    let mut m = raised("object", vec![]);
    m.insert("object".into(), h.object);
    with_metrics(m, h.value_error.then_some(metrics))
}

/// macOS `ETIMEDOUT`: an `OSError` with it is a `TimeoutError`.
fn libc_etimedout() -> i32 {
    60
}

fn os_stop(e: &io::Error) -> Stop {
    let errno = e.raw_os_error().unwrap_or(0);
    let text = e.to_string();
    let strerror = text.split(" (os error").next().unwrap_or(&text).to_string();
    Stop::Os { errno, strerror }
}

// ---- connection ------------------------------------------------------------------------------

/// A connection with Python's StreamReader buffering: bytes received and not consumed yet.
struct Conn {
    s: TcpStream,
    buf: Vec<u8>,
    eof: bool,
    scratch: Vec<u8>,
}

impl Conn {
    /// `asyncio.open_connection('127.0.0.1', port)`.
    async fn open(port: u16) -> Result<Conn, Stop> {
        match TcpStream::connect(("127.0.0.1", port)).await {
            Ok(s) => Ok(Conn { s, buf: Vec::new(), eof: false, scratch: vec![0; READ_PIECE] }),
            Err(e) => {
                let mut stop = os_stop(&e);
                if let Stop::Os { errno, strerror } = &mut stop {
                    if *errno != libc_etimedout() {
                        *strerror = format!("Connect call failed ('127.0.0.1', {port})");
                    }
                }
                Err(stop)
            }
        }
    }

    async fn send(&mut self, bytes: &[u8]) -> Result<(), Stop> {
        self.s.write_all(bytes).await.map_err(|e| os_stop(&e))
    }

    /// One read of at most 64 KiB; an empty result is the end of the stream.
    async fn read_piece(&mut self) -> Result<Vec<u8>, Stop> {
        if self.eof {
            return Ok(Vec::new());
        }
        let n = self.s.read(&mut self.scratch).await.map_err(|e| os_stop(&e))?;
        if n == 0 {
            self.eof = true;
        }
        Ok(self.scratch[..n].to_vec())
    }

    async fn fill(&mut self) -> Result<bool, Stop> {
        let piece = self.read_piece().await?;
        self.buf.extend_from_slice(&piece);
        Ok(!piece.is_empty())
    }

    /// `reader.readuntil(b'\r\n\r\n')` with the StreamReader `limit`.
    async fn read_head(&mut self, limit: usize) -> Result<Vec<u8>, Stop> {
        let mut from = 0;
        loop {
            if let Some(i) = find(&self.buf[from..], b"\r\n\r\n").map(|i| i + from) {
                if i > limit {
                    return Err(Stop::Truncated);
                }
                return Ok(self.buf.drain(..i + 4).collect());
            }
            if self.buf.len() > limit + 3 {
                return Err(Stop::Truncated);
            }
            from = self.buf.len().saturating_sub(3);
            if !self.fill().await? {
                return Err(Stop::Truncated);
            }
        }
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// `str.isdigit()` for ISO-8859-1 text: ASCII digits and the superscripts ¹²³.
fn latin1_isdigit(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || matches!(c, '\u{b2}' | '\u{b3}' | '\u{b9}'))
}

/// `int(token) == 200` for a token that passed `isdigit()`; int() refuses superscripts and
/// more than 4,300 digits with a ValueError.
fn status_is_200(token: &str) -> Result<bool, Fail> {
    if !token.chars().all(|c| c.is_ascii_digit()) {
        return Err(Fail::Value(format!("invalid literal for int() with base 10: '{token}'")));
    }
    if token.len() > 4300 {
        return Err(Fail::Value(format!(
            "Exceeds the limit (4300 digits) for integer string conversion: value has {} digits; use sys.set_int_max_str_digits() to increase the limit",
            token.len()
        )));
    }
    Ok(token.trim_start_matches('0') == "200")
}

/// The response head of `chat_turn` (`strict` = false) or `generate_plan` (`strict` = true:
/// at most 64 KiB, HTTP/1.0 or 1.1, no repeated header).
fn parse_head(head: &[u8], strict: bool) -> Result<Map<String, Value>, Fail> {
    if strict && head.len() > 65536 {
        return Err(code(stream::INVALID_UPSTREAM));
    }
    let decoded = latin1(head);
    let lines: Vec<&str> = decoded.split("\r\n").collect();
    let status = text::split_ws(lines[0]);
    if status.len() < 2 || (strict && !matches!(status[0], "HTTP/1.0" | "HTTP/1.1")) || !latin1_isdigit(status[1]) {
        return Err(code(stream::INVALID_UPSTREAM));
    }
    if !status_is_200(status[1])? {
        return Err(code(stream::MODEL_FAILED));
    }
    let mut headers = Map::new();
    let end = lines.len().saturating_sub(2);
    for line in lines.iter().take(end).skip(1) {
        let Some((key, value)) = line.split_once(':') else {
            return Err(code(stream::INVALID_UPSTREAM));
        };
        let key = text::strip(&text::lower(key)).to_string();
        if strict && headers.contains_key(&key) {
            return Err(code(stream::INVALID_UPSTREAM));
        }
        headers.insert(key, Value::String(text::strip(value).to_string()));
    }
    Ok(headers)
}

/// The decoders both streams share: feed one decoded piece, or finish.
trait Lines {
    fn feed(&mut self, piece: &[u8], elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail>;
    fn finish(&mut self, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail>;
}

impl Lines for earendel_core::openai_stream::ChatSse {
    fn feed(&mut self, piece: &[u8], elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        earendel_core::openai_stream::ChatSse::feed(self, piece, elapsed_ms, sink)
    }
    fn finish(&mut self, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        earendel_core::openai_stream::ChatSse::finish(self, elapsed_ms, sink)
    }
}

impl Lines for ChatStream {
    fn feed(&mut self, piece: &[u8], elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        ChatStream::feed(self, piece, elapsed_ms, sink)
    }
    fn finish(&mut self, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        ChatStream::finish(self, elapsed_ms, sink)
    }
}

impl Lines for PlanStream {
    fn feed(&mut self, piece: &[u8], elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        PlanStream::feed(self, piece, elapsed_ms, sink)
    }
    fn finish(&mut self, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        PlanStream::finish(self, elapsed_ms, sink)
    }
}

fn ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

/// The head of a POST `/api/chat` to the engine on `port`. A cloud model (`cloud/…`) answers only
/// Earendel's own callers, so its request carries the engine's cloud pass when one is given; a local
/// model's request never does.
#[cfg(test)]
fn request_head(port: u16, len: usize, model: &str, pass: Option<&str>) -> String {
    request_head_to("/api/chat", port, len, model, pass)
}

/// The head of a POST to `path` on the engine on `port` (see [`request_head`]).
fn request_head_to(path: &str, port: u16, len: usize, model: &str, pass: Option<&str>) -> String {
    let pass = match pass.filter(|_| model.starts_with("cloud/")) {
        Some(p) => format!("{}: {p}\r\n", earendel_address::CLOUD_PASS_HEADER),
        None => String::new(),
    };
    format!("POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\n{pass}Connection: close\r\n\r\n")
}

/// The engine's cloud pass for a request on `model`: read only for a cloud model.
fn pass_for(model: &str) -> Option<String> {
    model.starts_with("cloud/").then(earendel_address::cloud_pass).flatten()
}

/// POST `path` (`/api/chat`, or `/v1/chat/completions` on the direct wire), read the head and stream
/// the body through `lines`.
#[allow(clippy::too_many_arguments)]
async fn exchange(
    path: &str,
    port: u16,
    model: &str,
    request: &[u8],
    reader_limit: usize,
    body_limit: usize,
    strict: bool,
    lines: &mut dyn Lines,
    sink: &mut dyn Sink,
    started: Instant,
    silence: Option<Duration>,
) -> Result<(), Stop> {
    let mut conn = Conn::open(port).await?;
    let mut wire = request_head_to(path, port, request.len(), model, pass_for(model).as_deref()).into_bytes();
    wire.extend_from_slice(request);
    let opening = async {
        conn.send(&wire).await?;
        conn.read_head(reader_limit).await
    };
    // A model load can legitimately delay the first header. Only fail the turn when the
    // engine's independent version endpoint also stops answering.
    let probe_every = silence.unwrap_or(Duration::from_secs(15)).min(Duration::from_secs(15));
    let head = tokio::select! {
        head = opening => head?,
        () = engine_unreachable(port, probe_every) => return Err(Stop::Fail(code(stream::ENGINE_SILENT))),
    };
    let headers = match parse_head(&head, strict) {
        Err(fail) if fail == code(stream::MODEL_FAILED) => return Err(refused(&head, &mut conn, probe_every.min(Duration::from_secs(5))).await),
        other => other?,
    };
    let mut body = BodyReader::new(&headers, body_limit, reader_limit)?;
    let mut input = std::mem::take(&mut conn.buf);
    loop {
        let mut out = Vec::new();
        let framing = body.feed(&input, &mut out);
        for piece in out.chunks(READ_PIECE) {
            lines.feed(piece, ms(started), sink)?;
        }
        framing?;
        if body.done() {
            break;
        }
        input = match silence {
            Some(limit) => match tokio::time::timeout(limit, conn.read_piece()).await {
                Ok(piece) => piece?,
                Err(_) => return Err(Stop::Fail(code(stream::ENGINE_SILENT))),
            },
            None => conn.read_piece().await?,
        };
        if input.is_empty() {
            body.eof()?;
            break;
        }
    }
    lines.finish(ms(started), sink)?;
    Ok(())
}

async fn engine_unreachable(port: u16, every: Duration) {
    let mut missed = 0;
    loop {
        tokio::time::sleep(every).await;
        let probe = async {
            let mut conn = Conn::open(port).await?;
            conn.send(format!("GET /api/version HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
            let head = conn.read_head(8192).await?;
            parse_head(&head, false).map_err(Stop::from)
        };
        if matches!(tokio::time::timeout(every.min(Duration::from_secs(3)), probe).await, Ok(Ok(_))) {
            missed = 0;
        } else {
            missed += 1;
            if missed >= 2 {
                return;
            }
        }
    }
}

/// A refused request: its status and the engine's `error` (or the start of its body), read up to 8 KiB.
/// Live final27t: a 503 while Heavy waited for memory reached the job as a bare local_model_failed.
async fn refused(head: &[u8], conn: &mut Conn, silence: Duration) -> Stop {
    let head = latin1(head);
    let status = head.split_whitespace().nth(1).and_then(|t| t.parse::<i64>().ok()).unwrap_or(0);
    let mut body = std::mem::take(&mut conn.buf);
    let length = head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok());
    let limit = length.unwrap_or(8192).min(8192);
    while body.len() < limit {
        match tokio::time::timeout(silence, conn.read_piece()).await {
            Ok(Ok(piece)) if !piece.is_empty() => body.extend_from_slice(&piece),
            _ => break,
        }
    }
    body.truncate(limit);
    let text = String::from_utf8_lossy(&body).to_string();
    let error = match serde_json::from_str::<Value>(text.trim()) {
        // The engine's `{"error": "…"}`, or OpenAI's `{"error": {"message": "…"}}`.
        Ok(Value::Object(m)) => match m.get("error") {
            Some(Value::String(e)) => e.clone(),
            Some(Value::Object(e)) => e.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or_default(),
            _ => String::new(),
        },
        _ => text.trim().chars().take(300).collect(),
    };
    Stop::Refused { status, error }
}

/// `asyncio.timeout(timeout)` around `work`, raced against cancellation of the awaiting task.
async fn bounded<F: Future<Output = Result<(), Stop>>>(timeout: Option<f64>, cancel: impl Future<Output = ()>, work: F) -> Result<(), Stop> {
    let timed = async {
        match timeout {
            Some(t) => {
                let t = if t.is_finite() && t > 0.0 { t } else { 0.0 };
                tokio::time::timeout(Duration::from_secs_f64(t), work).await.unwrap_or(Err(Stop::Timeout))
            }
            None => work.await,
        }
    };
    tokio::select! {
        biased;
        r = timed => r,
        () = cancel => Err(Stop::Cancelled),
    }
}

// ---- chat_turn ---------------------------------------------------------------------------------

/// Top-level mark (`true`) on every request of a job's tool loop. Earendel's engine caps a chat
/// turn's tool rounds so the model answers before Open WebUI's own stop, and keeps the tools of a
/// request with this mark: a job is one long turn of tool calls. Other servers ignore it.
pub const JOB_MARK: &str = "earendel_job";

/// Mark (`options.earendel_person: true`) on the web chat's turn, the person's own message: the engine keeps the
/// level it runs on as the one they chose (founder, 2026-12-11). That turn carries [`JOB_MARK`] as a job's turns do,
/// and a job's turn may carry no job id (a plan job, a job's planning call, the bench's), so neither tells them apart.
pub const PERSON_MARK: &str = "earendel_person";
pub const JOB_ANSWER: &str = "earendel_job_answer";

/// A local model call belonging to a plan job, without tool-loop or cloud authorization semantics.
pub const LOCAL_JOB_CALL_MARK: &str = "earendel_local_job_call";

/// `developer_tools.chat_turn` arguments, with the module constants it reads.
#[derive(Debug, Clone)]
pub struct ChatTurn {
    pub model: String,
    pub messages: Value,
    pub tools: Value,
    pub timeout: Option<f64>,
    pub port: u16,
    pub format_schema: Option<Value>,
    pub think: Value,
    pub num_predict: Value,
    pub num_ctx: Value,
    pub model_sampling: bool,
    pub think_budget: Option<f64>,
    pub actor_num_ctx: Value,
    pub keep_alive: Value,
    pub stream_limit: usize,
    pub max_plan_bytes: usize,
    /// How long the stream may send nothing at all before the engine is taken for dead
    /// ([`ENGINE_SILENCE_S`] when None; tests shorten it).
    pub silence_s: Option<f64>,
    /// The caller's own sampling options (a chat's Controls), sent as they are; `num_ctx`,
    /// `num_predict` and a job's temperature 0 are the turn's and win over them.
    pub options: Map<String, Value>,
    /// How the turn speaks to the engine.
    pub wire: Wire,
}

/// The two ways a turn speaks to Earendel's engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wire {
    /// Ollama's `/api/chat`: the facade translates llama-server's stream into NDJSON frames.
    Ollama,
    /// `/v1/chat/completions`: OpenAI's chat body, llama-server's own chunks relayed by the facade.
    Direct,
}

/// The setting that puts a job's turns on the direct wire: `direct`. Off by default until the direct
/// wire has run real jobs in an engine window (cache hits and L3 not lower than the Ollama wire's).
pub const WIRE_SETTING: &str = "EARENDEL_ENGINE_WIRE";

impl Wire {
    /// The wire a job's turns on `model` use, with `setting` the value of [`WIRE_SETTING`]: the direct
    /// one only when asked for and the model is local (a cloud model's bridge reads `/api/chat`).
    pub fn chosen(model: &str, setting: Option<&str>) -> Wire {
        if setting.map(str::trim) == Some("direct") && !model.starts_with("cloud/") {
            Wire::Direct
        } else {
            Wire::Ollama
        }
    }

    /// [`Wire::chosen`] with this process's setting.
    pub fn for_job(model: &str) -> Wire {
        Wire::chosen(model, std::env::var(WIRE_SETTING).ok().as_deref())
    }
}

/// The embedded engine sends at least an empty frame every few seconds while it works on a turn
/// (engine facade.rs, the relay's heartbeat): a stream that sends nothing at all for this long is an
/// engine that stopped working, and that turn is stopped (`engine_silent`). Not a limit on a slow
/// model, whose every token and every heartbeat keep the turn going (founder decision 2026-11-29).
pub const ENGINE_SILENCE_S: f64 = 600.0;

impl ChatTurn {
    /// The window the turn asks for: its own, else the configured one for its model.
    fn context(&self) -> Value {
        if py::truthy(&self.num_ctx) {
            self.num_ctx.clone()
        } else if let Some(configured) = self.actor_num_ctx.as_i64() {
            json!(crate::developer_tools::fallback_context(&self.model, configured))
        } else {
            self.actor_num_ctx.clone()
        }
    }

    /// The path the turn is sent to.
    fn path(&self) -> &'static str {
        match self.wire {
            Wire::Ollama => "/api/chat",
            Wire::Direct => "/v1/chat/completions",
        }
    }

    /// The direct wire's body: OpenAI's chat request (the messages as llama-server reads them, the bound,
    /// the sampling, the schema), and beside it what the engine facade applies for the job: its marks,
    /// `think`, the thinking budget, the window and how long the model stays loaded.
    fn direct_request(&self, budget: Option<u32>, chat: Option<&str>, job_id: Option<&str>, answer: Option<&str>) -> Vec<u8> {
        let messages = match self.messages.as_array().map(|m| earendel_core::openai_stream::openai_messages(m)) {
            Some(Ok(converted)) => Value::Array(converted),
            // Not a list of messages with roles: sent as it is, for the engine to refuse.
            _ => self.messages.clone(),
        };
        let mut body = Map::new();
        // The caller's sampling options (a chat's Controls) first, by llama-server's names; the turn's
        // bound, window and a job's temperature 0 below win over them.
        for (key, value) in &self.options {
            if !matches!(key.as_str(), "num_ctx" | "num_predict") {
                body.insert(key.clone(), value.clone());
            }
        }
        body.insert("model".into(), Value::String(self.model.clone()));
        body.insert("messages".into(), messages);
        body.insert("tools".into(), self.tools.clone());
        body.insert("stream".into(), json!(true));
        // No bound given (a chat with «max_tokens» left at Default): none sent, the engine's applies.
        if !self.num_predict.is_null() {
            body.insert("max_tokens".into(), self.num_predict.clone());
        }
        if !self.model_sampling {
            body.insert("temperature".into(), json!(0));
        }
        if let Some(f) = &self.format_schema {
            body.insert("response_format".into(), json!({"type": "json_schema", "json_schema": {"name": "response", "schema": f, "strict": true}}));
        }
        body.insert(JOB_MARK.into(), json!(true));
        if let Some(id) = job_id {
            body.insert("earendel_job_id".into(), json!(id));
        }
        if let Some(id) = answer.filter(|s| !s.is_empty()) {
            body.insert(JOB_ANSWER.into(), json!(id));
        }
        if let Some(chat) = chat.filter(|id| !id.is_empty()) {
            body.insert("earendel_job_chat".into(), json!(chat));
        }
        body.insert("think".into(), self.think.clone());
        if let Some(tokens) = budget {
            body.insert("thinking_budget_tokens".into(), json!(tokens));
        }
        body.insert("num_ctx".into(), self.context());
        body.insert("keep_alive".into(), self.keep_alive.clone());
        Dumps::new().ascii(false).dumps(&Value::Object(body)).into_bytes()
    }

    /// The request body, byte for byte `json.dumps(body, ensure_ascii=False).encode()`.
    pub fn request(&self) -> Vec<u8> {
        self.request_with_budget(None, None, None, None)
    }

    /// The body with the job's per-turn thinking budget, chat, job and answer ids.
    pub fn request_with_budget(&self, budget: Option<u32>, chat: Option<&str>, job_id: Option<&str>, answer: Option<&str>) -> Vec<u8> {
        if self.wire == Wire::Direct {
            return self.direct_request(budget, chat, job_id, answer);
        }
        let mut options = self.options.clone();
        let context = self.context();
        options.insert("num_ctx".into(), context);
        if !self.num_predict.is_null() {
            options.insert("num_predict".into(), self.num_predict.clone());
        }
        if !self.model_sampling {
            options.insert("temperature".into(), json!(0));
        }
        let mut body = Map::new();
        body.insert("model".into(), Value::String(self.model.clone()));
        body.insert("messages".into(), self.messages.clone());
        body.insert("tools".into(), self.tools.clone());
        body.insert(JOB_MARK.into(), json!(true));
        if let Some(id) = job_id {
            body.insert("earendel_job_id".into(), json!(id));
        }
        if let Some(id) = answer.filter(|s| !s.is_empty()) {
            body.insert(JOB_ANSWER.into(), json!(id));
        }
        if let Some(chat) = chat.filter(|id| !id.is_empty()) {
            body.insert("earendel_job_chat".into(), json!(chat));
        }
        body.insert("stream".into(), json!(true));
        body.insert("think".into(), self.think.clone());
        if let Some(tokens) = budget {
            // Earendel's local facade consumes this top-level extension. Keep the
            // Ollama model options portable when the job is pointed at a different host.
            body.insert("thinking_budget_tokens".into(), json!(tokens));
        }
        body.insert("options".into(), Value::Object(options));
        body.insert("keep_alive".into(), self.keep_alive.clone());
        if let Some(f) = &self.format_schema {
            body.insert("format".into(), f.clone());
        }
        Dumps::new().ascii(false).dumps(&Value::Object(body)).into_bytes()
    }
}

/// One streamed `/api/chat` turn; only a complete `done:true` stream counts.
/// Returns `(reply, metrics)` or the exception chat_turn raises.
pub async fn chat_turn(t: &ChatTurn, sink: &mut dyn Sink, cancel: impl Future<Output = ()>) -> Result<(Value, Map<String, Value>), Raised> {
    chat_turn_with_budget(t, sink, cancel, None, None, None, None).await
}

/// Tie a native chat call to its engine receipt using the existing top-level
/// answer field. Never mix a per-call identifier into the person's controls.
pub async fn observed_chat_turn(
    t: &ChatTurn, sink: &mut dyn Sink, cancel: impl Future<Output = ()>, observation: &str,
) -> Result<(Value, Map<String, Value>), Raised> {
    chat_turn_with_budget(t, sink, cancel, None, None, None, Some(observation)).await
}

pub(crate) async fn chat_turn_with_budget(
    t: &ChatTurn, sink: &mut dyn Sink, cancel: impl Future<Output = ()>, budget: Option<u32>, chat: Option<&str>, job_id: Option<&str>, answer: Option<&str>,
) -> Result<(Value, Map<String, Value>), Raised> {
    let request = t.request_with_budget(budget, chat, job_id, answer);
    let started = Instant::now();
    // A turn offered no tool writes its delivery as text (a direct page, a brief's JSON): only its
    // reasoning is watched for repetition.
    let offered_tools = t.tools.as_array().is_some_and(|tools| !tools.is_empty());
    let silence = Some(Duration::from_secs_f64(t.silence_s.unwrap_or(ENGINE_SILENCE_S).max(0.001)));
    let (outcome, base) = match t.wire {
        Wire::Ollama => {
            let mut lines = ChatStream::new(&t.model, t.think_budget, t.max_plan_bytes);
            if !offered_tools {
                lines = lines.without_content_check();
            }
            let outcome = bounded(t.timeout, cancel, exchange(t.path(), t.port, &t.model, &request, 2 * t.max_plan_bytes, t.stream_limit, false, &mut lines, sink, started, silence)).await;
            (outcome, lines)
        }
        Wire::Direct => {
            let mut lines = earendel_core::openai_stream::ChatSse::new(&t.model, t.think_budget, t.max_plan_bytes);
            if !offered_tools {
                lines = lines.without_content_check();
            }
            let outcome = bounded(t.timeout, cancel, exchange(t.path(), t.port, &t.model, &request, 2 * t.max_plan_bytes, t.stream_limit, false, &mut lines, sink, started, silence)).await;
            (outcome, lines.base)
        }
    };
    let lines = base;
    let mut metrics = lines.metrics();
    if let Err(stop) = outcome {
        return Err(raise_for(stop, metrics, false));
    }
    lines.final_metrics(&mut metrics);
    metrics.insert("elapsed_ms".into(), pycompat::json::float(ms(started)));
    let final_frame = lines.final_frame.as_ref().unwrap_or(&py::NULL);
    let mut reply = Map::new();
    reply.insert("content".into(), Value::String(lines.content.clone()));
    reply.insert("tool_calls".into(), Value::Array(lines.calls.clone()));
    reply.insert("thinking".into(), Value::String(lines.reasoning.clone()));
    reply.insert("done_reason".into(), dict_get(final_frame, "done_reason").cloned().unwrap_or(Value::Null));
    Ok((Value::Object(reply), metrics))
}

// ---- generate_plan -----------------------------------------------------------------------------

/// The plan engine's own checks and schemas, which live with the plan modules.
pub trait PlanHooks {
    /// `review_schema(PLAN_SCHEMA)` or `plan_schema_for_messages(messages)`.
    fn schema(&mut self, profile: &str) -> Result<Value, Raised>;
    /// `response_validator(value)` (structured) or `validate_plan(value, migration_allowed=…)`
    /// plus `validate_review` (review): the result, or the exception it raised.
    fn finish(&mut self, value: Value, migration_allowed: Option<bool>) -> Result<Value, HookRaise>;
}

/// `generate_plan` arguments; `validator` is `"none"`, `"callable"` or `"other"`.
#[derive(Debug, Clone)]
pub struct PlanCall {
    pub assistant_message_id: Option<String>,
    pub model: String,
    pub messages: Value,
    pub timeout: Option<f64>,
    pub port: u16,
    pub model_default_thinking: Value,
    pub response_profile: Value,
    pub response_schema: Value,
    pub validator: String,
    pub structured_presence_penalty: Value,
    pub structured_thinking: Value,
    pub max_plan_bytes: usize,
}

fn value_error(c: &str) -> Raised {
    with_metrics(raised("ValueError", vec![json!(c)]), None)
}

fn is_number(v: &Value) -> bool {
    v.is_number() || pyobj::kind(v) == Some("float")
}

fn is_zero(v: &Value) -> bool {
    v.as_f64() == Some(0.0) || v.as_i64() == Some(0)
}

/// `any('sqlite_migrate' in branch['properties']['checks']['items']['properties']['profile']['enum'] …)`.
fn migration_allowed(schema: &Value) -> Result<bool, Stop> {
    let branches: Vec<&Value> = match dict_get(schema, "anyOf") {
        Some(Value::Array(items)) => items.iter().collect(),
        Some(other) => vec![other],
        None => vec![schema],
    };
    for branch in branches {
        let mut node = branch;
        for key in ["properties", "checks", "items", "properties", "profile", "enum"] {
            node = dict_get(node, key).ok_or_else(|| Stop::Py { kind: "KeyError", args: vec![json!(key)] })?;
        }
        let found = match node {
            Value::Array(items) => items.iter().any(|i| i.as_str() == Some(CheckProfile::SqliteMigrate.as_str())),
            Value::String(s) => s.contains(CheckProfile::SqliteMigrate.as_str()),
            _ => return Err(Stop::Py { kind: "TypeError", args: vec![json!("argument of type is not iterable")] }),
        };
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Selected local model; only a complete done:true stream can yield a plan.
/// Returns `(validated, snapshot)` or the exception generate_plan raises.
pub async fn generate_plan(
    c: &PlanCall,
    hooks: &mut dyn PlanHooks,
    sink: &mut dyn Sink,
    cancel: impl Future<Output = ()>,
) -> Result<(Value, Map<String, Value>), Raised> {
    if !c.model_default_thinking.is_boolean() {
        return Err(value_error("invalid_generation_settings"));
    }
    let profile = match c.response_profile.as_str() {
        Some(p @ ("implement" | "review" | "structured")) => p,
        _ => return Err(value_error("invalid_response_profile")),
    };
    let structured = profile == "structured";
    let penalty = &c.structured_presence_penalty;
    if !penalty.is_null() && (!structured || !is_number(penalty) || !is_zero(penalty)) {
        return Err(value_error("invalid_generation_settings"));
    }
    let thinking = &c.structured_thinking;
    if !thinking.is_null() && (!structured || *thinking != Value::Bool(true)) {
        return Err(value_error("invalid_generation_settings"));
    }
    let schema = if structured {
        if !pyobj::is_dict(&c.response_schema) || c.validator != "callable" {
            return Err(value_error("invalid_response_profile"));
        }
        c.response_schema.clone()
    } else {
        if !c.response_schema.is_null() || c.validator != "none" {
            return Err(value_error("invalid_response_profile"));
        }
        hooks.schema(profile)?
    };
    let mut options = Map::new();
    options.insert("temperature".into(), json!(0));
    options.insert("num_ctx".into(), json!(crate::developer_tools::fallback_context(&c.model, crate::developer_tools::actor_num_ctx())));
    if !penalty.is_null() {
        options.insert("presence_penalty".into(), json!(0));
    }
    let think = if !thinking.is_null() {
        thinking.clone()
    } else if c.model_default_thinking == Value::Bool(true) {
        Value::Null
    } else {
        json!(false)
    };
    let mut body = Map::new();
    if let Some(id) = &c.assistant_message_id {
        body.insert(JOB_MARK.into(), json!(true));
        body.insert(JOB_ANSWER.into(), json!(id));
    }
    body.insert("model".into(), Value::String(c.model.clone()));
    body.insert("messages".into(), c.messages.clone());
    body.insert("format".into(), schema.clone());
    body.insert(LOCAL_JOB_CALL_MARK.into(), json!(true));
    body.insert("stream".into(), json!(true));
    body.insert("think".into(), think);
    body.insert("options".into(), Value::Object(options));
    let request = Dumps::new().ascii(false).dumps(&Value::Object(body)).into_bytes();
    let started = Instant::now();
    let mut lines = PlanStream::new(&c.model, c.max_plan_bytes);
    let outcome = bounded(
        c.timeout,
        cancel,
        exchange("/api/chat", c.port, &c.model, &request, 2 * c.max_plan_bytes, READER_LIMIT, true, &mut lines, sink, started, None),
    )
    .await;
    if let Err(stop) = outcome {
        return Err(raise_for(stop, lines.snapshot(ms(started)), true));
    }
    let units: Vec<u32> = lines.content.chars().map(|ch| ch as u32).collect();
    let Ok(value) = pyobj::loads_units(&units, &pyobj::Loads::default()) else {
        let mut m = raised("ValueError", vec![json!("invalid_plan")]);
        m.insert("attrs".into(), json!({"plan_error": {"field": "$", "reason": "invalid_json"}}));
        return Err(with_metrics(m, Some(lines.snapshot(ms(started)))));
    };
    let allowed = if structured {
        None
    } else {
        match migration_allowed(&schema) {
            Ok(a) => Some(a),
            Err(stop) => return Err(raise_for(stop, lines.snapshot(ms(started)), true)),
        }
    };
    match hooks.finish(value, allowed) {
        Ok(validated) => Ok((validated, lines.snapshot(ms(started)))),
        Err(h) => Err(hook_raise(h, lines.snapshot(ms(started)))),
    }
}

// ---- thinking_supported ------------------------------------------------------------------------

/// What `thinking_supported` returns, and whether it is cached in `_THINKS`.
#[derive(Debug, Clone, PartialEq)]
pub struct Thinks {
    pub value: bool,
    pub cache: bool,
}

/// `urllib.request.urlopen` reading with a 5 s socket timeout, as `http.client` parses replies.
struct Show {
    conn: Conn,
}

impl Show {
    async fn more(&mut self) -> Result<bool, Stop> {
        match tokio::time::timeout(SHOW_TIMEOUT, self.conn.fill()).await {
            Ok(r) => r,
            Err(_) => Err(Stop::Os { errno: 60, strerror: "timed out".into() }),
        }
    }

    /// `fp.readline(limit)`: up to `limit` bytes, through the first newline.
    async fn readline(&mut self, limit: usize) -> Result<Vec<u8>, Stop> {
        loop {
            if let Some(i) = self.conn.buf.iter().take(limit).position(|&b| b == b'\n') {
                return Ok(self.conn.buf.drain(..=i).collect());
            }
            if self.conn.buf.len() >= limit {
                return Ok(self.conn.buf.drain(..limit).collect());
            }
            if !self.more().await? {
                return Ok(std::mem::take(&mut self.conn.buf));
            }
        }
    }

    /// `fp.read(n)` (all remaining bytes for `None`).
    async fn read(&mut self, n: Option<usize>) -> Result<Vec<u8>, Stop> {
        loop {
            if let Some(n) = n {
                if self.conn.buf.len() >= n {
                    return Ok(self.conn.buf.drain(..n).collect());
                }
            }
            if !self.more().await? {
                return Ok(std::mem::take(&mut self.conn.buf));
            }
        }
    }

    /// `_safe_read(amt)`: IncompleteRead(partial, missing) when the stream ends early.
    async fn safe_read(&mut self, amt: usize) -> Result<Vec<u8>, Stop> {
        let data = self.read(Some(amt)).await?;
        if data.len() < amt {
            return Err(incomplete(data.len(), Some(amt - data.len())));
        }
        Ok(data)
    }

    /// `_read_headers`: lines through the empty one; 3.12 counts the terminator.
    async fn headers(&mut self) -> Result<Vec<Vec<u8>>, Stop> {
        let mut lines = Vec::new();
        loop {
            let line = self.readline(MAXLINE + 1).await?;
            if line.len() > MAXLINE {
                return Err(http_error("http.client.LineTooLong", "header line"));
            }
            let end = matches!(line.as_slice(), b"\r\n" | b"\n" | b"");
            lines.push(line);
            if lines.len() > MAXHEADERS {
                return Err(http_error("http.client.HTTPException", &format!("got more than {MAXHEADERS} headers")));
            }
            if end {
                return Ok(lines);
            }
        }
    }
}

fn http_error(kind: &'static str, message: &str) -> Stop {
    Stop::Py { kind, args: vec![Value::String(message.into())] }
}

fn incomplete(read: usize, expected: Option<usize>) -> Stop {
    Stop::Py { kind: "http.client.IncompleteRead", args: vec![read.into(), expected.map(Value::from).unwrap_or(Value::Null)] }
}

/// `email` header lookup as `HTTPMessage.get(name)`: the first field with that name, its value
/// stripped of leading blanks and trailing CR/LF, continuation lines appended.
fn header_get(lines: &[Vec<u8>], name: &str) -> Option<String> {
    let mut fields: Vec<(String, String)> = Vec::new();
    for raw in lines {
        let line = latin1(raw);
        if matches!(line.as_str(), "\r\n" | "\n" | "") {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some(last) = fields.last_mut() {
                last.1.push_str(&line);
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else { break };
        if !key.chars().all(|c| ('\x21'..='\x7e').contains(&c) && c != ':') {
            break;
        }
        fields.push((key.to_string(), value.trim_start_matches([' ', '\t']).to_string()));
    }
    fields
        .into_iter()
        .find(|(k, _)| k.to_lowercase() == name)
        .map(|(_, v)| v.trim_end_matches(['\r', '\n']).to_string())
}

/// Python `int(text)` for ASCII text: blanks, a sign, digits with single underscores.
fn py_int(text: &str, radix: u32) -> Option<i128> {
    let t = text.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\x0b');
    let (negative, t) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let t = if radix == 16 { t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map(|r| r.strip_prefix('_').unwrap_or(r)).unwrap_or(t) } else { t };
    if t.is_empty() || t.starts_with('_') || t.ends_with('_') || t.contains("__") {
        return None;
    }
    let digits: String = t.chars().filter(|&c| c != '_').collect();
    if radix == 10 && digits.len() > 4300 {
        return None;
    }
    if !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let value = i128::from_str_radix(&digits, radix).unwrap_or(i128::MAX);
    Some(if negative { -value } else { value })
}

/// `urlopen(Request(.../api/show, json.dumps({'model': model}).encode(), …), timeout=5)` and
/// `json.load(response)`: the decoded reply, or the exception on the way.
async fn show(port: u16, model: &str) -> Result<Value, Stop> {
    let body = pycompat::json::dumps(&json!({"model": model}));
    let request = format!(
        "POST /api/show HTTP/1.1\r\nAccept-Encoding: identity\r\nContent-Length: {}\r\nHost: 127.0.0.1:{port}\r\nUser-Agent: {URLLIB_AGENT}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let conn = match tokio::time::timeout(SHOW_TIMEOUT, Conn::open(port)).await {
        Ok(c) => c?,
        Err(_) => return Err(Stop::Os { errno: 60, strerror: "timed out".into() }),
    };
    let mut r = Show { conn };
    match tokio::time::timeout(SHOW_TIMEOUT, r.conn.send(request.as_bytes())).await {
        Ok(sent) => sent?,
        Err(_) => return Err(Stop::Os { errno: 60, strerror: "timed out".into() }),
    }
    // begin(): status lines until one is not 100 Continue.
    let mut interim = 0;
    let (version, status) = loop {
        let raw = r.readline(MAXLINE + 1).await?;
        let line = latin1(&raw);
        if raw.len() > MAXLINE {
            return Err(http_error("http.client.LineTooLong", "status line"));
        }
        if raw.is_empty() {
            return Err(Stop::Os { errno: 0, strerror: "Remote end closed connection without response".into() });
        }
        let parts = text::split_ws(&line);
        // line.split(None, 2), else split(None, 1), else version = ''.
        let (version, status) = if parts.len() >= 2 { (parts[0], parts[1]) } else { ("", "") };
        let bad = || http_error("http.client.BadStatusLine", &line);
        if !version.starts_with("HTTP/") {
            return Err(bad());
        }
        let status = match py_int(status, 10) {
            Some(s) if (100..=999).contains(&s) => s,
            _ => return Err(bad()),
        };
        if status != 100 {
            break (version.to_string(), status);
        }
        r.headers().await?;
        interim += 1;
        if interim >= 100 {
            return Err(http_error("http.client.HTTPException", "got more than 100 interim responses"));
        }
    };
    if !(version == "HTTP/1.0" || version == "HTTP/0.9" || version.starts_with("HTTP/1.")) {
        return Err(http_error("http.client.UnknownProtocol", &version));
    }
    let headers = r.headers().await?;
    let chunked = header_get(&headers, "transfer-encoding").map(|v| !v.is_empty() && text::lower(&v) == "chunked").unwrap_or(false);
    let mut length = match header_get(&headers, "content-length") {
        Some(v) if !v.is_empty() && !chunked => py_int(text::strip(&v), 10).filter(|n| *n >= 0),
        _ => None,
    };
    if status == 204 || status == 304 || (100..200).contains(&status) {
        length = Some(0);
    }
    // urllib: anything but 2xx is an HTTPError (an OSError); redirects are not followed here.
    if !(200..300).contains(&status) {
        return Err(Stop::Os { errno: 0, strerror: format!("HTTP Error {status}") });
    }
    let data = if chunked {
        let mut value: Vec<u8> = Vec::new();
        let mut chunk_left: Option<i128> = None;
        loop {
            let left = match chunk_left {
                Some(n) if n != 0 => n,
                _ => {
                    if chunk_left.is_some() {
                        r.safe_read(2).await.map_err(|e| match e {
                            Stop::Py { kind: "http.client.IncompleteRead", .. } => incomplete(value.len(), None),
                            other => other,
                        })?;
                    }
                    let mut line = r.readline(MAXLINE + 1).await?;
                    if line.len() > MAXLINE {
                        return Err(http_error("http.client.LineTooLong", "chunk size"));
                    }
                    if let Some(i) = line.iter().position(|&b| b == b';') {
                        line.truncate(i);
                    }
                    let size = std::str::from_utf8(&line).ok().and_then(|t| py_int(t, 16)).ok_or_else(|| incomplete(value.len(), None))?;
                    if size == 0 {
                        // _read_and_discard_trailer
                        let mut trailers = 0;
                        loop {
                            let t = r.readline(MAXLINE + 1).await?;
                            if t.len() > MAXLINE {
                                return Err(http_error("http.client.LineTooLong", "trailer line"));
                            }
                            if matches!(t.as_slice(), b"\r\n" | b"\n" | b"") {
                                break;
                            }
                            trailers += 1;
                            if trailers > MAXHEADERS {
                                return Err(http_error("http.client.HTTPException", &format!("got more than {MAXHEADERS} trailers")));
                            }
                        }
                        break;
                    }
                    size
                }
            };
            if left < 0 {
                // _safe_read(negative) reads to the end; the next CRLF is then missing.
                value.extend(r.read(None).await?);
                return Err(incomplete(value.len(), None));
            }
            let piece = r.safe_read(left as usize).await.map_err(|e| match e {
                Stop::Py { kind: "http.client.IncompleteRead", .. } => incomplete(value.len(), None),
                other => other,
            })?;
            value.extend(piece);
            chunk_left = Some(0);
        }
        value
    } else {
        match length {
            None => r.read(None).await?,
            Some(n) => r.safe_read(n as usize).await?,
        }
    };
    pyobj::loads_bytes(&data, &pyobj::Loads::default()).map_err(|e| match e.kind {
        "RecursionError" => Stop::Py { kind: "RecursionError", args: vec![Value::String(e.msg.clone())] },
        _ => Stop::Fail(Fail::Value(e.msg.clone())),
    })
}

/// The context window `/api/show` gives for `model` (`model_info`'s `<arch>.context_length`; the
/// embedded engine writes the window it serves the model at). `None` on any failure or when absent:
/// the caller keeps its measured table. Never cached: the person may change the model or the
/// memory in Settings between two jobs.
pub async fn served_context(model: &str, port: u16) -> Option<i64> {
    let reply = show(port, model).await.ok()?;
    served_context_of(&reply)
}

/// [`served_context`] on a decoded `/api/show` reply.
pub fn served_context_of(reply: &Value) -> Option<i64> {
    reply.get("model_info")?.as_object()?.iter()
        .find(|(key, _)| key.as_str() == "context_length" || key.ends_with(".context_length"))
        .and_then(|(_, value)| value.as_i64())
        .filter(|n| *n > 0)
}

/// Whether the model reasons (Ollama's declared capabilities); Ollama refuses think=true for a
/// model that does not (Qwen3-Coder-Next, 2026-10-24). Unknown or unreachable: True, as before.
pub async fn thinking_supported(model: &str, port: u16, cache: &Map<String, Value>) -> Result<Thinks, Raised> {
    if let Some(v) = cache.get(model) {
        return Ok(Thinks { value: py::truthy(v), cache: false });
    }
    let reply = match show(port, model).await {
        Ok(v) => v,
        // except (OSError, ValueError, AttributeError): return True
        Err(Stop::Os { .. } | Stop::Fail(_)) => return Ok(Thinks { value: true, cache: false }),
        Err(stop) => return Err(raise_for(stop, Map::new(), false)),
    };
    if !pyobj::is_dict(&reply) {
        return Ok(Thinks { value: true, cache: false }); // AttributeError: no .get
    }
    match dict_get(&reply, "capabilities") {
        Some(Value::Array(items)) => Ok(Thinks { value: items.iter().any(|i| i.as_str() == Some("thinking")), cache: true }),
        _ => Ok(Thinks { value: true, cache: false }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use earendel_core::ollama_stream::MAX_PLAN_BYTES;
    use earendel_core::ollama_stream::NoSink;
    use tokio::net::TcpListener;

    /// The embedded engine writes the window it serves a model at as `<arch>.context_length`
    /// (engine facade.rs `show`); a reply without one, or with nonsense, is unknown.
    #[test]
    fn the_served_window_is_read_from_show() {
        assert_eq!(served_context_of(&json!({"model_info": {"general.architecture": "gemma4", "gemma4.context_length": 65536}})), Some(65536));
        assert_eq!(served_context_of(&json!({"model_info": {".context_length": 131072}})), Some(131072), "no architecture in the file");
        assert_eq!(served_context_of(&json!({"model_info": {}})), None, "a cloud model");
        assert_eq!(served_context_of(&json!({"model_info": {"x.context_length": 0}})), None);
        assert_eq!(served_context_of(&json!({"capabilities": ["tools"]})), None);
    }

    /// A fake Ollama: reads one request, sends `reply` in small pieces, then closes or, with
    /// `stall`, waits for the client to close. Returns the request and whether the client closed.
    async fn serve(reply: Vec<u8>, stall: bool) -> (u16, tokio::task::JoinHandle<(Vec<u8>, bool)>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") || !body_complete(&request) {
                let n = s.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
            }
            for piece in reply.chunks(13) {
                if s.write_all(piece).await.is_err() {
                    return (request, true);
                }
            }
            let mut closed = !stall;
            if stall {
                closed = matches!(s.read(&mut buf).await, Ok(0) | Err(_));
            }
            (request, closed)
        });
        (port, task)
    }

    fn body_complete(request: &[u8]) -> bool {
        let text = String::from_utf8_lossy(request);
        let Some((head, body)) = text.split_once("\r\n\r\n") else { return false };
        let length = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
        body.len() >= length
    }

    fn turn(port: u16, timeout: f64) -> ChatTurn {
        ChatTurn {
            model: "m".into(),
            messages: json!([{"role": "user", "content": "caffè"}]),
            tools: json!([]),
            timeout: Some(timeout),
            port,
            format_schema: None,
            think: json!(false),
            num_predict: json!(8192),
            num_ctx: Value::Null,
            model_sampling: false,
            think_budget: None,
            actor_num_ctx: json!(crate::developer_tools::actor_num_ctx()),
            keep_alive: json!(KEEP_ALIVE),
            stream_limit: stream::STREAM_LIMIT_BYTES,
            max_plan_bytes: MAX_PLAN_BYTES,
            silence_s: None,
            options: Default::default(),
            wire: Wire::Ollama,
        }
    }

    #[test]
    fn a_light_turn_without_an_explicit_window_uses_its_shipped_window() {
        let mut t = turn(0, 1.0);
        t.model = "qwen3.5:9b".into();
        let req: Value = serde_json::from_slice(&t.request()).unwrap();
        assert_eq!(req["options"]["num_ctx"], 32768);
    }

    #[test]
    fn a_request_too_large_for_the_serving_model_ends_as_a_context_error() {
        let Raised(error) = raise_for(Stop::Refused { status: 413, error: "The prompt has no room for an answer".into() }, Map::new(), false);
        assert_eq!(error["args"][0], "project_context_too_large");
        assert_eq!(error["metrics"]["upstream_status"], 413);
    }

    fn chunked(body: &[u8]) -> Vec<u8> {
        let mut out = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        for piece in body.chunks(11) {
            out.extend(format!("{:x};fixture=yes\r\n", piece.len()).bytes());
            out.extend_from_slice(piece);
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(b"0\r\nX-Fixture: done\r\n\r\n");
        out
    }

    fn never() -> impl Future<Output = ()> {
        std::future::pending()
    }

    #[test]
    fn a_job_turn_identifies_its_chat_to_the_engine() {
        let turn = turn(1, 1.0);
        let tagged: Value = serde_json::from_slice(&turn.request_with_budget(None, Some("chat-X"), Some("native-lease"), Some("reply-X"))).unwrap();
        assert_eq!(tagged["earendel_job_chat"], "chat-X");
        assert_eq!(tagged[JOB_ANSWER], "reply-X");
        assert_eq!(tagged["earendel_job_id"], "native-lease");
        let unbound: Value = serde_json::from_slice(&turn.request()).unwrap();
        assert!(unbound.get(JOB_ANSWER).is_none());
        assert!(unbound.get("earendel_job_chat").is_none());
        assert!(unbound.get("earendel_job_id").is_none());
    }

    #[test]
    fn direct_job_budget_reaches_the_facade_without_changing_ollama_model_options() {
        use crate::jobs_host::{Callable, Scope};
        crate::bridge::block_on(async {
            let (port, server) = serve(chunked(b"{\"done\":true,\"done_reason\":\"stop\",\"message\":{\"content\":\"ok\"}}\n"), false).await;
            let mut chat = crate::job_runner::ChatFn::new(port);
            chat.engine_job_id = Some("native-lease");
            let options = Map::from_iter([("thinking_budget_tokens".into(), json!(0)), ("think".into(), json!(false))]);
            chat.call(vec![json!("m"),json!([{"role":"user","content":"hello"}]),json!([])], options, Scope::default()).await.unwrap();
            let (request, _) = server.await.unwrap();
            let req = String::from_utf8(request).unwrap();
            let body: Value = serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(body["earendel_job_id"], "native-lease");
            assert_eq!(body["thinking_budget_tokens"], json!(0));
            assert!(body["options"].get("thinking_budget_tokens").is_none());
        });
    }

    /// A job on a cloud model is one of Earendel's own callers: its requests carry the engine's cloud
    /// pass, which the engine requires for a cloud model. A local model's request never carries it.
    #[test]
    fn a_cloud_model_request_carries_the_cloud_pass_and_a_local_one_never() {
        let pass = "ab".repeat(32);
        let cloud = request_head(11434, 7, "cloud/anthropic/claude-sonnet-5-5", Some(&pass));
        assert_eq!(cloud, format!("POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1:11434\r\nContent-Type: application/json\r\nContent-Length: 7\r\nX-Earendel-Cloud: {pass}\r\nConnection: close\r\n\r\n"));
        for model in ["qwen3.6:35b-coding", "m", "cloudy:1b"] {
            assert!(!request_head(11434, 7, model, Some(&pass)).contains("X-Earendel-Cloud"), "{model}");
        }
        assert!(!request_head(11434, 7, "cloud/anthropic/claude-sonnet-5-5", None).contains("X-Earendel-Cloud"));
        assert_eq!(pass_for("qwen3.6:35b-coding"), None, "the pass is not even read for a local model");
    }

    #[test]
    fn the_direct_wire_is_used_only_when_set_and_only_for_a_local_model() {
        assert_eq!(Wire::chosen("inkling-2-mini:q8_0", None), Wire::Ollama, "off by default");
        assert_eq!(Wire::chosen("inkling-2-mini:q8_0", Some("direct")), Wire::Direct);
        assert_eq!(Wire::chosen("inkling-2-mini:q8_0", Some("ollama")), Wire::Ollama);
        assert_eq!(Wire::chosen("cloud/anthropic/claude-sonnet-5-5", Some("direct")), Wire::Ollama);
    }

    /// The direct wire's request: OpenAI's chat body (messages as llama-server reads them: reasoning as
    /// `reasoning_content`, tool calls with ids and their arguments as text, results paired by id), the
    /// job's own marks and controls beside it (the facade applies them), no Ollama `options`.
    #[test]
    fn a_direct_turn_sends_openai_messages_and_the_jobs_controls() {
        let mut t = turn(0, 1.0);
        t.wire = Wire::Direct;
        t.num_ctx = json!(65536);
        t.think = json!("high");
        t.messages = json!([
            {"role": "user", "content": "go"},
            {"role": "assistant", "content": "", "thinking": "plan", "tool_calls": [{"function": {"name": "read_file", "arguments": {"path": "a.rs"}}}]},
            {"role": "tool", "tool_name": "read_file", "content": "x"},
        ]);
        let body: Value = serde_json::from_slice(&t.request_with_budget(Some(64), Some("chat-1"), Some("job-1"), Some("m-1"))).unwrap();
        assert_eq!(body["messages"][1], json!({"role": "assistant", "content": "", "reasoning_content": "plan",
            "tool_calls": [{"id": "call_1_0", "type": "function", "function": {"name": "read_file", "arguments": "{\"path\":\"a.rs\"}"}}]}));
        assert_eq!(body["messages"][2], json!({"role": "tool", "content": "x", "tool_call_id": "call_1_0", "name": "read_file"}));
        assert_eq!(body["stream"], true);
        assert_eq!(body["max_tokens"], 8192);
        assert_eq!(body["temperature"], 0);
        assert_eq!(body["num_ctx"], 65536);
        assert_eq!(body["think"], "high");
        assert_eq!(body["keep_alive"], KEEP_ALIVE);
        assert_eq!(body["thinking_budget_tokens"], 64);
        assert_eq!((body[JOB_MARK].clone(), body["earendel_job_id"].clone(), body["earendel_job_chat"].clone(), body[JOB_ANSWER].clone()),
                   (json!(true), json!("job-1"), json!("chat-1"), json!("m-1")));
        assert!(body.get("options").is_none(), "{body}");
        t.format_schema = Some(json!({"type": "object"}));
        let body: Value = serde_json::from_slice(&t.request()).unwrap();
        assert_eq!(body["response_format"], json!({"type": "json_schema", "json_schema": {"name": "response", "schema": {"type": "object"}, "strict": true}}));
    }

    /// One whole turn on the direct wire: POST /v1/chat/completions, llama-server's chunks as the facade
    /// relays them (a heartbeat comment, the call in pieces, the closing chunk), the same reply as the
    /// Ollama wire's, and the counts with the cached prompt once.
    #[test]
    fn a_direct_turn_reads_the_facades_sse_into_the_same_reply() {
        crate::bridge::block_on(async {
            let chunks = [
                json!({"model": "m", "choices": [{"index": 0, "delta": {"role": "assistant", "content": null}}]}),
                json!({"model": "m", "choices": [{"index": 0, "delta": {"content": "ok "}}]}),
                json!({"model": "m", "choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "id": "c9", "type": "function", "function": {"name": "list_files"}}]}}]}),
                json!({"model": "m", "choices": [{"index": 0, "delta": {"tool_calls": [{"index": 0, "function": {"arguments": "{}"}}]}}]}),
                json!({"model": "m", "choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
                json!({"model": "m", "choices": [], "usage": {"prompt_tokens": 50, "completion_tokens": 9}, "timings": {"prompt_n": 10, "cache_n": 40, "predicted_n": 9}}),
                json!({"model": "m", "choices": [], "earendel": {"done_reason": "stop"}}),
            ];
            let mut sse = String::from(": earendel\n\n");
            for c in chunks {
                sse.push_str(&format!("data: {c}\n\n"));
            }
            sse.push_str("data: [DONE]\n\n");
            let reply = chunked(sse.as_bytes());
            let (port, server) = serve(reply, false).await;
            let mut t = turn(port, 5.0);
            t.wire = Wire::Direct;
            let (reply, metrics) = chat_turn(&t, &mut NoSink, never()).await.unwrap();
            assert_eq!(reply["content"], "ok ");
            assert_eq!(reply["tool_calls"], json!([{"id": "c9", "function": {"index": 0, "name": "list_files", "arguments": {}}}]));
            assert_eq!(reply["done_reason"], "stop");
            assert_eq!((metrics["prompt_eval_count"].clone(), metrics["prompt_cached_count"].clone(), metrics["eval_count"].clone()), (json!(10), json!(40), json!(9)));
            let (request, _) = server.await.unwrap();
            let request = String::from_utf8(request).unwrap();
            assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"), "{request}");
        });
    }

    /// An OpenAI-style refusal (`{"error": {"message": …}}`) keeps the engine's words too (final27t).
    #[test]
    fn a_refusal_with_an_error_object_keeps_its_message() {
        crate::bridge::block_on(async {
            let body = r#"{"error":{"message":"the context is full","type":"exceed_context_size_error"}}"#.as_bytes();
            let mut reply = format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
            reply.extend_from_slice(body);
            let (port, _) = serve(reply, false).await;
            let mut t = turn(port, 5.0);
            t.wire = Wire::Direct;
            let Raised(e) = chat_turn(&t, &mut NoSink, never()).await.unwrap_err();
            assert_eq!(e["metrics"]["upstream_error"], "the context is full", "{e:?}");
        });
    }

    /// test_developer_tools.ChatTransportTests.test_stream_accumulates_tool_calls_and_metrics,
    /// with a chunked body and the exact request bytes.
    #[test]
    fn chat_turn_streams_tool_calls_and_sends_python_bytes() {
        crate::bridge::block_on(async {
            let body = b"{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"ok \"}}\n{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"\",\"tool_calls\":[{\"function\":{\"name\":\"list_files\",\"arguments\":{}}}]}}\n{\"model\":\"m\",\"done\":true,\"done_reason\":\"stop\",\"eval_count\":9,\"message\":{\"content\":\"\"}}\n";
            let (port, server) = serve(chunked(body), false).await;
            let (reply, metrics) = chat_turn(&turn(port, 5.0), &mut NoSink, never()).await.unwrap();
            assert_eq!(reply["content"], "ok ");
            assert_eq!(reply["tool_calls"][0]["function"]["name"], "list_files");
            assert_eq!((reply["done_reason"].clone(), metrics["eval_count"].clone()), (json!("stop"), json!(9)));
            // Python counts json.dumps(tool_calls or []) for every frame: "[]" is 2 bytes.
            assert_eq!(metrics["outputbytes"], json!(3 + 2 + "[{\"function\": {\"name\": \"list_files\", \"arguments\": {}}}]".len() + 2));
            let (request, _) = server.await.unwrap();
            let body = "{\"model\": \"m\", \"messages\": [{\"role\": \"user\", \"content\": \"caffè\"}], \"tools\": [], \"earendel_job\": true, \"stream\": true, \"think\": false, \"options\": {\"num_ctx\": 262144, \"num_predict\": 8192, \"temperature\": 0}, \"keep_alive\": \"30m\"}";
            let head = format!("POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            assert_eq!(String::from_utf8(request).unwrap(), head + body);
        });
    }

    /// Live final27t, 2026-11-03: the engine answered 503 while Heavy waited for memory, and the job
    /// saw only local_model_failed. The status and the engine's words come with the error.
    #[test]
    fn a_refused_request_keeps_the_status_and_the_engines_words() {
        crate::bridge::block_on(async {
            let body = "{\"error\":\"Arc Heavy aspetta che il Mac liberi memoria\"}".as_bytes();
            let mut reply = format!("HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
            reply.extend_from_slice(body);
            let (port, _) = serve(reply, false).await;
            let Raised(e) = chat_turn(&turn(port, 5.0), &mut NoSink, never()).await.unwrap_err();
            assert_eq!(e["args"], json!(["local_model_failed"]));
            assert_eq!(e["metrics"]["upstream_status"], json!(503), "{e:?}");
            assert_eq!(e["metrics"]["upstream_error"], "Arc Heavy aspetta che il Mac liberi memoria");
        });
    }

    #[test]
    fn a_dead_engine_before_the_response_head_is_reported() {
        crate::bridge::block_on(async {
            let (port, peer) = serve(Vec::new(), true).await;
            let mut t = turn(port, 1.5);
            t.silence_s = Some(0.1);
            let Raised(error) = chat_turn(&t, &mut NoSink, never()).await.unwrap_err();
            assert_eq!(error["args"], json!([stream::ENGINE_SILENT]));
            assert!(peer.await.unwrap().1);
        });
    }

    #[test]
    fn a_slow_model_may_keep_loading_while_its_engine_answers() {
        crate::bridge::block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                let (mut model, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !body_complete(&request) {
                    assert!(model.read_buf(&mut request).await.unwrap() > 0);
                }
                for _ in 0..3 {
                    let (mut probe, _) = listener.accept().await.unwrap();
                    let mut head = Vec::new();
                    while !body_complete(&head) {
                        assert!(probe.read_buf(&mut head).await.unwrap() > 0);
                    }
                    assert!(head.starts_with(b"GET /api/version "));
                    probe.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").await.unwrap();
                }
                let body = r#"{"model":"m","done":true,"message":{"content":"ready"}}"#;
                model.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}\n", body.len() + 1).as_bytes()).await.unwrap();
            });
            let mut t = turn(port, 2.0);
            t.silence_s = Some(0.1);
            assert_eq!(chat_turn(&t, &mut NoSink, never()).await.unwrap().0["content"], "ready");
            server.await.unwrap();
        });
    }

    #[test]
    fn a_refusal_is_reported_even_when_the_connection_stays_open() {
        crate::bridge::block_on(async {
            for body in [r#"{"error":"model unavailable"}"#, ""] {
                let reply = format!("HTTP/1.1 503 Service Unavailable\r\nContent-Length: 29\r\n\r\n{body}");
                let (port, peer) = serve(reply.into_bytes(), true).await;
                let mut t = turn(port, 0.8);
                // A complete rejection is available immediately. For an incomplete one,
                // use the diagnostic inactivity timeout while preserving the 503.
                t.silence_s = Some(if body.is_empty() { 0.1 } else { 2.0 });
                let Raised(e) = chat_turn(&t, &mut NoSink, never()).await.unwrap_err();
                assert_eq!(e["metrics"]["upstream_status"], 503, "{e:?}");
                if !body.is_empty() {
                    assert_eq!(e["metrics"]["upstream_error"], "model unavailable");
                }
                assert!(peer.await.unwrap().1);
            }
        });
    }

    /// test_developer_tools.ChatTransportTests.test_stream_error_and_incomplete_stream_fail.
    #[test]
    fn error_frame_after_200_and_incomplete_stream() {
        crate::bridge::block_on(async {
            let body = b"{\"error\":\"runner crashed\"}\n";
            let mut reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
            reply.extend_from_slice(body);
            let (port, _) = serve(reply, false).await;
            let Raised(e) = chat_turn(&turn(port, 5.0), &mut NoSink, never()).await.unwrap_err();
            assert_eq!(e["args"], json!(["local_model_failed"]));
            assert_eq!(e["metrics"]["upstream_error"], "runner crashed");
            let (port, _) = serve(b"HTTP/1.1 200 OK\r\n\r\n{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"x\"}}\n".to_vec(), false).await;
            let Raised(e) = chat_turn(&turn(port, 5.0), &mut NoSink, never()).await.unwrap_err();
            assert_eq!(e["args"], json!(["local_model_incomplete"]));
        });
    }

    /// Founder decision 2026-11-29: a turn is stopped when the engine sends nothing at all (no token,
    /// no heartbeat) for the silence window, not by a clock on a working model: `engine_silent`; a stream
    /// that keeps sending, however slowly, is read to its end.
    #[test]
    fn a_silent_engine_stops_the_turn_and_a_slow_one_does_not() {
        crate::bridge::block_on(async {
            let (port, _) = serve(b"HTTP/1.1 200 OK\r\n\r\n{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"x\"}}\n".to_vec(), true).await;
            let mut quiet = turn(port, 30.0);
            quiet.silence_s = Some(0.3);
            let started = Instant::now();
            let Raised(e) = chat_turn(&quiet, &mut NoSink, never()).await.unwrap_err();
            assert_eq!(e["args"], json!(["engine_silent"]), "{e:?}");
            assert!(started.elapsed() < Duration::from_secs(10));
            // Slow but steady: a frame every 0.2 s for 1.2 s, under a 0.5 s window.
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                let (mut s, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 8192];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
                for _ in 0..6 {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    let _ = s.write_all(b"{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"\"}}\n").await;
                }
                let _ = s.write_all(b"{\"model\":\"m\",\"done\":true,\"message\":{\"content\":\"ok\"}}\n").await;
            });
            let mut slow = turn(port, 30.0);
            slow.silence_s = Some(0.5);
            let (reply, _) = chat_turn(&slow, &mut NoSink, never()).await.unwrap();
            assert_eq!(reply["content"], json!("ok"));
        });
    }

    /// Review of 575cedd6: a turn offered no tool writes its page as text, where a line may repeat by
    /// design (a grid of identical cells): its text is not watched for repetition; a tool turn's is.
    #[test]
    fn a_page_written_as_text_may_repeat_a_line() {
        crate::bridge::block_on(async {
            let mut body = String::new();
            for _ in 0..64 {
                body.push_str(&format!("{}\n", json!({"model": "m", "done": false, "message": {"content": "<div class=\"cell\"></div>\n"}})));
            }
            body.push_str(&format!("{}\n", json!({"model": "m", "done": true, "message": {"content": ""}})));
            let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes();
            let (port, _) = serve(reply.clone(), false).await;
            let (page, _) = chat_turn(&turn(port, 5.0), &mut NoSink, never()).await.unwrap();
            assert_eq!(page["content"].as_str().unwrap().lines().count(), 64);
            let (port, _) = serve(reply, false).await;
            let mut tooled = turn(port, 5.0);
            tooled.tools = json!([{"type": "function", "function": {"name": "write_file"}}]);
            let Raised(e) = chat_turn(&tooled, &mut NoSink, never()).await.unwrap_err();
            assert_eq!(e["args"], json!(["model_repeating"]));
        });
    }

    struct Structured;

    impl PlanHooks for Structured {
        fn schema(&mut self, _profile: &str) -> Result<Value, Raised> {
            unreachable!("structured calls bring their schema")
        }
        fn finish(&mut self, value: Value, _m: Option<bool>) -> Result<Value, HookRaise> {
            Ok(value)
        }
    }

    fn plan(port: u16, timeout: f64) -> PlanCall {
        PlanCall {
            assistant_message_id: None,
            model: "m".into(),
            messages: json!([]),
            timeout: Some(timeout),
            port,
            model_default_thinking: json!(false),
            response_profile: json!("structured"),
            response_schema: json!({"type": "object"}),
            validator: "callable".into(),
            structured_presence_penalty: Value::Null,
            structured_thinking: json!(true),
            max_plan_bytes: MAX_PLAN_BYTES,
        }
    }

    #[test]
    fn a_bound_plan_identifies_its_answer_to_the_engine() {
        crate::bridge::block_on(async {
            let frame = json!({"model":"m","done":true,"message":{"content":"{}"}});
            let (port, server) = serve(chunked(format!("{frame}\n").as_bytes()), false).await;
            let mut call = plan(port, 5.0);
            call.assistant_message_id = Some("plan-reply".into());
            generate_plan(&call, &mut Structured, &mut NoSink, never()).await.unwrap();
            let (raw, _) = server.await.unwrap();
            let raw = String::from_utf8(raw).unwrap();
            let sent: Value = serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(sent[JOB_MARK], true);
            assert_eq!(sent[JOB_ANSWER], "plan-reply");
        });
    }

    /// test_developer_transport: test_cancellation_after_partial_output_closes_socket_no_plan and
    /// test_outer_owner_timeout_preserves_partial_counts_in_cancellation_cause (the Python
    /// CancelledError carries the snapshot): cancelling drops the socket and keeps the counts.
    #[test]
    fn cancellation_closes_the_socket_and_keeps_the_snapshot() {
        crate::bridge::block_on(async {
            let (port, server) = serve(b"HTTP/1.1 200 OK\r\n\r\n{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"{\",\"thinking\":\"t\"}}\n".to_vec(), true).await;
            let cancel = tokio::time::sleep(Duration::from_millis(100));
            let Raised(e) = generate_plan(&plan(port, 60.0), &mut Structured, &mut NoSink, cancel).await.unwrap_err();
            assert_eq!(e["kind"], "CancelledError");
            assert_eq!(e["metrics"]["outputbytes"], 1);
            assert_eq!(e["metrics"]["thinkingbytes"], 1);
            assert!(!e["metrics"]["firstcontent_ms"].is_null());
            let (request, closed) = tokio::time::timeout(Duration::from_secs(2), server).await.unwrap().unwrap();
            assert!(closed);
            let (_, payload) = std::str::from_utf8(&request).unwrap().split_once("\r\n\r\n").unwrap();
            let body: Value = serde_json::from_str(payload).unwrap();
            assert_eq!(body[LOCAL_JOB_CALL_MARK], true);
            assert!(body.get(JOB_MARK).is_none());
        });
    }

    /// test_developer_transport.test_timeout_has_safe_partial_metrics_and_closes_owned_socket
    /// (chunked framing case).
    #[test]
    fn timeout_keeps_partial_metrics_and_closes() {
        crate::bridge::block_on(async {
            let (port, server) = serve(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n10000\r\n{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"{\\\"files\\\":\",\"thinking\":\"secret thought\"}}\n".to_vec(), true).await;
            let Raised(e) = generate_plan(&plan(port, 0.1), &mut Structured, &mut NoSink, never()).await.unwrap_err();
            assert_eq!((e["kind"].clone(), e["args"].clone()), (json!("TimeoutError"), json!(["local_model_timeout"])));
            assert_eq!(e["metrics"]["outputbytes"], "{\"files\":".len());
            assert_eq!(e["metrics"]["thinkingbytes"], "secret thought".len());
            assert_eq!(e["metrics"]["thinking_sha256"], pycompat::text::sha256_hex(b"secret thought"));
            assert!(tokio::time::timeout(Duration::from_secs(2), server).await.unwrap().unwrap().1);
        });
    }

    /// test_rea_generation_options.test_invalid_options_and_nonstructured_profile_fail_before_socket.
    #[test]
    fn settings_fail_before_connecting() {
        crate::bridge::block_on(async {
            for bad in [json!(true), json!(1), json!(1.5), json!(-1), json!("0"), json!({}), json!([])] {
                let mut c = plan(1, 5.0);
                c.structured_presence_penalty = bad;
                let Raised(e) = generate_plan(&c, &mut Structured, &mut NoSink, never()).await.unwrap_err();
                assert_eq!(e["args"], json!(["invalid_generation_settings"]));
            }
            let mut c = plan(1, 5.0);
            c.response_profile = json!("shell");
            let Raised(e) = generate_plan(&c, &mut Structured, &mut NoSink, never()).await.unwrap_err();
            assert_eq!(e["args"], json!(["invalid_response_profile"]));
        });
    }

    /// test_developer_tools.ChatTransportTests.test_reasoning_is_asked_only_of_models_that_reason.
    #[test]
    fn thinking_supported_reads_chunked_capabilities() {
        crate::bridge::block_on(async {
            let body = b"{\"capabilities\": [\"completion\", \"tools\"]}";
            let mut reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n", body.len()).into_bytes();
            reply.extend_from_slice(body);
            reply.extend_from_slice(b"\r\n0\r\n\r\n");
            let (port, server) = serve(reply, false).await;
            assert_eq!(thinking_supported("coder", port, &Map::new()).await.unwrap(), Thinks { value: false, cache: true });
            let (request, _) = server.await.unwrap();
            assert!(request.starts_with(b"POST /api/show HTTP/1.1\r\nAccept-Encoding: identity\r\nContent-Length: 18\r\n"));
            assert!(request.ends_with(b"User-Agent: Python-urllib/3.12\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"model\": \"coder\"}"));
            // Unreachable: True, not cached.
            assert_eq!(thinking_supported("unknown", 1, &Map::new()).await.unwrap(), Thinks { value: true, cache: false });
            let cached: Map<String, Value> = [("coder".to_string(), json!(false))].into_iter().collect();
            assert_eq!(thinking_supported("coder", 1, &cached).await.unwrap(), Thinks { value: false, cache: false });
        });
    }

    #[test]
    fn heads_parse_like_python() {
        assert!(parse_head(b"HTTP/1.1 0200 OK\r\nA: 1\r\n\r\n", true).is_ok());
        assert_eq!(parse_head(b"HTTP/1.1 \xb200 OK\r\n\r\n", false).unwrap_err(), Fail::Value("invalid literal for int() with base 10: '\u{b2}00'".into()));
        assert_eq!(parse_head(b"HTTP/2 200 OK\r\n\r\n", true).unwrap_err(), code(stream::INVALID_UPSTREAM));
        assert!(parse_head(b"HTTP/2 200 OK\r\n\r\n", false).is_ok());
        assert_eq!(parse_head(b"HTTP/1.1 200 OK\r\nA: 1\r\na: 2\r\n\r\n", true).unwrap_err(), code(stream::INVALID_UPSTREAM));
        assert_eq!(parse_head(b"HTTP/1.1 200 OK\r\nA: 1\r\na: 2\r\n\r\n", false).unwrap()["a"], "2");
        assert_eq!(parse_head(b"HTTP/1.1 404 Not Found\r\n\r\n", false).unwrap_err(), code(stream::MODEL_FAILED));
        assert_eq!(parse_head(b"HTTP/1.1 200 OK\r\nno colon\r\n\r\n", false).unwrap_err(), code(stream::INVALID_UPSTREAM));
        assert_eq!(parse_head(b"HTTP/1.1 200 OK\r\nX: caf\xe9\xa0\r\n\r\n", false).unwrap()["x"], "caf\u{e9}");
    }

    #[test]
    fn refused_connection_is_python_oserror() {
        crate::bridge::block_on(async {
            let Raised(e) = chat_turn(&turn(1, 5.0), &mut NoSink, never()).await.unwrap_err();
            assert_eq!(e["kind"], "OSError");
            assert_eq!(e["args"], json!([61, "Connect call failed ('127.0.0.1', 1)"]));
            assert!(e.get("metrics").is_none());
        });
    }
}
