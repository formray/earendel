//! Pure decoders for the developer job's model transport (seam S3), ported from
//! `developer_jobs._read_http_body`, the `decode_line` closure of `developer_tools.chat_turn` and
//! the `decode_line` closure of `developer_jobs.generate_plan`.
//!
//! All three are byte-fed state machines with no I/O, so the async client (`earendel-job`'s
//! `ollama`) only moves bytes. Outcomes are the host's named error codes, which job receipts and
//! `tests/test_developer_transport.py` depend on. Frames are decoded with Python's own
//! `json.loads` semantics (`developer_context::pyobj`): NaN, Infinity and lone surrogates are
//! accepted by the parser and fail (or pass) where Python's later checks make them fail.

use crate::developer_context::pyobj::{self, PyStr};
use crate::py;
use pycompat::json::{dumps_utf8, write_str};
use pycompat::text::sha256_hex;
use serde_json::{Map, Value};

pub const MAX_PLAN_BYTES: usize = 1024 * 1024;
pub const STREAM_LIMIT_BYTES: usize = 48 * 1024 * 1024;
/// `asyncio.open_connection(..., limit=2 * MAX_PLAN_BYTES)`: the StreamReader line limit.
pub const READER_LIMIT: usize = 2 * MAX_PLAN_BYTES;
/// `reader.read(min(size, 65536))`: the largest piece `_read_http_body` yields.
pub const READ_PIECE: usize = 65536;

pub const TRUNCATED: &str = "local_model_truncated";
pub const INVALID_UPSTREAM: &str = "invalid_upstream_response";
pub const TOO_LARGE: &str = "model_output_too_large";
pub const MODEL_INVALID: &str = "local_model_invalid";
pub const MODEL_FAILED: &str = "local_model_failed";
pub const THINKING_BUDGET: &str = "thinking_budget";
pub const INCOMPLETE: &str = "local_model_incomplete";
/// The model repeats the same line or block of lines over and over ([`Repeats`]): the turn is stopped
/// as degenerate, by what it produces, never by a clock (founder decision 2026-11-29).
pub const REPEATING: &str = "model_repeating";
/// The engine sent nothing at all for a long while, its progress reports included (the job's
/// transport, `earendel-job` ollama.rs): it is not working on the turn.
pub const ENGINE_SILENT: &str = "engine_silent";
/// `StreamReader.readline` past its limit raises `ValueError` with LimitOverrunError's message.
pub const LINE_FOUND_TOO_LONG: &str = "Separator is found, but chunk is longer than limit";
pub const LINE_NOT_FOUND: &str = "Separator is not found, and chunk exceed the limit";

/// An exception raised by a host callback (the progress observer), handed back unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct HookRaise {
    /// The exception object, as the callback bridge's handle.
    pub object: Value,
    /// `isinstance(error, ValueError)`, `TimeoutError`, `(IncompleteReadError, LimitOverrunError)`:
    /// the except clauses of the Python transport that would catch it.
    pub value_error: bool,
    pub timeout: bool,
    pub incomplete: bool,
}

/// How a decoder step fails, as the Python code raises it.
#[derive(Debug, Clone, PartialEq)]
pub enum Fail {
    /// `ValueError(message)`: the host's codes, or a message Python's own code raises.
    Value(String),
    /// `UnicodeEncodeError('utf-8', text, start, end, 'surrogates not allowed')` from `str.encode()`.
    Encode { text: Vec<u32>, start: usize, end: usize },
    /// The progress observer raised.
    Hook(HookRaise),
}

pub fn code(c: &str) -> Fail {
    Fail::Value(c.to_string())
}

impl Fail {
    /// The `ValueError` message, when this is one.
    pub fn value(&self) -> Option<&str> {
        match self {
            Fail::Value(m) => Some(m),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Body {
    SizeLine,
    Data(usize),
    DataEnd,
    Trailer(usize),
    Length(usize),
    UntilClose,
    Done,
}

/// `_read_http_body`: bounded decoded HTTP body fragments, without buffering a full response.
#[derive(Debug)]
pub struct BodyReader {
    state: Body,
    pending: Vec<u8>,
    total: usize,
    limit: usize,
    line_limit: usize,
}

/// Python's `int(str)` refuses more than 4,300 decimal digits.
fn int_digits_error(digits: usize) -> Fail {
    Fail::Value(format!(
        "Exceeds the limit (4300 digits) for integer string conversion: value has {digits} digits; use sys.set_int_max_str_digits() to increase the limit"
    ))
}

impl BodyReader {
    /// `headers` are lower-cased names with stripped values, as the Python head parsers make
    /// them; `limit` bounds the body, `line_limit` is the StreamReader limit for its lines.
    pub fn new(headers: &Map<String, Value>, limit: usize, line_limit: usize) -> Result<BodyReader, Fail> {
        let transfer = headers.get("transfer-encoding").and_then(Value::as_str).unwrap_or("").to_lowercase();
        if !transfer.is_empty() && transfer != "chunked" {
            return Err(code(INVALID_UPSTREAM));
        }
        if !transfer.is_empty() && headers.contains_key("content-length") {
            return Err(code(INVALID_UPSTREAM));
        }
        let state = if !transfer.is_empty() {
            Body::SizeLine
        } else if let Some(raw) = headers.get("content-length") {
            let raw = raw.as_str().unwrap_or("");
            if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err(code(INVALID_UPSTREAM));
            }
            if raw.len() > 4300 {
                return Err(int_digits_error(raw.len()));
            }
            // Python's int() has no size limit; anything beyond usize is over the limit.
            let size = raw.parse::<usize>().unwrap_or(usize::MAX);
            if size > limit {
                return Err(code(TOO_LARGE));
            }
            if size == 0 {
                Body::Done
            } else {
                Body::Length(size)
            }
        } else {
            Body::UntilClose
        };
        Ok(BodyReader { state, pending: Vec::new(), total: 0, limit, line_limit })
    }

    pub fn done(&self) -> bool {
        self.state == Body::Done
    }

    /// `reader.readline()`: the next line, `None` until one is buffered; past the limit it is
    /// LimitOverrunError's ValueError.
    fn line(&mut self) -> Result<Option<Vec<u8>>, Fail> {
        match self.pending.iter().position(|&b| b == b'\n') {
            Some(newline) if newline > self.line_limit => Err(code(LINE_FOUND_TOO_LONG)),
            Some(newline) => Ok(Some(self.pending.drain(..=newline).collect())),
            None if self.pending.len() > self.line_limit => Err(code(LINE_NOT_FOUND)),
            None => Ok(None),
        }
    }

    /// Feed received bytes; `out` gets the decoded body bytes they complete, also those
    /// decoded before a framing error (Python yields them before it reads further).
    pub fn feed(&mut self, input: &[u8], out: &mut Vec<u8>) -> Result<(), Fail> {
        self.pending.extend_from_slice(input);
        loop {
            match self.state.clone() {
                Body::Done => {
                    self.pending.clear();
                    return Ok(());
                }
                Body::UntilClose => {
                    self.total += self.pending.len();
                    if self.total > self.limit {
                        return Err(code(TOO_LARGE));
                    }
                    out.append(&mut self.pending);
                    return Ok(());
                }
                Body::Length(left) => {
                    let n = left.min(self.pending.len());
                    out.extend(self.pending.drain(..n));
                    self.state = if left == n { Body::Done } else { Body::Length(left - n) };
                    if self.state == Body::Done {
                        self.pending.clear();
                    }
                    return Ok(());
                }
                Body::SizeLine => {
                    let Some(line) = self.line()? else {
                        return Ok(());
                    };
                    let size = chunk_size(&line)?;
                    if !line.ends_with(b"\r\n") {
                        return Err(code(INVALID_UPSTREAM));
                    }
                    if self.total.saturating_add(size) > self.limit {
                        return Err(code(TOO_LARGE));
                    }
                    if size == 0 {
                        self.state = Body::Trailer(0);
                    } else {
                        self.total += size;
                        self.state = Body::Data(size);
                    }
                }
                Body::Data(left) => {
                    if self.pending.is_empty() {
                        return Ok(());
                    }
                    let n = left.min(self.pending.len());
                    out.extend(self.pending.drain(..n));
                    self.state = if left == n { Body::DataEnd } else { Body::Data(left - n) };
                }
                Body::DataEnd => {
                    if self.pending.len() < 2 {
                        return Ok(());
                    }
                    if &self.pending[..2] != b"\r\n" {
                        return Err(code(INVALID_UPSTREAM));
                    }
                    self.pending.drain(..2);
                    self.state = Body::SizeLine;
                }
                Body::Trailer(seen) => {
                    let Some(line) = self.line()? else {
                        return Ok(());
                    };
                    let seen = seen + line.len();
                    if seen > 65536 {
                        return Err(code(INVALID_UPSTREAM));
                    }
                    if line == b"\r\n" {
                        self.state = Body::Done;
                        continue;
                    }
                    if !line.ends_with(b"\r\n") || !line.contains(&b':') {
                        return Err(code(INVALID_UPSTREAM));
                    }
                    self.state = Body::Trailer(seen);
                }
            }
        }
    }

    /// The connection closed: the outcome of what was left unread.
    pub fn eof(&mut self) -> Result<(), Fail> {
        match self.state {
            Body::Done | Body::UntilClose => Ok(()),
            Body::SizeLine => {
                if self.pending.is_empty() {
                    Err(code(TRUNCATED))
                } else {
                    // readline() returns the partial line: its size is parsed, then it lacks CRLF.
                    let line = std::mem::take(&mut self.pending);
                    chunk_size(&line)?;
                    Err(code(INVALID_UPSTREAM))
                }
            }
            Body::Trailer(_) => {
                if self.pending.is_empty() {
                    return Err(code(TRUNCATED));
                }
                // Over 65,536 bytes or without CRLF: invalid either way.
                Err(code(INVALID_UPSTREAM))
            }
            Body::Data(_) | Body::DataEnd | Body::Length(_) => Err(code(TRUNCATED)),
        }
    }
}

/// The hex size of a chunk-size line (`line.split(b';', 1)[0].strip()`).
fn chunk_size(line: &[u8]) -> Result<usize, Fail> {
    let raw = line.split(|&b| b == b';').next().unwrap_or(b"");
    let raw = trim_ascii(raw);
    if raw.is_empty() || !raw.iter().all(u8::is_ascii_hexdigit) {
        return Err(code(INVALID_UPSTREAM));
    }
    let text = std::str::from_utf8(raw).unwrap();
    Ok(usize::from_str_radix(text, 16).unwrap_or(usize::MAX))
}

/// `bytes.strip()`: ASCII whitespace (space, \t, \n, \r, \x0b, \x0c).
pub fn trim_ascii(b: &[u8]) -> &[u8] {
    let ws = |c: &u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);
    let start = b.iter().position(|c| !ws(c)).unwrap_or(b.len());
    let end = b.iter().rposition(|c| !ws(c)).map(|i| i + 1).unwrap_or(start);
    &b[start..end]
}

// ---- Python values decoded by json.loads -------------------------------------------------------

/// `value.get(key)` for a dict (plain, or tagged because a key is not plain text).
pub fn dict_get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match pyobj::kind(v) {
        None => v.as_object()?.get(key),
        Some("dict") => v["items"].as_array()?.iter().find_map(|pair| {
            let pair = pair.as_array()?;
            (pair.first()?.as_str() == Some(key)).then(|| &pair[1])
        }),
        Some(_) => None,
    }
}

/// `len(units.encode())`, or the UnicodeEncodeError for the first run of lone surrogates.
pub fn utf8_len(units: &[u32]) -> Result<usize, Fail> {
    let mut size = 0;
    for (i, &u) in units.iter().enumerate() {
        if (0xD800..=0xDFFF).contains(&u) {
            let end = units[i..].iter().position(|u| !(0xD800..=0xDFFF).contains(u)).map(|n| i + n).unwrap_or(units.len());
            return Err(Fail::Encode { text: units.to_vec(), start: i, end });
        }
        size += match u {
            0..=0x7f => 1,
            0x80..=0x7ff => 2,
            0x800..=0xffff => 3,
            _ => 4,
        };
    }
    Ok(size)
}

/// `len(s.encode())` for a decoded `str`.
fn str_len(s: &PyStr) -> Result<usize, Fail> {
    match s {
        PyStr::Plain(text) => Ok(text.len()),
        PyStr::Lone(units) => utf8_len(units),
    }
}

/// `json.dumps(value, ensure_ascii=False)` as code points, for values json.loads made.
pub fn dumps_units(v: &Value) -> Vec<u32> {
    let mut out = Vec::new();
    dump(v, &mut out);
    out
}

fn push(out: &mut Vec<u32>, s: &str) {
    out.extend(s.chars().map(|c| c as u32));
}

fn dump_units_str(units: &[u32], out: &mut Vec<u32>) {
    out.push('"' as u32);
    for &u in units {
        match u {
            0x22 => push(out, "\\\""),
            0x5c => push(out, "\\\\"),
            0x0a => push(out, "\\n"),
            0x0d => push(out, "\\r"),
            0x09 => push(out, "\\t"),
            0x08 => push(out, "\\b"),
            0x0c => push(out, "\\f"),
            u if u < 0x20 => push(out, &format!("\\u{u:04x}")),
            u => out.push(u),
        }
    }
    out.push('"' as u32);
}

fn dump(v: &Value, out: &mut Vec<u32>) {
    if !pyobj::has_wrapped(v) {
        push(out, &dumps_utf8(v));
        return;
    }
    match v {
        Value::Array(items) => {
            out.push('[' as u32);
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    push(out, ", ");
                }
                dump(item, out);
            }
            out.push(']' as u32);
        }
        Value::Object(map) => match pyobj::kind(v) {
            Some("str") => dump_units_str(&pyobj::py_str(v).map(|s| s.units()).unwrap_or_default(), out),
            Some("float") => push(
                out,
                match v["repr"].as_str() {
                    Some("inf") => "Infinity",
                    Some("-inf") => "-Infinity",
                    _ => "NaN",
                },
            ),
            Some("dict") => {
                out.push('{' as u32);
                for (i, pair) in v["items"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
                    if i > 0 {
                        push(out, ", ");
                    }
                    let key = pyobj::py_str(&pair[0]).map(|s| s.units()).unwrap_or_default();
                    dump_units_str(&key, out);
                    push(out, ": ");
                    dump(&pair[1], out);
                }
                out.push('}' as u32);
            }
            _ => {
                out.push('{' as u32);
                for (i, (key, item)) in map.iter().enumerate() {
                    if i > 0 {
                        push(out, ", ");
                    }
                    let mut k = String::new();
                    write_str(&mut k, key, false);
                    push(out, &k);
                    push(out, ": ");
                    dump(item, out);
                }
                out.push('}' as u32);
            }
        },
        _ => push(out, &dumps_utf8(v)),
    }
}

/// `str(value)[:300]`, as JSON (tagged when it holds lone surrogates).
pub(crate) fn upstream_error(error: &Value) -> Value {
    let mut units = pyobj::str_units(error);
    units.truncate(300);
    pyobj::units_value(units)
}

/// A final-frame duration or count kept in the metrics: `type(v) in (int, float) and v >= 0`
/// (and `v < inf` when `finite`), else None. The value is returned as decoded (tagged for inf).
pub fn metric(v: Option<&Value>, finite: bool) -> Value {
    match v {
        Some(Value::Number(n)) => {
            let text = n.to_string();
            let float = !text.bytes().all(|b| b.is_ascii_digit() || b == b'-');
            let negative = text.starts_with('-') && !(float && text.parse::<f64>().map(|x| x == 0.0).unwrap_or(false));
            if negative {
                Value::Null
            } else {
                Value::Number(n.clone())
            }
        }
        Some(tagged) if pyobj::kind(tagged) == Some("float") && tagged["repr"] == "inf" && !finite => tagged.clone(),
        _ => Value::Null,
    }
}

fn text_of(v: Option<&Value>) -> Result<PyStr<'_>, Fail> {
    match v {
        None => Ok(PyStr::Plain("")),
        Some(v) => pyobj::py_str(v).ok_or_else(|| code(MODEL_INVALID)),
    }
}

/// Where a decoder sends what it saw: the live view and the progress observer.
pub trait Sink {
    /// `live('thinking' | 'text', fragment)`; its exceptions never break a turn.
    fn live(&mut self, kind: &'static str, text: &str);
    /// `observer({'outputbytes': …, 'thinkingbytes': …})`; its exceptions propagate.
    fn progress(&mut self, outputbytes: usize, thinkingbytes: usize) -> Result<(), Fail>;
    /// A tool call the model has begun, named before its arguments are complete (the embedded
    /// engine's `earendel_call` frame: its name and, for a file tool, its path). An error stops the
    /// turn there: the host refuses the call before the model generates the rest.
    fn call_started(&mut self, _name: &str, _path: &str) -> Result<(), Fail> {
        Ok(())
    }
    /// Only a notification. Complete calls are still counted once on delivery.
    fn file_advanced(&mut self) {}
}

/// Lines a stream repeats (the model looping on the same text): a line, or a block of up to
/// [`Repeats::MAX_PERIOD`] lines, repeated [`Repeats::LINE_REPEATS`] or [`Repeats::BLOCK_REPEATS`]
/// times in a row. Only lines with a letter or a digit and at least four characters count, so blank
/// lines and closing braces never make a repetition; a single unbroken line is checked for one short
/// unit repeated over its last 8 KiB.
#[derive(Debug, Default)]
pub struct Repeats {
    partial: String,
    lines: std::collections::VecDeque<u64>,
}

impl Repeats {
    pub const MAX_PERIOD: usize = 16;
    pub const LINE_REPEATS: usize = 32;
    pub const BLOCK_REPEATS: usize = 12;
    const WINDOW: usize = 400;
    const LONG_LINE: usize = 16 * 1024;

    /// Feed more text; true once the stream is repeating.
    pub fn push(&mut self, text: &str) -> bool {
        let mut repeating = false;
        for piece in text.split_inclusive('\n') {
            self.partial.push_str(piece);
            if !self.partial.ends_with('\n') {
                continue;
            }
            let line = std::mem::take(&mut self.partial);
            let line = line.trim();
            if line.chars().count() < 4 || !line.chars().any(char::is_alphanumeric) {
                continue;
            }
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            line.hash(&mut hasher);
            self.lines.push_back(hasher.finish());
            if self.lines.len() > Self::WINDOW {
                self.lines.pop_front();
            }
            repeating |= self.periodic();
        }
        repeating || (self.partial.len() > Self::LONG_LINE && unit_repeated(&self.partial))
    }

    fn periodic(&self) -> bool {
        let n = self.lines.len();
        (1..=Self::MAX_PERIOD).any(|period| {
            let span = period * if period == 1 { Self::LINE_REPEATS } else { Self::BLOCK_REPEATS };
            span <= n && (n - span + period..n).all(|i| self.lines[i] == self.lines[i - period])
        })
    }
}

/// The last 8 KiB of `text` are one unit of at most 200 bytes over and over.
fn unit_repeated(text: &str) -> bool {
    let tail = &text.as_bytes()[text.len() - 8192..];
    (1..=200).any(|unit| (unit..tail.len()).all(|i| tail[i] == tail[i - unit]))
}

/// A sink that drops everything (no live view, no observer).
pub struct NoSink;

impl Sink for NoSink {
    fn live(&mut self, _kind: &'static str, _text: &str) {}
    fn progress(&mut self, _o: usize, _t: usize) -> Result<(), Fail> {
        Ok(())
    }
}

/// The checks both decoders share, up to the message: one frame, or the error it raises.
fn frame(raw: &[u8], model: &str, has_final: bool, upstream: &mut Option<Value>) -> Result<Option<Value>, Fail> {
    if trim_ascii(raw).is_empty() {
        return Ok(None);
    }
    if has_final {
        return Err(code(MODEL_INVALID));
    }
    let response = pyobj::loads_bytes(raw, &pyobj::Loads::default()).map_err(|_| code(MODEL_INVALID))?;
    if !pyobj::is_dict(&response) {
        return Err(code(MODEL_INVALID));
    }
    if let Some(error) = dict_get(&response, "error") {
        *upstream = Some(upstream_error(error));
        return Err(code(MODEL_FAILED));
    }
    let model_ok = match dict_get(&response, "model") {
        None => true,
        Some(m) => m.as_str() == Some(model),
    };
    if !model_ok || !dict_get(&response, "done").map(Value::is_boolean).unwrap_or(false) {
        return Err(code(MODEL_INVALID));
    }
    Ok(Some(response))
}

/// The NDJSON lines of one `/api/chat` stream (`decode_line` of `chat_turn`).
#[derive(Debug)]
pub struct ChatStream {
    model: String,
    think_budget: Option<f64>,
    max_plan_bytes: usize,
    pending: Vec<u8>,
    content_nonblank: bool,
    pub content: String,
    pub reasoning: String,
    pub calls: Vec<Value>,
    pub final_frame: Option<Value>,
    pub firstcontent_ms: Option<f64>,
    pub outputbytes: usize,
    pub thinkingbytes: usize,
    pub upstream_error: Option<Value>,
    content_repeats: Repeats,
    thinking_repeats: Repeats,
    /// Whether the text is watched for repetition: not when the text is the file itself (a turn
    /// offered no tool writes its page as text).
    check_content: bool,
    /// Whether a frame with no tool calls counts `[]` (2 bytes), as Python's `json.dumps(tool_calls or [])`
    /// did on the Ollama wire; the direct wire counts only what the model wrote.
    count_empty_calls: bool,
    /// Compatibility bytes charged to the Ollama limit, excluded from live output.
    empty_call_bytes: usize,
}

impl ChatStream {
    /// The text is the delivery (no tool offered): only the reasoning is watched for repetition.
    pub fn without_content_check(mut self) -> Self {
        self.check_content = false;
        self
    }

    /// `think_budget` is applied only when truthy, as `if think_budget and …`.
    pub fn new(model: &str, think_budget: Option<f64>, max_plan_bytes: usize) -> Self {
        ChatStream {
            model: model.to_string(),
            think_budget: think_budget.filter(|b| *b != 0.0),
            max_plan_bytes,
            pending: Vec::new(),
            content_nonblank: false,
            content: String::new(),
            reasoning: String::new(),
            calls: Vec::new(),
            final_frame: None,
            firstcontent_ms: None,
            outputbytes: 0,
            thinkingbytes: 0,
            upstream_error: None,
            content_repeats: Repeats::default(),
            thinking_repeats: Repeats::default(),
            check_content: true,
            count_empty_calls: true,
            empty_call_bytes: 0,
        }
    }

    /// Count only the bytes the model wrote (the direct wire): no `[]` for a piece without tool calls.
    pub(crate) fn counting_written_bytes_only(mut self) -> Self {
        self.count_empty_calls = false;
        self
    }

    /// Feed one decoded body piece; its complete lines are decoded at once (`elapsed_ms` stamps
    /// the first content).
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

    /// End of body: the last unterminated line, then a complete `done:true` stream is required.
    pub fn finish(&mut self, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        if !self.pending.is_empty() {
            let raw = std::mem::take(&mut self.pending);
            self.decode_line(&raw, elapsed_ms, sink)?;
        }
        if self.final_frame.is_none() {
            return Err(code(INCOMPLETE));
        }
        Ok(())
    }

    fn decode_line(&mut self, raw: &[u8], elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        let Some(response) = frame(raw, &self.model, self.final_frame.is_some(), &mut self.upstream_error)? else {
            return Ok(());
        };
        let message = dict_get(&response, "message").unwrap_or(&py::NULL);
        if !pyobj::is_dict(message) {
            return Err(code(MODEL_INVALID));
        }
        let fragment = text_of(dict_get(message, "content"))?;
        let thinking = text_of(dict_get(message, "thinking"))?;
        let received = match dict_get(message, "tool_calls") {
            Some(v) if py::truthy(v) => match v {
                Value::Array(a) => a.clone(),
                _ => return Err(code(MODEL_INVALID)),
            },
            _ => Vec::new(),
        };
        self.absorb(fragment, thinking, received, elapsed_ms, sink)?;
        if dict_get(&response, "earendel_file_advanced") == Some(&Value::Bool(true)) {
            sink.file_advanced();
        }
        if let Some(call) = dict_get(&response, "earendel_call") {
            let name = dict_get(call, "name").and_then(Value::as_str).unwrap_or("");
            let path = dict_get(call, "path").and_then(Value::as_str).unwrap_or("");
            if !name.is_empty() {
                sink.call_started(name, path)?;
            }
        }
        if dict_get(&response, "done") == Some(&Value::Bool(true)) {
            self.final_frame = Some(response);
        }
        Ok(())
    }

    /// One piece of the answer, whatever wire it came on: its text, its reasoning and the tool calls
    /// it completes (in this decoder's shape: `{"function": {"index", "name", "arguments"}, "id"}`).
    /// Counted, bounded, shown live and watched for repetition the same way for both wires.
    pub(crate) fn absorb(&mut self, fragment: PyStr<'_>, thinking: PyStr<'_>, received: Vec<Value>, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        self.absorb_counted(fragment, thinking, received, 0, elapsed_ms, sink)
    }

    /// `bytes` of a tool call still being written (the direct wire's argument pieces): counted and
    /// bounded like the answer, shown as progress, never as text nor watched for repetition (a file's
    /// code may repeat lines).
    pub(crate) fn count_call_piece(&mut self, bytes: usize, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        if self.outputbytes + bytes > self.max_plan_bytes {
            return Err(code(TOO_LARGE));
        }
        if bytes > 0 && self.firstcontent_ms.is_none() {
            self.firstcontent_ms = Some(elapsed_ms);
        }
        self.outputbytes += bytes;
        sink.progress(self.outputbytes - self.empty_call_bytes, self.thinkingbytes)
    }

    /// [`ChatStream::absorb`] where `counted` bytes of the calls were already counted as they arrived
    /// (the direct wire counts a tool call's argument pieces live, so a long call shows progress).
    pub(crate) fn absorb_counted(&mut self, fragment: PyStr<'_>, thinking: PyStr<'_>, received: Vec<Value>, counted: usize, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        self.calls.extend(received.iter().cloned());
        // An empty array contributes two bytes to the legacy wire counter even on a
        // heartbeat. It carries no output and must not start the first-content clock.
        let empty = received.is_empty();
        let overhead = if empty && self.count_empty_calls { 2 } else { 0 };
        let calls = if empty { 0 } else { utf8_len(&dumps_units(&Value::Array(received)))? };
        let payload = str_len(&fragment)? + calls.saturating_sub(counted);
        let size = payload + overhead;
        if self.outputbytes + size > self.max_plan_bytes || self.thinkingbytes + str_len(&thinking)? > self.max_plan_bytes {
            return Err(code(TOO_LARGE));
        }
        // Both encode now: a lone surrogate raised above.
        let (PyStr::Plain(fragment), PyStr::Plain(thinking)) = (fragment, thinking) else {
            unreachable!("encodable text is plain")
        };
        if payload > 0 && self.firstcontent_ms.is_none() {
            self.firstcontent_ms = Some(elapsed_ms);
        }
        self.outputbytes += size;
        self.empty_call_bytes += overhead;
        self.thinkingbytes += thinking.len();
        self.content.push_str(fragment);
        self.content_nonblank |= !pycompat::text::strip(fragment).is_empty();
        if let Some(budget) = self.think_budget {
            if self.thinkingbytes as f64 > budget && self.calls.is_empty() && !self.content_nonblank {
                return Err(code(THINKING_BUDGET));
            }
        }
        self.reasoning.push_str(thinking);
        if !thinking.is_empty() || !fragment.is_empty() {
            if !thinking.is_empty() {
                sink.live("thinking", thinking);
            } else {
                sink.live("text", fragment);
            }
        }
        if payload > 0 || !thinking.is_empty() {
            sink.progress(self.outputbytes - self.empty_call_bytes, self.thinkingbytes)?;
        }
        // A model looping on the same lines: this turn stops here (founder decision 2026-11-29).
        let repeating_content = self.check_content && self.content_repeats.push(fragment);
        if repeating_content | self.thinking_repeats.push(thinking) {
            return Err(code(REPEATING));
        }
        Ok(())
    }

    /// `metrics` as chat_turn holds it so far (errors carry this dict).
    pub fn metrics(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("firstcontent_ms".into(), self.firstcontent_ms.map(pycompat::json::float).unwrap_or(Value::Null));
        m.insert("outputbytes".into(), self.outputbytes.into());
        m.insert("thinkingbytes".into(), self.thinkingbytes.into());
        if let Some(e) = &self.upstream_error {
            m.insert("upstream_error".into(), e.clone());
        }
        m
    }

    /// The final frame's counters, added to the metrics after a complete stream.
    pub fn final_metrics(&self, m: &mut Map<String, Value>) {
        let final_frame = self.final_frame.as_ref().unwrap_or(&py::NULL);
        for key in ["prompt_eval_count", "prompt_eval_duration", "eval_count", "eval_duration", "load_duration", "total_duration"] {
            m.insert(key.into(), metric(dict_get(final_frame, key), false));
        }
        // The prompt tokens the engine reused from its cache, only when it reports them.
        if let Some(cached) = dict_get(final_frame, "prompt_cached_count") {
            m.insert("prompt_cached_count".into(), metric(Some(cached), false));
        }
        // The model and the level it thought at, as the engine applied them (earendel_core::thinking).
        if let Some(reasoning) = dict_get(final_frame, "earendel_reasoning").filter(|v| v.is_object()) {
            m.insert("earendel_reasoning".into(), reasoning.clone());
        }
    }
}

/// The NDJSON lines of the plan engine's `/api/chat` stream (`decode_line` of `generate_plan`).
#[derive(Debug)]
pub struct PlanStream {
    model: String,
    max_plan_bytes: usize,
    pending: Vec<u8>,
    pub content: String,
    thought: Vec<u8>,
    pub final_frame: Option<Value>,
    pub firstcontent_ms: Option<f64>,
    pub lastcontent_ms: Option<f64>,
    pub outputbytes: usize,
    pub thinkingbytes: usize,
    pub upstream_error: Option<Value>,
    durations: Option<Map<String, Value>>,
    thought_repeats: Repeats,
}

impl PlanStream {
    pub fn new(model: &str, max_plan_bytes: usize) -> Self {
        PlanStream {
            model: model.to_string(),
            max_plan_bytes,
            pending: Vec::new(),
            content: String::new(),
            thought: Vec::new(),
            final_frame: None,
            firstcontent_ms: None,
            lastcontent_ms: None,
            outputbytes: 0,
            thinkingbytes: 0,
            upstream_error: None,
            durations: None,
            thought_repeats: Repeats::default(),
        }
    }

    /// Feed one decoded body piece (at most [`READ_PIECE`] bytes, as `_read_http_body` yields).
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
        if self.pending.len() > 2 * self.max_plan_bytes {
            return Err(code(TOO_LARGE));
        }
        Ok(())
    }

    pub fn finish(&mut self, elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        if !self.pending.is_empty() {
            let raw = std::mem::take(&mut self.pending);
            self.decode_line(&raw, elapsed_ms, sink)?;
        }
        if self.final_frame.is_none() {
            return Err(code(INCOMPLETE));
        }
        let final_frame = self.final_frame.as_ref().unwrap();
        let mut d = Map::new();
        for key in ["load_duration", "prompt_eval_duration", "eval_duration", "prompt_eval_count", "eval_count", "total_duration"] {
            d.insert(key.into(), metric(dict_get(final_frame, key), true));
        }
        self.durations = Some(d);
        Ok(())
    }

    fn decode_line(&mut self, raw: &[u8], elapsed_ms: f64, sink: &mut dyn Sink) -> Result<(), Fail> {
        let Some(response) = frame(raw, &self.model, self.final_frame.is_some(), &mut self.upstream_error)? else {
            return Ok(());
        };
        let message = dict_get(&response, "message").unwrap_or(&py::NULL);
        if !pyobj::is_dict(message) || dict_get(message, "tool_calls").map(py::truthy).unwrap_or(false) {
            return Err(code(MODEL_INVALID));
        }
        let fragment = text_of(dict_get(message, "content"))?;
        let thinking = text_of(dict_get(message, "thinking"))?;
        let (PyStr::Plain(fragment), PyStr::Plain(thinking)) = (fragment, thinking) else {
            // str.encode() raised UnicodeError.
            return Err(code(MODEL_INVALID));
        };
        if self.outputbytes + fragment.len() > self.max_plan_bytes || self.thinkingbytes + thinking.len() > self.max_plan_bytes {
            return Err(code(TOO_LARGE));
        }
        if !fragment.is_empty() {
            if self.firstcontent_ms.is_none() {
                self.firstcontent_ms = Some(elapsed_ms);
            }
            self.lastcontent_ms = Some(elapsed_ms);
            self.outputbytes += fragment.len();
            self.content.push_str(fragment);
        }
        self.thinkingbytes += thinking.len();
        self.thought.extend_from_slice(thinking.as_bytes());
        if !fragment.is_empty() || !thinking.is_empty() {
            sink.progress(self.outputbytes, self.thinkingbytes)?;
        }
        // The content is the plan (structured output): only the reasoning is watched.
        if self.thought_repeats.push(thinking) {
            return Err(code(REPEATING));
        }
        if dict_get(&response, "done") == Some(&Value::Bool(true)) {
            self.final_frame = Some(response);
        }
        Ok(())
    }

    /// `snapshot()`: the metrics, the reasoning's SHA-256 and the elapsed time.
    pub fn snapshot(&self, elapsed_ms: f64) -> Map<String, Value> {
        let float = |x: Option<f64>| x.map(pycompat::json::float).unwrap_or(Value::Null);
        let mut m = Map::new();
        m.insert("firstcontent_ms".into(), float(self.firstcontent_ms));
        m.insert("lastcontent_ms".into(), float(self.lastcontent_ms));
        m.insert("outputbytes".into(), self.outputbytes.into());
        m.insert("thinkingbytes".into(), self.thinkingbytes.into());
        if let Some(e) = &self.upstream_error {
            m.insert("upstream_error".into(), e.clone());
        }
        if let Some(d) = &self.durations {
            for (k, v) in d {
                m.insert(k.clone(), v.clone());
            }
        }
        m.insert("thinking_sha256".into(), Value::String(sha256_hex(&self.thought)));
        m.insert("elapsed_ms".into(), pycompat::json::float(elapsed_ms));
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn headers(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    fn chunked(limit: usize) -> BodyReader {
        BodyReader::new(&headers(json!({"transfer-encoding": "chunked"})), limit, 16).unwrap()
    }

    #[test]
    fn chunked_body_with_trailer() {
        let mut r = chunked(100);
        let mut out = Vec::new();
        r.feed(b"3\r\nabc\r\n2;x=1\r\nde\r\n0\r\nX-T: 1\r\n\r\n", &mut out).unwrap();
        assert_eq!(out, b"abcde");
        assert!(r.done());
        out.clear();
        r.feed(b"ignored", &mut out).unwrap();
        assert!(out.is_empty());
        // Bytes decoded before a framing error are handed over with the error.
        let mut r = chunked(100);
        let mut out = Vec::new();
        assert_eq!(r.feed(b"3\r\nab\n\r\nzz\r\n", &mut out), Err(code(INVALID_UPSTREAM)));
        assert_eq!(out, b"ab\n");
    }

    #[test]
    fn body_errors_have_python_codes() {
        assert_eq!(chunked(4).feed(b"zz\r\n", &mut Vec::new()), Err(code(INVALID_UPSTREAM)));
        assert_eq!(chunked(4).feed(b"5\r\n", &mut Vec::new()), Err(code(TOO_LARGE)));
        assert_eq!(chunked(4).feed(b"3\n", &mut Vec::new()), Err(code(INVALID_UPSTREAM)));
        let mut r = chunked(4);
        r.feed(b"3\r\nab", &mut Vec::new()).unwrap();
        assert_eq!(r.eof(), Err(code(TRUNCATED)));
        assert_eq!(chunked(4).feed(b"3\r\nabcXY", &mut Vec::new()), Err(code(INVALID_UPSTREAM)));
        assert!(BodyReader::new(&headers(json!({"transfer-encoding": "gzip"})), 4, 16).is_err());
        assert_eq!(BodyReader::new(&headers(json!({"content-length": "9"})), 4, 16).unwrap_err(), code(TOO_LARGE));
        assert_eq!(BodyReader::new(&headers(json!({"content-length": "-1"})), 4, 16).unwrap_err(), code(INVALID_UPSTREAM));
        assert!(BodyReader::new(&headers(json!({"content-length": "0".repeat(4301)})), 4, 16).unwrap_err().value().unwrap().starts_with("Exceeds the limit"));
    }

    #[test]
    fn readline_limit_is_limit_overrun_message() {
        assert_eq!(chunked(4).feed(&[b'1'; 17], &mut Vec::new()), Err(code(LINE_NOT_FOUND)));
        let mut line = vec![b'0'; 17];
        line.extend_from_slice(b"1\r\n");
        assert_eq!(chunked(4).feed(&line, &mut Vec::new()), Err(code(LINE_FOUND_TOO_LONG)));
        // A line of exactly limit + 1 bytes (newline at index limit) is accepted.
        let mut line = vec![b'0'; 15];
        line.extend_from_slice(b"\r\n");
        assert!(chunked(4).feed(&line, &mut Vec::new()).is_ok());
    }

    #[test]
    fn chat_stream_rules() {
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        s.feed(b"{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"hi\"}}\n", 5.0, &mut NoSink).unwrap();
        s.feed(b"{\"model\":\"m\",\"done\":true,\"message\":{\"content\":\"\"}}", 9.0, &mut NoSink).unwrap();
        s.finish(10.0, &mut NoSink).unwrap();
        assert_eq!(s.content, "hi");
        assert_eq!(s.firstcontent_ms, Some(5.0));
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        assert_eq!(s.feed(b"{\"model\":\"other\",\"done\":false,\"message\":{}}\n", 0.0, &mut NoSink), Err(code(MODEL_INVALID)));
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        assert_eq!(s.feed(b"{\"error\":\"boom\"}\n", 0.0, &mut NoSink), Err(code(MODEL_FAILED)));
        assert_eq!(s.upstream_error, Some(json!("boom")));
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        assert_eq!(s.finish(0.0, &mut NoSink), Err(code(INCOMPLETE)));
    }

    /// Founder decision 2026-11-29: a turn that degenerates is stopped by what it produces, not by a
    /// clock. The same line or block repeated many times in a row (in the text or the reasoning) stops
    /// the stream with `model_repeating`; repetitive but normal output (blank lines, braces, a list
    /// that varies, a few repeats) does not.
    #[test]
    fn a_stream_that_repeats_itself_is_stopped_and_normal_output_is_not() {
        let frame = |field: &str, text: &str| format!("{}\n", json!({"model": "m", "done": false, "message": {"content": if field == "content" { text } else { "" }, "thinking": if field == "thinking" { text } else { "" }}}));
        let feed = |field: &str, pieces: &[String]| {
            let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
            for piece in pieces {
                if let Err(e) = s.feed(frame(field, piece).as_bytes(), 0.0, &mut NoSink) {
                    return Err(e);
                }
            }
            Ok(())
        };
        let same: Vec<String> = (0..40).map(|_| "Let me check the loop again.\n".to_string()).collect();
        assert_eq!(feed("thinking", &same), Err(code(REPEATING)));
        let block: Vec<String> = (0..20).map(|_| "Wait, the index starts at one.\nSo the answer is 4.\nNo, recount.\n".to_string()).collect();
        assert_eq!(feed("content", &block), Err(code(REPEATING)));
        let unit = vec!["the same words ".repeat(2000)];
        assert_eq!(feed("content", &unit), Err(code(REPEATING)), "one unbroken line repeating a unit");
        let normal: Vec<String> = (0..300).map(|i| format!("    }}\n\n  row {i}: value {}\n}}\n", i * 7)).collect();
        assert_eq!(feed("content", &normal), Ok(()), "braces, blank lines and varying rows");
        let few: Vec<String> = (0..20).map(|_| "Running the tests again.\n".to_string()).collect();
        assert_eq!(feed("thinking", &few), Ok(()), "twenty repeats are not yet a loop");
        // Text that is the file itself (a direct page, a plan's JSON) may repeat a line by design: only
        // its reasoning is watched.
        let cells: String = (0..64).map(|_| frame("content", "<div class=\"cell\"></div>\n")).collect();
        let mut page = ChatStream::new("m", None, MAX_PLAN_BYTES).without_content_check();
        assert_eq!(page.feed(cells.as_bytes(), 0.0, &mut NoSink), Ok(()), "a grid of identical cells");
        let mut plan = PlanStream::new("m", MAX_PLAN_BYTES);
        assert_eq!(plan.feed(cells.as_bytes(), 0.0, &mut NoSink), Ok(()), "a plan's content is the plan");
        let mut plan = PlanStream::new("m", MAX_PLAN_BYTES);
        let looping = same.iter().map(|l| frame("thinking", l)).collect::<String>();
        assert_eq!(plan.feed(looping.as_bytes(), 0.0, &mut NoSink), Err(code(REPEATING)), "its reasoning is watched");
    }

    #[test]
    fn progress_ignores_empty_call_arrays_during_reasoning_and_heartbeats() {
        #[derive(Default)]
        struct Progress(Vec<(usize, usize)>);
        impl Sink for Progress {
            fn live(&mut self, _: &'static str, _: &str) {}
            fn progress(&mut self, output: usize, thinking: usize) -> Result<(), Fail> {
                self.0.push((output, thinking));
                Ok(())
            }
        }
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        let mut progress = Progress::default();
        let empty = b"{\"message\":{\"content\":\"\"},\"done\":false}\n";
        s.feed(empty, 1.0, &mut progress).unwrap();
        s.feed(b"{\"message\":{\"thinking\":\"abc\"},\"done\":false}\n", 2.0, &mut progress).unwrap();
        assert_eq!(s.firstcontent_ms, None);
        assert_eq!(progress.0, [(0, 3)]);
        s.feed(b"{\"message\":{\"content\":\"hi\"},\"done\":false}\n", 55.0, &mut progress).unwrap();
        s.feed(empty, 60.0, &mut progress).unwrap();
        assert_eq!(s.firstcontent_ms, Some(55.0));
        assert_eq!(progress.0, [(0, 3), (2, 3)]);
        assert_eq!(s.metrics()["outputbytes"], 10, "keep the wire byte limit and diagnostic counter");
    }

    #[test]
    fn file_progress_is_a_signal_not_an_output_or_a_second_call() {
        #[derive(Default)]
        struct Advances(usize);
        impl Sink for Advances {
            fn live(&mut self, _: &'static str, _: &str) { panic!("no text"); }
            fn progress(&mut self, _: usize, _: usize) -> Result<(), Fail> { panic!("no output"); }
            fn file_advanced(&mut self) { self.0 += 1; }
        }
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        let mut sink = Advances::default();
        for value in [json!(false), json!("yes"), json!(true), Value::Null] {
            let frame = json!({"message":{"content":""},"done":false,"earendel_file_advanced":value});
            s.feed(format!("{frame}\n").as_bytes(), 0.0, &mut sink).unwrap();
        }
        assert_eq!(sink.0, 1);
        assert!(s.calls.is_empty());
        assert_eq!(s.firstcontent_ms, None);
    }

    /// The embedded engine names a tool call when it begins (`earendel_call`): the sink hears it, and
    /// an error from the sink stops the stream there.
    #[test]
    fn a_tool_call_named_when_it_begins_reaches_the_sink() {
        struct Refuse(Vec<(String, String)>);
        impl Sink for Refuse {
            fn live(&mut self, _kind: &'static str, _text: &str) {}
            fn progress(&mut self, _o: usize, _t: usize) -> Result<(), Fail> {
                Ok(())
            }
            fn call_started(&mut self, name: &str, path: &str) -> Result<(), Fail> {
                self.0.push((name.into(), path.into()));
                if path == "main.py" { Err(Fail::Value("rewrite_refused_early".into())) } else { Ok(()) }
            }
        }
        let mut sink = Refuse(Vec::new());
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        s.feed(b"{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"\"},\"earendel_call\":{\"name\":\"write_file\",\"path\":\"new.py\"}}\n", 0.0, &mut sink).unwrap();
        let refused = s.feed(b"{\"model\":\"m\",\"done\":false,\"message\":{\"content\":\"\"},\"earendel_call\":{\"name\":\"write_file\",\"path\":\"main.py\"}}\n", 0.0, &mut sink);
        assert_eq!(refused, Err(Fail::Value("rewrite_refused_early".into())));
        assert_eq!(sink.0, vec![("write_file".to_string(), "new.py".to_string()), ("write_file".to_string(), "main.py".to_string())]);
    }

    #[test]
    fn python_json_values_fail_where_python_fails() {
        // A lone surrogate is a str to json.loads; chat_turn's str.encode() raises on it.
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        let err = s.feed(b"{\"done\":false,\"message\":{\"content\":\"a\\ud800\\ud801b\"}}\n", 0.0, &mut NoSink).unwrap_err();
        assert_eq!(err, Fail::Encode { text: vec![0x61, 0xd800, 0xd801, 0x62], start: 1, end: 3 });
        // The plan engine catches it.
        let mut p = PlanStream::new("m", MAX_PLAN_BYTES);
        assert_eq!(p.feed(b"{\"done\":false,\"message\":{\"thinking\":\"\\udc00\"}}\n", 0.0, &mut NoSink), Err(code(MODEL_INVALID)));
        // NaN in tool calls is valid JSON for Python and counts as "NaN".
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        s.feed(b"{\"done\":true,\"message\":{\"tool_calls\":[{\"a\":NaN}]}}\n", 0.0, &mut NoSink).unwrap();
        assert_eq!(s.outputbytes, "[{\"a\": NaN}]".len());
        // str() of a non-str error is Python's repr.
        let mut s = ChatStream::new("m", None, MAX_PLAN_BYTES);
        let _ = s.feed(b"{\"error\":{\"a\":[1,true,null]}}\n", 0.0, &mut NoSink);
        assert_eq!(s.upstream_error, Some(json!("{'a': [1, True, None]}")));
        assert_eq!(metric(Some(&json!(-0.0)), true), json!(-0.0));
        assert_eq!(metric(Some(&json!(-1)), true), Value::Null);
        assert_eq!(metric(Some(&json!(true)), true), Value::Null);
    }
}
