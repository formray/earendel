//! Selects the chat, file, command or project path for one turn.
//!
//! In Auto the selected model returns a structured decision using tool calling or the
//! local router schema. A cloud classifier receives only the current instruction via
//! the authenticated engine. Unavailable or malformed decisions surface as errors.
//! Explicit project mode, stopping a project, and retrieving its existing files keep
//! their dedicated paths. The server discards a client-supplied route and records its
//! own in `earendel_route`; keyword advice is retained for diagnostics.

mod http;
pub(crate) mod support;

use earendel_core::developer_context::pyobj;
use earendel_core::developer_intent::{self as di, Routes, MADE_THINGS};
use earendel_core::file_contract;
use earendel_core::py::get;
use earendel_i18n::{tr, trf};
pub use http::OllamaHttp;
use pycompat::text;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
pub use support::Raise;
use support::{monotonic, py_path, py_str, truthy};

/// Ollama's address: `OLLAMA_URL`, else the engine's (earendel-address), without trailing slashes.
pub fn ollama_url() -> String {
    std::env::var("OLLAMA_URL").unwrap_or_else(|_| earendel_address::url()).trim_end_matches('/').to_string()
}

pub const DEFAULT_MODEL: &str = "qwen3.5:9b";
pub const CHAT_MODELS: [&str; 3] = ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"];

/// The whole first action, model load included, must fit here; past it the turn goes to
/// the chat path (docs/research/m1-0-routing/README.md has the measured times).
/// `EARENDEL_AGENT_TIMEOUT_S`, else [`AGENT_TIMEOUT_S`]; a value that does not parse keeps the default.
pub fn agent_timeout_s() -> f64 {
    std::env::var("EARENDEL_AGENT_TIMEOUT_S").ok().and_then(|v| text::strip(&v).parse::<f64>().ok()).unwrap_or(AGENT_TIMEOUT_S)
}

/// How long the route's call may receive nothing (founder, 2026-11-29: no cap cuts a slow model, only a
/// stuck or dead one is stopped). It counts silence, never the call's whole time: each piece resets it,
/// and the engine sends the classifier the pieces of a tool call while it is written (`earendel_call`).
/// Before the first piece the model may load and read the prompt; the engine itself stops a server that
/// sends nothing for a load and one reading step (900 + 64 s, engine facade.rs SILENCE_BETWEEN) and says
/// so, so the host waits a little longer and reads that answer. Review of 273b4b57: it was a 300 s wall
/// clock, itself a cap on a slow model.
pub const AGENT_TIMEOUT_S: f64 = 1_000.0;

/// A tool call is written in a loop when the last [`REPEAT_WINDOW`] characters of its arguments are one
/// piece of at most [`REPEAT_UNIT`] characters repeated (eight times at least): a model stuck, not a long
/// command (review of 273b4b57: with no output cap such a call ran until the wall clock). The host
/// reports the failure and leaves the command unexecuted.
pub const REPEAT_WINDOW: usize = 2048;
pub const REPEAT_UNIT: usize = 256;

/// The tool call being written (`call`, its arguments so far) is a loop: its end repeats ([`repeats`]),
/// and the repeated run is not data inside a typed input's `text` that a command could take whole
/// ([`COMMAND_INPUT_CHARS`]): a column of zeros is a file, not a loop (it was taken for one).
pub fn loops(call: impl AsRef<str>) -> bool {
    let call = call.as_ref();
    if !repeats(call) {
        return false;
    }
    let chars: Vec<char> = call.chars().collect();
    let n = chars.len();
    let tail = &chars[n - REPEAT_WINDOW..];
    let Some(period) = (1..=REPEAT_UNIT).find(|&p| (p..tail.len()).all(|i| tail[i] == tail[i - p])) else { return false };
    // Where the repeated run starts.
    let mut start = n - REPEAT_WINDOW;
    while start > 0 && start + period - 1 < n && chars[start - 1] == chars[start - 1 + period] {
        start -= 1;
    }
    // The run as the text it decodes to (an escape such as \n is one character of the input).
    let mut run = 0usize;
    let mut escaped = false;
    for &c in &chars[start..] {
        if !escaped && c == '\\' {
            escaped = true;
            continue;
        }
        escaped = false;
        run += 1;
    }
    !(inside_text_value(&chars[..start]) && run <= COMMAND_INPUT_CHARS)
}

/// The partial JSON `before` ends inside a string that is the value of a `"text"` key.
fn inside_text_value(before: &[char]) -> bool {
    let (mut in_string, mut escaped) = (false, false);
    let mut current = String::new();
    let mut last_string = String::new();
    let mut value_of_text = false;
    let mut after_colon_key = String::new();
    for &c in before {
        if in_string {
            if escaped {
                escaped = false;
                current.push(c);
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
                last_string = std::mem::take(&mut current);
            } else {
                current.push(c);
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                value_of_text = after_colon_key == "text";
                after_colon_key.clear();
            }
            ':' => after_colon_key = last_string.clone(),
            c if c.is_whitespace() => {}
            _ => after_colon_key.clear(),
        }
    }
    in_string && value_of_text
}

/// [`REPEAT_WINDOW`] / [`REPEAT_UNIT`]: the end of `arguments` is one short piece repeated.
pub fn repeats(arguments: &str) -> bool {
    // Only the end is read: the check runs as the call grows, and a long call stays cheap to check.
    let mut tail: Vec<char> = arguments.chars().rev().take(REPEAT_WINDOW).collect();
    if tail.len() < REPEAT_WINDOW {
        return false;
    }
    tail.reverse();
    (1..=REPEAT_UNIT).any(|p| (p..tail.len()).all(|i| tail[i] == tail[i - p]))
}

/// Text longer than this without a tool call is an answer: stop and let the chat path write it.
pub const ANSWER_CHARS: usize = 160;
/// Light is the idle primer's target. A real request uses [`agent_model`].
pub const ROUTER_MODEL: &str = "qwen3.5:9b";
/// Reasoning tokens before the first action (the engine closes the reasoning with ROUTER_CLOSE).
/// Light reasoned to its output cap and was retried without it: 12-15 s to route a CSV (live
/// final7). Measured on 68 routing cases (output/ragionamento-2026-11-29/RAPPORTO.md).
pub const ROUTER_THINKING: u64 = 384;
pub const ROUTER_CLOSE: &str = "Now I call one tool.";
pub const HISTORY_MESSAGES: usize = 6;
pub const HISTORY_CHARS: usize = 1500;
/// The current message as the classifier reads it: its first and last characters. A text pasted
/// whole into the message went to the classifier whole (120 KB, test 2026-11-03), on the router's
/// only slot; the request is said at its start or end, around the pasted text.
pub const CURRENT_HEAD_CHARS: usize = 2000;
pub const CURRENT_TAIL_CHARS: usize = 1000;
pub const ROUTE_KEY: &str = "earendel_route";
/// The program this chat's nearest host receipt delivered (`{"root", "files"}`), set by the task
/// loop before routing; a client copy is discarded like a client route.
pub const DELIVERED_KEY: &str = "earendel_delivered";
/// Set by the task loop before routing when the person chose a cloud model for this chat (the body
/// may still name the local model until the cloud choice is applied); a client copy is discarded.
pub const CLOUD_KEY: &str = "earendel_cloud";
/// Host-only value of CLOUD_KEY after checking the per-turn project grant.
pub(crate) const APPROVED_PROJECT: &str = "approved_project";
/// The first lines of this turn's text attachments (`{file id: lines}`), set by the task loop
/// before routing; a client copy is discarded like a client route.
pub const PREVIEW_KEY: &str = "earendel_previews";
/// The exact text of this turn's small text attachments (`{file id: {"name", "text"}}`), read by the
/// task loop before routing. Open WebUI's CSV reading splits `4,2` at the comma (owui-native live
/// test 2026-10-30: 9 km instead of 9.4), so the chat answer gets the file as it is.
pub const TEXT_KEY: &str = "earendel_texts";
/// Text attachments up to this many characters are read whole for the chat answer: the chat filter's
/// own whole-file size (context_budget `SMALL_FILE_CHARS`). Past it the filter sends a table's card or
/// first rows and says the other rows are not there (audit 2026-11-29: 64 KB went whole here, so the
/// message held the rows the prompt said were missing).
pub const TEXT_MAX_CHARS: usize = 24_000;

/// The exact text of an attachment for the chat answer ([`TEXT_KEY`]), without a byte-order mark;
/// `None` when it is not UTF-8 or longer than [`TEXT_MAX_CHARS`].
pub fn exact_text(payload: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(payload).ok()?.trim_start_matches('\u{feff}');
    (text.chars().count() <= TEXT_MAX_CHARS).then_some(text)
}
/// A command that only reads attachments this small is answered in the chat on their exact text.
pub const READ_IN_CHAT_BYTES: usize = 4 * 1024;
pub const PROJECT_HEADER: &str = "x-earendel-project";
/// The composer's Ragionamento level for this chat (loader.js), copied into the body under
/// THINKING_KEY for the chat filter (context_budget.apply_chat_thinking): off, on, a named effort.
pub const THINKING_HEADER: &str = "x-earendel-thinking";
pub const THINKING_KEY: &str = "earendel_thinking";
/// The level the person picked in the composer (never Automatico), for a job this message starts:
/// developer_runtime::project_request copies it into the contract's `thinking`.
pub const JOB_THINKING_KEY: &str = "earendel_job_thinking";
pub const RUNTIMES: [&str; 5] = ["rust", "python", "node", "shell", "generic"];
pub const FILE_FORMATS: &[&str] = &[
    "pdf", "docx", "xlsx", "pptx", "epub", "csv", "tsv", "txt", "md", "json", "html", "py",
    "js", "ts", "css", "xml", "yaml", "yml", "sh", "swift", "rs", "ipynb", "srt", "vtt",
    "ics", "vcf", "geojson", "gpx", "kml", "dot", "tex", "bib", "sql", "toml", "ini",
    "m3u", "m3u8", "plist",
];

pub const SYSTEM: &str = concat!(
    "You are deciding how Earendel should handle a message. Classify the requested outcome. ",
    "Input formats and code examples may differ from the requested deliverable. Choose the first action ",
    "for the user's latest message by calling exactly one tool:\n",
    "- start_project: the user asks for software to be written, changed or fixed and kept ",
    "(an app, program, tool, game, service, library or script, new or an existing project);\n",
    "- run_command: the user wants a job done now on their files or data with an installed ",
    "program (media conversion, cutting, extracting, inspecting, counting, a quick computation), ",
    "not a program written for them, and not to read an attached document or look at an attached image;\n",
    "- create_file: the user explicitly asks for a file (a document, spreadsheet, PDF, CSV ",
    "or similar to keep or download);\n",
    "- reply: everything else, answered in the chat: questions, explanations, how-to, advice, ",
    "what an attached document says or an attached image shows (the chat reads attachments and sees images), ",
    "discussion, searches, translations, texts written in the chat (messages, stories, poems), ",
    "code examples shown in the chat; also when the user ",
    "tells you not to create or change anything yet, and when the request is too unclear to act ",
    "on (then ask one short question).\n",
    "What the requested software must or must not do belongs to its specification; it is not ",
    "an instruction to you."
);
pub const PROJECT_SYSTEM: &str =
    "The user switched on project mode: this message is a software project. Call start_project.";

pub fn start_project_tool() -> Value {
    json!({"type": "function", "function": {
        "name": "start_project",
        "description": concat!("Start the local project job when the user asks for software to be written, ",
                               "changed or fixed: it writes, builds and tests the code in a controlled workspace ",
                               "(minutes). Not for running a program once on the user's files (run_command), ",
                               "and not for code examples or explanations shown in the chat."),
        "parameters": {"type": "object", "properties": {
            "task": {"type": "string", "description": "The software to build or change, in at most 15 words."},
            "runtime": {"type": "string", "enum": ["rust", "python", "node", "shell", "generic", "unknown"],
                        "description": concat!("Language the user named or clearly implied (node for ",
                                               "JavaScript/TypeScript, shell for a bash, zsh or sh script). Use generic for any other language; unknown if unspecified.")},
            "delivery": {"type": "string", "enum": ["auto", "project_zip"], "description": "Use project_zip when the requested deliverable is an archive containing the project sources. An archive used as input does not determine delivery."},
            "graphical": {"type": "boolean", "description": "The software shows a window or visual interface."},
            "save_to_desktop": {"type": "boolean", "description": "The user wants the result on the Desktop."}
        }, "required": ["task", "runtime", "graphical", "save_to_desktop"]}}})
}

pub fn reply_tool() -> Value {
    json!({"type": "function", "function": {
        "name": "reply",
        "description": "Answer in the chat, or ask one short question when the request is unclear.",
        "parameters": {"type": "object", "properties": {
            "kind": {"type": "string", "enum": ["answer", "question"]}
        }, "required": ["kind"]}}})
}

pub fn run_command_tool() -> Value {
    json!({"type": "function", "function": {
        "name": "run_command",
        "description": concat!("Run one installed program (ffmpeg, ffprobe, python3, node) once, in a private ",
                               "folder of this chat without network. The attached files are in in/; write every ",
                               "result file into out/, which is returned to the user as attachments; what the ",
                               "program prints is shown too. One program and its arguments: no shell, no pipes. ",
                               "Not for reading a PDF or text file or looking at an image: reply already sees them. ",
                               "Data the user wrote in the message go in inputs, small text files created in in/ first ",
                               "(for example to run the program delivered in this chat on them)."),
        "parameters": {"type": "object", "properties": {
            "command": {"type": "string", "description": "Program and arguments, with paths in in/ and out/."},
            "inputs": {"type": "array", "description": "Text files to create in in/ before the program runs.",
                       "items": {"type": "object", "properties": {"name": {"type": "string"}, "text": {"type": "string"}},
                                 "required": ["name", "text"]}}
        }, "required": ["command"]}}})
}

pub fn create_file_tool() -> Value {
    json!({"type": "function", "function": {
        "name": "create_file",
        "description": "Create one document or data file as a chat attachment, only when the user asks for a file.",
        "parameters": {"type": "object", "properties": {
            "format": {"type": "string", "description": "File extension, for example pdf, docx, xlsx, csv, md, txt, json."}
        }, "required": ["format"]}}})
}

/// Why the first action failed: `AgentUnavailable(reason)` (a short fixed code), or an
/// exception the Python function lets through.
#[derive(Debug, Clone, PartialEq)]
pub enum AgentError {
    Unavailable(String),
    Raise(Raise),
}

impl From<Raise> for AgentError {
    fn from(r: Raise) -> Self {
        AgentError::Raise(r)
    }
}

/// What reading the stream can raise, grouped by the `except` clause that catches it.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamError {
    /// `urllib.error.URLError`, `TimeoutError`, `OSError`, with `str(error)`.
    Os(String),
    /// `ValueError` (undecodable or invalid JSON line).
    Value,
    /// Anything else: not caught.
    Raise(Raise),
}

/// `stream(payload, timeout)`: Ollama's chat stream, one decoded JSON chunk at a time. The
/// caller may stop early. `start` is called once per request (the retry calls it again).
pub trait ModelStream {
    fn start(&mut self, payload: &Value, timeout: f64) -> Result<(), StreamError>;
    /// The next chunk (any JSON value; a non-dict is a model error), `None` at the end.
    fn next_chunk(&mut self) -> Result<Option<Value>, StreamError>;
    /// The engine advertises grammar-constrained classification and idle-only prewarming.
    fn compact_router(&mut self) -> bool { false }
    /// A chat model stands in for [`ROUTER_MODEL`] ([`router_stands_in`]): the engine would run the
    /// classifier in the slot that holds that model's chat.
    fn router_away(&mut self) -> bool {
        false
    }
    /// One model in memory (the engine's `memory_mode`): the classifier is the loaded level and its
    /// quick choice stands without a thinking call ([`one_model_in_tags`]).
    fn one_model(&mut self) -> bool {
        false
    }
    /// The model the engine serves as the classifier was measured to route better when it reasons
    /// first (the engine catalog's `router_thinks`, [`router_thinks_in_ps`]): only then is a quick
    /// choice confirmed by a thinking call. Unknown, or a model not measured: no thinking call.
    fn router_thinks(&mut self) -> bool {
        false
    }
    /// The engine answers (it is alive, working on other requests or loading): a route call that
    /// waited and got no answer is asked again ([`first_action_with`]). Unknown: false, as before.
    fn engine_alive(&mut self) -> bool {
        false
    }
    /// The pause before a busy route call is asked again (tests: none).
    fn pause(&mut self, seconds: f64) {
        let _ = seconds;
    }
    /// How long a call must have waited to count as waiting for a busy engine ([`BUSY_WAIT_S`]).
    fn busy_wait_s(&mut self) -> f64 {
        BUSY_WAIT_S
    }
}

/// `hashlib.sha256((text or '').encode('utf-8')).hexdigest()`.
pub fn text_sha256(text: Option<&str>) -> String {
    text::sha256_hex(text.unwrap_or("").as_bytes())
}

fn empty_action(route: &str) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("route".into(), json!(route));
    out.insert("runtime".into(), Value::Null);
    out.insert("graphical".into(), json!(false));
    out.insert("desktop".into(), json!(false));
    out.insert("file_format".into(), json!(""));
    out.insert("task".into(), json!(""));
    out
}

/// `x.get(key)` where Python would raise AttributeError on a non-dict.
fn dict_get<'a>(value: &'a Value, key: &str) -> Result<&'a Value, Raise> {
    match value {
        Value::Object(_) => Ok(get(value, key)),
        other => Err(Raise::no_get(other)),
    }
}

/// `value or {}` followed by `.get`: falsy values become `{}`.
fn or_dict(value: &Value) -> Value {
    if truthy(value) {
        value.clone()
    } else {
        Value::Object(Map::new())
    }
}

/// `_action_from_call(call)`.
/// run_command's inputs: text files with plain names the command finds in in/ (owui-native live test,
/// 2026-10-30: "se gli passo 5, 6, 10 e 7 cosa stampa?" had no way to give the delivered program data).
pub fn command_inputs(value: &Value) -> Vec<Value> {
    command_inputs_checked(value).0
}

/// The longest run of one repeated piece inside a typed input's text that [`loops`] still takes for
/// data (a column of zeros), not for a model writing in a loop. It bounds no ordinary input: every typed
/// input with a plain name reaches the command, however many and however long. Only a text whose end
/// repeats one piece of at most [`REPEAT_UNIT`] characters for more than this is taken for a model
/// stuck in a loop while it writes the call: no command runs, and the answer says so ([`REPETITION_NOTE`]).
pub const COMMAND_INPUT_CHARS: usize = 65536;

/// [`command_inputs`] and the ones that cannot be written, each `{"name", "why"}`: `name` (not a plain
/// file name), `shape` (not a name and a text; named by its position from 1), `twice` (a name already
/// given: the second would replace the first). Audit 2026-11-29: inputs past the fourth or longer than
/// 65,536 characters were dropped and the command ran without them and failed; now there is no count or
/// size per input, and a command with an input it cannot get does not run (`chat_commands::run_turn`).
pub fn command_inputs_checked(value: &Value) -> (Vec<Value>, Vec<Value>) {
    let mut found: Vec<Value> = Vec::new();
    let mut dropped = Vec::new();
    for (i, item) in value.as_array().map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
        let (Some(name), Some(text)) = (get(item, "name").as_str(), get(item, "text").as_str()) else {
            let label = get(item, "name").as_str().filter(|n| !n.is_empty()).map_or_else(|| (i + 1).to_string(), |n| text::head(n, 80).to_string());
            dropped.push(json!({"name": label, "why": "shape"}));
            continue;
        };
        let why = if !pycompat::pyre!(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,79}").is_fullmatch(name) {
            "name"
        } else if found.iter().any(|f| f["name"].as_str() == Some(name)) {
            "twice"
        } else {
            found.push(json!({"name": name, "text": text}));
            continue;
        };
        dropped.push(json!({"name": text::head(name, 80), "why": why}));
    }
    (found, dropped)
}

/// What the person and the model read when typed inputs cannot be written in in/ (`dropped` from
/// [`command_inputs_checked`]: then the command does not run) or an attachment of the same name is used
/// instead (`shadowed`: the command runs on the attachment). `None` when every input is written.
pub fn dropped_inputs_line(dropped: &Value, shadowed: &[String]) -> Option<String> {
    let mut parts: Vec<String> = dropped
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| {
            let name = get(d, "name").as_str().unwrap_or("?");
            let why = match get(d, "why").as_str() {
                Some("name") => tr("nome non semplice"),
                Some("twice") => tr("nome già dato a un altro file"),
                _ => tr("senza un nome e un testo"),
            };
            format!("{name} ({why})")
        })
        .collect();
    let lost = parts.len();
    parts.extend(shadowed.iter().map(|name| format!("{name} ({})", tr("c'è un allegato con questo nome: uso l'allegato"))));
    if parts.is_empty() {
        return None;
    }
    if lost > 0 {
        let mut line = trf!("Non ho eseguito il comando: non potevo scrivere in in/ questi dati scritti nel messaggio: {}.", parts.join(", "));
        line.push(' ');
        line.push_str(tr("Ogni file scritto nel messaggio ha un nome semplice e diverso dagli altri (lettere, cifre, . _ -) e un testo: invia di nuovo il messaggio con nomi così, o allega i dati come file."));
        return Some(line);
    }
    Some(trf!("Il comando non ha ricevuto in in/ questi dati scritti nel messaggio: {}.", parts.join(", ")))
}

pub fn action_from_call(call: &Value) -> Result<Option<Value>, Raise> {
    let call = or_dict(call);
    let function = or_dict(dict_get(&call, "function")?);
    let mut arguments = dict_get(&function, "arguments")?.clone();
    if let Some(text) = pyobj::py_str(&arguments) {
        arguments = pyobj::loads_units(&text.units(), &pyobj::Loads::default()).unwrap_or_else(|_| json!({}));
    }
    let arguments = if pyobj::is_dict(&arguments) { arguments } else { json!({}) };
    let name = get(&function, "name");
    let arg = |key: &str| get(&arguments, key);
    let plain_or_empty = |key: &str| if truthy(arg(key)) { py_str(arg(key)) } else { String::new() };
    let action = match name.as_str() {
        Some("start_project") => {
            let runtime = arg("runtime");
            let mut out = empty_action("develop");
            if let Some(delivery @ ("auto" | "project_zip")) = arg("delivery").as_str() {
                out.insert("delivery".into(), json!(delivery));
            }
            out.insert("runtime".into(), if runtime.as_str().is_some_and(|r| RUNTIMES.contains(&r)) { runtime.clone() } else { Value::Null });
            out.insert("graphical".into(), json!(arg("graphical") == &json!(true)));
            out.insert("desktop".into(), json!(arg("save_to_desktop") == &json!(true)));
            out.insert("task".into(), json!(text::head(&plain_or_empty("task"), 300)));
            out
        }
        Some("run_command") => {
            let command = plain_or_empty("command");
            let command = text::strip(&command);
            if command.is_empty() {
                return Ok(None);
            }
            let mut out = empty_action("command");
            // Whole: a command cut at 2,000 characters ran something the model did not write.
            out.insert("command".into(), json!(command));
            let (inputs, dropped) = command_inputs_checked(arg("inputs"));
            if !inputs.is_empty() {
                out.insert("inputs".into(), Value::Array(inputs));
            }
            if !dropped.is_empty() {
                out.insert("inputs_dropped".into(), Value::Array(dropped));
            }
            out
        }
        Some("reply") => {
            let mut out = empty_action("chat");
            out.insert("reply".into(), json!(if arg("kind") == &json!("question") { "question" } else { "answer" }));
            out
        }
        Some("create_file") => {
            let lowered = text::lower(&plain_or_empty("format"));
            let fmt = text::lstrip_chars(text::strip(&lowered), ".");
            let mut out = empty_action("file");
            out.insert("file_format".into(), json!(if FILE_FORMATS.contains(&fmt) { fmt } else { "" }));
            out
        }
        _ => return Ok(None),
    };
    Ok(Some(Value::Object(action)))
}

/// The model's first action for this conversation, thinking first only where the engine's model was
/// measured to gain from it ([`ModelStream::router_thinks`]). Errors with `AgentUnavailable`.
///
/// Reasoning that fills the whole output cap gets one retry without it: Light then chose in
/// 3-4 s where it had reasoned for 15-30 s and given nothing (0.2.14 native round, 2026-10-24).
pub fn first_action(
    messages: &Value,
    model: &Value,
    project_mode: bool,
    timeout: f64,
    stream: &mut dyn ModelStream,
) -> Result<Value, AgentError> {
    let think = stream.router_thinks();
    first_action_with(messages, model, project_mode, timeout, stream, think)
}

/// [`first_action`] with thinking chosen by the caller.
pub fn first_action_with(
    messages: &Value,
    model: &Value,
    project_mode: bool,
    timeout: f64,
    stream: &mut dyn ModelStream,
    think: bool,
) -> Result<Value, AgentError> {
    match first_action_busy(messages, model, project_mode, timeout, stream, &json!(think), false) {
        Err(AgentError::Unavailable(reason)) if reason == "truncated" && think => {}
        other => return other,
    }
    // The timeout is silence, not a budget for both calls: the retry has it whole.
    let mut action = first_action_busy(messages, model, project_mode, timeout, stream, &json!(false), false)?;
    if let Value::Object(map) = &mut action {
        map.insert("think_retried".into(), json!(true));
    }
    Ok(action)
}

/// A route call that waited at least this long and got no action waited for a busy engine (a job's
/// turn holding the model, a load), not for a refusal, which comes at once.
pub const BUSY_WAIT_S: f64 = 30.0;

/// How many times a busy route call is sent again: each waited at least [`BUSY_WAIT_S`] (the engine's
/// own wait for a slot is 15 minutes), so this bounds only an engine that fails slowly every time.
pub const BUSY_RETRIES: usize = 8;

/// [`first_action_once`], asked again while the engine is busy: a call that waited [`BUSY_WAIT_S`] or
/// more and ended without an answer (the engine's own wait limit, a 503, the silence limit) is sent
/// again as long as the engine answers. Founder, 2026-11-29: a request to make a PDF went down the chat
/// path because the classifier «did not choose in time» while a job held the model; only a dead engine
/// stops the route, as it stops an answer.
fn first_action_busy(messages: &Value, model: &Value, project_mode: bool, timeout: f64, stream: &mut dyn ModelStream, think: &Value, compact: bool) -> Result<Value, AgentError> {
    let mut again = 0;
    loop {
        let asked = monotonic();
        let action = if compact {
            compact_action(messages, model, project_mode, timeout, stream)
        } else {
            first_action_once(messages, model, project_mode, timeout, stream, think)
        };
        match action {
            Err(AgentError::Unavailable(reason))
                if matches!(reason.as_str(), "timeout" | "busy" | "model_error" | "unreachable")
                    && again < BUSY_RETRIES
                    && monotonic() - asked >= stream.busy_wait_s()
                    && stream.engine_alive() =>
            {
                eprintln!("[earendel-host] route call ended without an answer after {:.0} s ({reason}) while the engine works: asked again", monotonic() - asked);
                again += 1;
                stream.pause(2.0);
            }
            other => return other,
        }
    }
}

/// The text of the last user message (plain or in parts).
fn last_user_text(messages: &[Value]) -> String {
    let Some(m) = messages.iter().rev().find(|m| get(m, "role").as_str() == Some("user")) else { return String::new() };
    match get(m, "content") {
        Value::String(t) => t.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    }
    .to_lowercase()
}

/// The person rules out writing or running code ("senza scrivere programmi", "niente codice",
/// "without writing code"): only the chat answers (live test final15: such a request went to
/// run_command and failed).
pub fn forbids_code(text: &str) -> bool {
    const SAID: [&str; 18] = [
        "senza scrivere programm", "senza scrivere codice", "senza scrivere script", "senza programmi", "senza codice",
        "senza usare programm", "senza eseguire", "niente codice", "nessun programma", "non scrivere codice", "non scrivere programm",
        "non scrivere script", "without writing code", "without writing a program", "without code", "no code", "don't write code",
        "do not write code",
    ];
    SAID.iter().any(|s| text.contains(s))
}

/// The person asks what was released most recently ("l'ultima versione di …", "latest release"):
/// the web knows it, an installed program only knows itself (live test final15: `node --version`
/// answered with the Mac's own Node).
pub fn asks_latest_release(text: &str) -> bool {
    const SAID: [&str; 12] = [
        "ultima versione", "versione più recente", "versione piu recente", "ultima release", "ultima uscita", "uscita più recente",
        "ultimo rilascio", "latest version", "latest release", "newest version", "most recent version", "current version of",
    ];
    SAID.iter().any(|s| text.contains(s))
}

/// The request body of one attempt (`payload` in `_first_action`).
pub fn payload(messages: &Value, model: &Value, project_mode: bool, think: &Value) -> Result<Value, Raise> {
    let Value::Array(messages) = messages else {
        return Err(Raise::new("TypeError", format!("can only concatenate list (not \"{}\") to list", pyobj::type_name(messages))));
    };
    let mut system = if project_mode { format!("{SYSTEM}\n{PROJECT_SYSTEM}") } else { SYSTEM.to_string() };
    let line = earendel_i18n::answer_language_line_en();
    if !line.is_empty() {
        system.push('\n');
        system.push_str(line);
    }
    let said = last_user_text(messages);
    let tools = if project_mode {
        vec![start_project_tool()]
    } else if forbids_code(&said) {
        vec![create_file_tool(), reply_tool()]
    } else if asks_latest_release(&said) {
        vec![start_project_tool(), create_file_tool(), reply_tool()]
    } else {
        vec![start_project_tool(), create_file_tool(), run_command_tool(), reply_tool()]
    };
    let all = bounded_messages(messages, &system, json!(&tools).to_string().len());
    // No output cap of Earendel's (audit 2026-11-29; founder: no output cap cuts a slow model): Ollama
    // emits a tool call only once it is whole, and a run_command with its typed inputs outgrew the
    // 320 / 600 tokens it had, ended with no text and fell to the chat as «truncated». The engine bounds
    // the call at the model's maximum; prose stops at ANSWER_CHARS, thinking at ROUTER_THINKING.
    // `earendel_internal`: the embedded engine never takes the classifier's call for the person's
    // choice of a level (memory_mode «one»); llama-server never sees it (translate.rs keeps the
    // sampling keys only).
    let mut options = json!({"temperature": 0, "earendel_internal": true});
    if think == &json!(true) {
        options["thinking_budget_tokens"] = json!(ROUTER_THINKING);
        options["reasoning_budget_message"] = json!(ROUTER_CLOSE);
    }
    Ok(json!({"model": model, "stream": true, "think": think, "options": options, "tools": tools, "messages": all}))
}

fn bounded_messages(messages: &[Value], system: &str, tool_bytes: usize) -> Vec<Value> {
    // History is bounded in characters, and attachment previews follow the current question.
    // Budget their UTF-8 bytes for the smallest router, leaving room for the template and reply.
    let mut room = (32_768usize - 4096 - 1024).saturating_sub(system.len() + tool_bytes);
    let mut recent = Vec::new();
    for message in messages.iter().rev() {
        let content = message["content"].as_str().unwrap_or("");
        if content.len() > room && !recent.is_empty() {
            break;
        }
        let mut message = message.clone();
        if content.len() > room {
            // The current question comes first; an unusually long list of file notes can follow.
            message["content"] = json!(&content[..content.floor_char_boundary(room)]);
        }
        room = room.saturating_sub(content.len());
        recent.push(message);
    }
    let mut all = vec![json!({"role": "system", "content": system})];
    all.extend(recent.into_iter().rev());
    all
}

/// The router's instructions. `format_in_chat` (`format_answers_in_chat` in arc-settings.json, on by default)
/// adds that an answer to read in the chat is chat whatever its format: quick check «extraction» asks for
/// «soltanto un oggetto JSON», the router sent it to file, and a file turn answered in words saves nothing.
pub fn router_system(format_in_chat: bool) -> String {
    let file = if format_in_chat {
        "file: create or edit a downloadable document when the person asks for a file; give its format. An answer to read in the chat is chat, even in a format such as JSON, YAML or a table. "
    } else {
        "file: create or edit a downloadable document; give its format. "
    };
    [
        "Classify the latest user message in context. chat: answer, explain, search, discuss or read an attachment. ",
        "question: clarification needed. ",
        file,
        "develop: build or change software to keep; give its runtime, graphical (native window) and desktop (save there). ",
        "command: run a program once on data now; a script the person asks to write is develop, even if they ask to try it. Classify the requested outcome, independently of the language of the request or formats consumed by the software. ",
        "For develop, set delivery to auto unless the person explicitly asks for a source archive (project_zip). Omit irrelevant or unspecified fields.",
    ]
    .concat()
}

/// The embedded engine translates this schema to llama.cpp's grammar. Only command
/// preparation needs free text. It runs after classification and keeps the normal input checks.
fn compact_payload(messages: &Value, model: &Value, project_mode: bool) -> Result<Value, Raise> {
    let messages = messages.as_array().ok_or_else(|| Raise::new("TypeError", "expected a list of classifier messages"))?;
    let said = last_user_text(messages);
    // A flat grammar let the model end a development decision with just
    // "delivery", even for an explicitly named runtime. Require the two
    // choices only for software. Keep the existing route restrictions.
    let mut alternatives = Vec::new();
    let code = project_mode || !forbids_code(&said);
    if !project_mode {
        let mut replies = vec!["chat", "question"];
        if code && !asks_latest_release(&said) {
            replies.push("command");
        }
        alternatives.push(json!({"type":"object","properties":{
            "route":{"type":"string","enum":replies}
        },"required":["route"],"additionalProperties":false}));
        alternatives.push(json!({"type":"object","properties":{
            "route":{"type":"string","enum":["file"]},
            "format":{"type":"string","enum":FILE_FORMATS}
        },"required":["route"],"additionalProperties":false}));
    }
    if code {
        let mut runtimes = RUNTIMES.to_vec();
        runtimes.push("unknown");
        alternatives.push(json!({"type":"object","properties":{
            "route":{"type":"string","enum":["develop"]},
            "runtime":{"type":"string","enum":runtimes}, "delivery":{"type":"string","enum":["auto","project_zip"]},
            "graphical":{"type":"boolean"},"desktop":{"type":"boolean"}
        },"required":["route","runtime","delivery"],"additionalProperties":false}));
    }
    let schema = json!({"oneOf":alternatives});
    let system = router_system(crate::arc_settings::ArcSettings::current().format_answers_in_chat);
    Ok(json!({"model":model, "stream":true, "think":false,
        // thinking_budget_tokens 0: on llama.cpp b12977 Gemma 4 E4B reasons under the schema although
        // enable_thinking is false, and spent the 64 tokens before any JSON (rc.12 check, 2026-12-08).
        "options":{"temperature":0,"earendel_internal":true,"num_predict":64,"thinking_budget_tokens":0}, "format":schema,
        "messages":bounded_messages(messages, &system, 0)}))
}

fn compact_action(messages: &Value, model: &Value, project_mode: bool, timeout: f64, stream: &mut dyn ModelStream) -> Result<Value, AgentError> {
    let mut body = compact_payload(messages, model, project_mode)?;
    body["options"]["earendel_selected_router"] = json!(true);
    stream.start(&body, timeout).map_err(stream_error)?;
    let mut text = String::new();
    while let Some(chunk) = stream.next_chunk().map_err(stream_error)? {
        if truthy(&chunk["error"]) {
            return Err(AgentError::Unavailable("model_error".into()));
        }
        if let Some(part) = chunk["message"]["content"].as_str() {
            text.push_str(part);
        }
        if chunk["done"] == true {
            if chunk["prompt_eval_count"].is_number() {
                eprintln!("[earendel-host] classifier tokens: prompt {}, cached {}, output {}; prompt ns {}, output ns {}",
                    chunk["prompt_eval_count"], chunk["prompt_cached_count"], chunk["eval_count"],
                    chunk["prompt_eval_duration"], chunk["eval_duration"]);
            }
            break;
        }
    }
    let invalid = || AgentError::Unavailable("invalid_response".into());
    let choice: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
    let route = choice["route"].as_str().ok_or_else(invalid)?;
    if !body["format"]["oneOf"].as_array().is_some_and(|branches| branches.iter().any(|b| {
        b["properties"]["route"]["enum"].as_array().is_some_and(|routes| routes.contains(&choice["route"]))
    })) {
        return Err(invalid());
    }
    if route == "command" {
        let mut command = payload(messages, model, false, &json!(false))?;
        command["messages"][0]["content"] = json!("Prepare the requested one-off command by calling run_command with its inputs.");
        command["tools"] = json!([run_command_tool()]);
        command["options"]["earendel_selected_router"] = json!(true);
        // A command route that writes no command answers in the chat (founder, 2026-12-09): Gemma 4 E4B
        // routed «Scrivi soltanto PRONTO.» as command and the message failed with invalid_response.
        let answer = || {
            let mut chat = empty_action("chat");
            chat.insert("reply".into(), json!("answer"));
            Ok(Value::Object(chat))
        };
        return match read_tool_action(&command, timeout, stream) {
            Ok(action) if action["route"] == "command" => Ok(action),
            Ok(_) => answer(),
            Err(AgentError::Unavailable(reason)) if reason == "invalid_response" || reason == "empty" => answer(),
            Err(e) => Err(e),
        };
    }
    let mut action = empty_action(if route == "question" { "chat" } else { route });
    match route {
        "chat" | "question" => { action.insert("reply".into(), json!(if route == "question" { "question" } else { "answer" })); }
        "file" => { action.insert("file_format".into(), json!(choice["format"].as_str().filter(|f| FILE_FORMATS.contains(f)).unwrap_or(""))); }
        "develop" => {
            if let Some(delivery @ ("auto" | "project_zip")) = choice["delivery"].as_str() {
                action.insert("delivery".into(), json!(delivery));
            }
            action.insert("runtime".into(), json!(choice["runtime"].as_str().filter(|r| RUNTIMES.contains(r))));
            action.insert("graphical".into(), json!(choice["graphical"] == true));
            action.insert("desktop".into(), json!(choice["desktop"] == true));
            let said = messages.as_array().and_then(|m| m.last()).and_then(|m| m["content"].as_str()).unwrap_or("");
            action.insert("task".into(), json!(text::head(said, 300)));
        }
        _ => return Err(invalid()),
    }
    Ok(Value::Object(action))
}

/// How long the primer may take, a model load included.
pub const PRIME_TIMEOUT_S: f64 = 180.0;

/// The embedded engine reads the classified turn's prefix through its idle-only prewarm path.
/// Older engines receive the original one-token Light primer.
pub fn prime_router(stream: &mut dyn ModelStream) -> Result<(), StreamError> {
    if stream.compact_router() {
        let messages = json!([{"role":"user","content":crate::task_loop::prewarm::MARK}]);
        let body = compact_payload(&messages, &json!(agent_model(&Value::Null)), false).map_err(StreamError::Raise)?;
        stream.start(&body, PRIME_TIMEOUT_S)?;
        while stream.next_chunk()?.is_some() {}
        return Ok(());
    }
    let messages = json!([{"role": "user", "content": "."}]);
    let mut body = payload(&messages, &json!(ROUTER_MODEL), false, &json!(false)).map_err(StreamError::Raise)?;
    body["options"]["num_predict"] = json!(1);
    stream.start(&body, PRIME_TIMEOUT_S)?;
    while stream.next_chunk()?.is_some() {}
    Ok(())
}

/// Only one start fits in a single slot. The native chat goes straight to its
/// tools, bypassing the compact classifier. After jobs and on two-model Macs
/// keep the existing classifier primer. Never add a second prediction.
fn prime_for_slot(stream: &mut dyn ModelStream, startup: bool, native: impl FnOnce() -> Option<Value>) -> Result<&'static str, StreamError> {
    if startup && stream.one_model() && stream.compact_router() {
        if let Some(body) = native() {
            stream.start(&body, PRIME_TIMEOUT_S)?;
            while stream.next_chunk()?.is_some() {}
            return Ok("native chat");
        }
    }
    prime_router(stream)?;
    Ok("classifier")
}

/// The host can start before its working model finishes loading.
pub fn prime_router_in_background() {
    prime_in_background(crate::task_loop::runtime_env::engine_jobs_open, true);
}

/// How long after the last developer job the host waits for Light to be back, and how often it looks.
pub const REPRIME_WAIT_S: f64 = 1800.0;
pub const REPRIME_POLL_S: f64 = 5.0;

/// After the last developer job closes (the engine unloaded Light for it, final27c: the next route
/// took 7.5 s): while no job is open, [`prime_router`] puts the classifier's prompt back into Light's
/// slot as soon as `may_prime` ([`router_may_prime`]): at once when loading Light unloads no chat
/// model (live final27d: Light came back by itself three minutes after the job, and the first chat
/// took 14.1 s), else once the engine has loaded Light back. Gives up past `wait_s`.
pub fn reprime_after_job(
    jobs_open: &dyn Fn() -> usize,
    may_prime: &mut dyn FnMut() -> bool,
    prime: &mut dyn FnMut() -> Result<(), StreamError>,
    sleep: &mut dyn FnMut(f64),
    wait_s: f64,
    poll_s: f64,
) -> bool {
    let polls = (wait_s / poll_s).ceil() as usize;
    for polled in 0..=polls {
        if jobs_open() > 0 {
            return false;
        }
        if may_prime() {
            return prime().is_ok();
        }
        if polled < polls {
            sleep(poll_s);
        }
    }
    false
}

/// An `/api/ps` reply's `expires_at` for a model kept forever (the engine writes year 2318).
fn kept_forever(expires_at: &Value) -> bool {
    expires_at.as_str().and_then(|t| t.get(..4)).and_then(|y| y.parse::<u32>().ok()).is_some_and(|year| year >= 2100)
}

/// Priming [`ROUTER_MODEL`] now unloads no chat model: it is loaded, or every other chat model loaded
/// is kept forever, which the engine never unloads for Light (a big kept model never goes for a
/// smaller one). A chat model kept only for a while could be unloaded for it and loaded again for
/// the answer. `reply` is `/api/ps`; whether one model only is in memory is said elsewhere
/// ([`router_may_prime_at`]).
pub fn router_may_prime(reply: &[u8]) -> bool {
    let Some(models) = serde_json::from_slice::<Value>(reply).ok().and_then(|v| v["models"].as_array().cloned()) else { return false };
    let name = |e: &Value| e["name"].as_str().or(e["model"].as_str()).unwrap_or("").to_string();
    router_in_ps(reply)
        || models.iter().filter(|e| CHAT_MODELS.contains(&name(e).as_str())).all(|e| kept_forever(&e["expires_at"]))
}

/// The classifier ([`agent_model`]) is among the models of an `/api/ps` reply.
pub fn router_in_ps(reply: &[u8]) -> bool {
    serde_json::from_slice::<Value>(reply)
        .ok()
        .and_then(|v| {
            let router = json!(agent_model(&Value::Null));
            v["models"].as_array().map(|m| m.iter().any(|e| e["name"] == router || e["model"] == router))
        })
        .unwrap_or(false)
}

/// A compact primer can use the loaded working model: the engine runs it only while idle.
/// Legacy single-model engines cannot provide this guarantee. Two-model engines additionally
/// check whether bringing back Light could unload a chat model.
pub fn router_may_prime_at(base: &str) -> bool {
    let mut http = OllamaHttp::new(base).probing_router();
    // A missed /api/tags probe must not turn a single-model Mac into a
    // two-model one. An empty /api/ps would then authorize a cold load.
    if !http.has_model_listing() {
        return false;
    }
    let one = http.one_model();
    if one && !http.compact_router() {
        return false;
    }
    let request = crate::resident_model::io::HttpRequest::get(format!("{base}/api/ps"), 3.0);
    crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).is_ok_and(|r| if one { router_in_ps(&r) || router_stands_in(&r) } else { router_may_prime(&r) })
}

/// An `/api/tags` reply of the embedded engine with `memory_mode` «one» (output/memoria-modelli): only
/// the working level is in memory. The engine says it there, never in `/api/ps` (facade.rs `tags()`).
/// Ollama and older engines say nothing: two.
pub fn one_model_in_tags(reply: &[u8]) -> bool {
    serde_json::from_slice::<Value>(reply).ok().is_some_and(|v| v["memory_mode"] == json!("one"))
}

/// An `/api/ps` reply whose entry for the classifier ([`agent_model`]) says its model was measured to
/// route better when it reasons first (`router_thinks`, the engine catalog's). Missing: false.
pub fn router_thinks_in_ps(reply: &[u8]) -> bool {
    let router = json!(agent_model(&Value::Null));
    serde_json::from_slice::<Value>(reply)
        .ok()
        .and_then(|v| v["models"].as_array().and_then(|m| m.iter().find(|e| e["name"] == router || e["model"] == router).map(|e| e["router_thinks"] == json!(true))))
        .unwrap_or(false)
}

/// An `/api/ps` reply where [`ROUTER_MODEL`] is not loaded and a chat model is: Light yielded its room
/// (Heavy first) and the engine gives its requests to that model, which has one slot for its chat.
pub fn router_stands_in(reply: &[u8]) -> bool {
    let Some(models) = serde_json::from_slice::<Value>(reply).ok().and_then(|v| v["models"].as_array().cloned()) else { return false };
    let name = |e: &Value| e["name"].as_str().or(e["model"].as_str()).unwrap_or("").to_string();
    !router_in_ps(reply) && models.iter().any(|e| CHAT_MODELS.contains(&name(e).as_str()))
}

static REPRIMING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// [`reprime_after_job`] on a thread of its own against the model port, one at a time; `jobs_open`
/// counts the developer jobs this host has open in the engine.
pub fn reprime_after_job_in_background(jobs_open: fn() -> usize) {
    prime_in_background(jobs_open, false);
}

fn prime_in_background(jobs_open: fn() -> usize, startup: bool) {
    use std::sync::atomic::Ordering;
    if std::env::var("EARENDEL_AGENT_OFF").as_deref() == Ok("1") || REPRIMING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        let started = monotonic();
        let base = ollama_url();
        // Legacy single-model engines lack the idle-only primer.
        let mut http = OllamaHttp::new(&base).probing_router();
        if http.one_model() && !http.compact_router() {
            REPRIMING.store(false, Ordering::SeqCst);
            return;
        }
        let mut may_prime = || router_may_prime_at(&base);
        let mut kind = "background";
        let mut prime = || {
            let mut http = OllamaHttp::new(&base).probing_router();
            // The engine can also disappear between the poll and the primer.
            if !http.has_model_listing() {
                kind = "skipped (model listing unavailable)";
                return Ok(());
            }
            if startup && crate::chat_v1::working() {
                kind = "skipped (chat busy)";
                return Ok(());
            }
            kind = prime_for_slot(&mut http, startup, crate::chat_v1::runner::startup_primer)?;
            Ok(())
        };
        let mut sleep = |s: f64| std::thread::sleep(std::time::Duration::from_secs_f64(s));
        let primed = reprime_after_job(&jobs_open, &mut may_prime, &mut prime, &mut sleep, REPRIME_WAIT_S, REPRIME_POLL_S);
        let said = if primed { kind } else { "not primed" };
        eprintln!("[earendel-host] primer request: {said} in {:.1} s", monotonic() - started);
        REPRIMING.store(false, Ordering::SeqCst);
    });
}

fn stream_error(error: StreamError) -> AgentError {
    match error {
        StreamError::Os(text) => AgentError::Unavailable(
            if text.contains("timed out") {
                "timeout"
            } else if text.starts_with("HTTP Error 503") {
                "busy"
            } else {
                "unreachable"
            }
            .into(),
        ),
        StreamError::Value => AgentError::Unavailable("invalid_response".into()),
        StreamError::Raise(r) => AgentError::Raise(r),
    }
}

/// `_first_action`.
pub fn first_action_once(
    messages: &Value,
    model: &Value,
    project_mode: bool,
    timeout: f64,
    stream: &mut dyn ModelStream,
    think: &Value,
) -> Result<Value, AgentError> {
    let mut payload = payload(messages, model, project_mode, think)?;
    payload["options"]["earendel_selected_router"] = json!(true);
    read_tool_action(&payload, timeout, stream)
}

fn read_tool_action(payload: &Value, timeout: f64, stream: &mut dyn ModelStream) -> Result<Value, AgentError> {
    let mut text_so_far = String::new();
    // The tool call being written (the engine's `earendel_call` pieces) and how much of it was checked.
    let mut call_so_far = String::new();
    let mut checked = 0usize;
    // `timeout` is the silence between pieces: the stream's own read limit (no wall clock on the call).
    stream.start(payload, timeout).map_err(stream_error)?;
    loop {
        let chunk = match stream.next_chunk().map_err(stream_error)? {
            Some(chunk) => chunk,
            None => break,
        };
        if !pyobj::is_dict(&chunk) || truthy(get(&chunk, "error")) {
            return Err(AgentError::Unavailable("model_error".into()));
        }
        if let Some(piece) = get(&chunk, "earendel_call").as_str() {
            call_so_far.push_str(piece);
            if call_so_far.len() >= checked + 64 {
                checked = call_so_far.len();
                if loops(&call_so_far) {
                    return Err(AgentError::Unavailable("repetition".into()));
                }
            }
            continue;
        }
        let message = or_dict(get(&chunk, "message"));
        let calls = dict_get(&message, "tool_calls")?;
        let calls: Vec<Value> = match calls {
            _ if !truthy(calls) => Vec::new(),
            Value::Array(items) => items.clone(),
            // A str iterates its characters, a dict its keys: each is a str, whose .get fails.
            Value::String(s) => s.chars().map(|c| Value::String(c.to_string())).collect(),
            Value::Object(map) => map.keys().map(|k| Value::String(k.clone())).collect(),
            other => return Err(Raise::new("TypeError", format!("'{}' object is not iterable", pyobj::type_name(other))).into()),
        };
        for call in &calls {
            let name = &call["function"]["name"];
            if !payload["tools"].as_array().is_some_and(|tools| tools.iter().any(|tool| &tool["function"]["name"] == name)) {
                return Err(AgentError::Unavailable("invalid_response".into()));
            }
            if let Some(action) = action_from_call(call)? {
                return Ok(action);
            }
        }
        let content = dict_get(&message, "content")?;
        if truthy(content) {
            match content.as_str() {
                Some(piece) => text_so_far.push_str(piece),
                None => {
                    return Err(Raise::new(
                        "TypeError",
                        format!("can only concatenate str (not \"{}\") to str", pyobj::type_name(content)),
                    )
                    .into())
                }
            }
        }
        let stripped_empty = text::strip(&text_so_far).is_empty();
        if truthy(get(&chunk, "done")) && stripped_empty && get(&chunk, "done_reason") == &json!("length") {
            return Err(AgentError::Unavailable("truncated".into()));
        }
        if text::len(text::strip(&text_so_far)) >= ANSWER_CHARS || truthy(get(&chunk, "done")) {
            break;
        }
    }
    if text::strip(&text_so_far).is_empty() {
        return Err(AgentError::Unavailable("empty".into()));
    }
    if payload["options"]["earendel_selected_router"] == true {
        return Err(AgentError::Unavailable("invalid_response".into()));
    }
    Ok(Value::Object(empty_action("chat")))
}

/// What the old keyword rules would have chosen; logged, never obeyed.
pub fn keyword_opinion(body: &Value, routes: &Routes) -> Result<&'static str, Raise> {
    let Value::Object(map) = body else {
        return Err(Raise::new("AttributeError", format!("'{}' object has no attribute 'items'", pyobj::type_name(body))));
    };
    let mut plain = map.clone();
    plain.shift_remove(ROUTE_KEY);
    let plain = Value::Object(plain);
    if di::developer_request(&plain, false, routes).is_some() {
        return Ok("develop");
    }
    let contract = file_contract::requested_file_with(&plain, false, routes);
    Ok(match contract {
        Some(c) if truthy(&c) && !truthy(get(&c, "skill_id")) => "file",
        _ => "chat",
    })
}

/// The dict messages of `body.get('messages') or []` (iteration of a str or dict yields no
/// dicts; a number cannot be iterated).
fn body_messages(body: &Value) -> Result<Vec<Value>, Raise> {
    let messages = get(body, "messages");
    match messages {
        _ if !truthy(messages) => Ok(Vec::new()),
        Value::Array(items) => Ok(items.iter().filter(|m| pyobj::is_dict(m)).cloned().collect()),
        Value::String(_) | Value::Object(_) => Ok(Vec::new()),
        other => Err(Raise::new("TypeError", format!("'{}' object is not iterable", pyobj::type_name(other)))),
    }
}

fn iterate(history: &Value) -> Result<Vec<Value>, Raise> {
    match history {
        Value::Array(items) => Ok(items.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(map) => Ok(map.keys().map(|k| Value::String(k.clone())).collect()),
        other => Err(Raise::new("TypeError", format!("'{}' object is not iterable", pyobj::type_name(other)))),
    }
}

/// Recent turns, oldest first, ending with the current user message (bounded).
pub fn conversation(body: &Value, history: Option<&Value>, routes: &Routes) -> Result<Value, Raise> {
    let current = di::current(body);
    let history: Vec<Value> = match history {
        None => body_messages(body)?,
        Some(h) => iterate(h)?,
    };
    let mut turns: Vec<Value> = Vec::new();
    for message in &history {
        let role = dict_get(message, "role")?;
        let Some(role) = role.as_str().filter(|r| *r == "user" || *r == "assistant") else { continue };
        let content = di::text(dict_get(message, "content")?);
        if !text::strip(&content).is_empty() {
            turns.push(json!({"role": role, "content": text::head(&content, HISTORY_CHARS)}));
        }
    }
    if turns.last().is_some_and(|t| t["role"] == "user" && t["content"].as_str() == Some(text::head(&current, HISTORY_CHARS))) {
        turns.pop();
    }
    let mut parts = vec![classifier_text(&current)];
    for note in [
        project_note(body, &current, Some(&Value::Array(history.clone())), routes)?,
        crate::chat_commands::attachment_note(body)?,
        crate::chat_commands::delivered_note(body)?,
    ] {
        if !note.is_empty() {
            parts.push(note);
        }
    }
    let start = turns.len().saturating_sub(HISTORY_MESSAGES);
    let mut out: Vec<Value> = turns[start..].to_vec();
    out.push(json!({"role": "user", "content": parts.join("\n\n")}));
    Ok(Value::Array(out))
}

/// [`CURRENT_HEAD_CHARS`] and [`CURRENT_TAIL_CHARS`] of a long message, with a mark where the rest was.
fn classifier_text(current: &str) -> String {
    let count = current.chars().count();
    if count <= CURRENT_HEAD_CHARS + CURRENT_TAIL_CHARS {
        return current.to_string();
    }
    let head: String = current.chars().take(CURRENT_HEAD_CHARS).collect();
    let tail: String = current.chars().skip(count - CURRENT_TAIL_CHARS).collect();
    trf!("{}\n[… {} caratteri non mostrati …]\n{}", head, count - CURRENT_HEAD_CHARS - CURRENT_TAIL_CHARS, tail)
}

/// Tell the model when its previous turn in this chat started a project. Without it Light read a
/// correction of a delivered script as "I have not written it yet" and rewrote the script inside
/// run_command until it ran out of tokens (0.2.13 native round, 2026-10-24). The native app sends
/// only the current message: its earlier turns are the saved history.
pub fn project_note(body: &Value, current: &str, history: Option<&Value>, routes: &Routes) -> Result<String, Raise> {
    if body[DELIVERED_KEY]["unfinished"] == true {
        return Ok(crate::language::pick("[Il lavoro sul progetto di questa chat si è interrotto.]",
            "[Work on this chat's project was interrupted.]").into());
    }
    let Some(route) = chat_project(body, current, history, routes)? else { return Ok(String::new()) };
    let runtime = get(&route, "runtime").as_str().filter(|r| *r != "generic" && earendel_core::developer_intent::known_runtime(r)).unwrap_or("software");
    // Naming start_project here made Light deliberate past its output cap on plain questions.
    Ok(trf!("[Un turno precedente di questa chat ha avviato un progetto {}.]", runtime))
}

/// The project route of this chat (its branch, else the saved history), None when it has none.
fn chat_project(body: &Value, current: &str, history: Option<&Value>, routes: &Routes) -> Result<Option<Value>, Raise> {
    let mut priors = di::branch_users(body, current);
    if priors.is_empty() {
        let history = match history {
            Some(h) if truthy(h) => iterate(h)?,
            _ => Vec::new(),
        };
        priors = history
            .iter()
            .filter(|m| pyobj::is_dict(m) && get(m, "role") == &json!("user"))
            .map(|m| di::text(get(m, "content")))
            .collect();
    }
    Ok(nearest_route(&priors, routes).filter(|r| get(r, "route") == &json!("develop")))
}


/// Verbs that ask to make something, in the forms people write them.
const MAKE_VERBS: [&str; 48] = [
    "fammi", "fai", "fate", "preparami", "prepara", "prepari", "preparare", "crea", "creami", "crei", "creare", "costruisci",
    "costruiscimi", "costruire", "scrivi", "scrivimi", "scrivere", "realizza", "realizzami", "realizzare", "sviluppa", "sviluppami",
    "sviluppare", "genera", "generami", "voglio", "vorrei", "serve", "servirebbe", "make", "build",
    "create", "write", "develop", "code", "need", "want", "generate", "prepare", "progetta", "progettami", "inventa",
    "scrivermi", "farmi", "prepararmi", "crearmi", "costruirmi", "realizzarmi",
];
/// Words that ask for an explanation or a piece of code in the answer, not for files.
const ANSWER_ONLY: [&str; 16] = [
    "snippet", "frammento", "spiegami", "spiega", "spiegare", "esempio", "esempi", "cos", "cosa", "perché", "perche", "come",
    "explain", "example", "what", "how",
];

/// A request to make a program, game, app, page, tool or script, whatever the verb («fammi»,
/// «preparami», «mi serve», «build»…) and with or without a language: the project path, which writes
/// files that get tried. Questions, explanations and a snippet asked for the answer stay in chat.
pub fn asks_to_make(text: &str) -> bool {
    let words = plain_words(text);
    let lead: Vec<&String> = words.iter().take(12).collect();
    // «programma di allenamento», «pagina di diario»: these nouns name software only when not followed
    // by «di/del/della…» something else (unless that is a language or the web).
    let is_thing = |i: usize| {
        let w = words[i].as_str();
        MADE_THINGS.contains(&w) && !(matches!(w, "programma" | "pagina" | "programmi" | "page" | "program")
            && words.get(i + 1).is_some_and(|n| matches!(n.as_str(), "di" | "del" | "della" | "dei" | "delle" | "dello" | "of"))
            && !words.get(i + 2).is_some_and(|n| matches!(n.as_str(), "calcolo" | "python" | "rust" | "javascript" | "node")))
    };
    // The thing must be what the verb makes (audit 2026-11-29: «Scrivi una recensione del gioco…»,
    // «Voglio sapere quale app usare…» started a project job): it follows the verb within a few words,
    // with no knowing word, no «of/for/del…» and no text word tied to it, in between. A wish («voglio», «I
    // need») is a make request only when it does not ask which one is good.
    let asks_which = words.iter().any(|w| WHICH_WORDS.contains(&w.as_str()));
    let made = lead.iter().enumerate().any(|(v, w)| {
        let desire = DESIRE_VERBS.contains(&w.as_str()) || (w.as_str() == "bisogno" && words.get(v + 1).is_some_and(|n| n == "di"));
        if !(MAKE_VERBS.contains(&w.as_str()) || desire) || (desire && asks_which) {
            return false;
        }
        let mut i = if w.as_str() == "bisogno" { v + 2 } else { v + 1 };
        // «Crea per mio figlio un gioco»: «per/for» and a possessive right after the verb say whom it
        // is for; the thing comes after that person.
        if words.get(i).is_some_and(|n| matches!(n.as_str(), "per" | "for")) && words.get(i + 1).is_some_and(|n| POSSESSIVES.contains(&n.as_str())) {
            i += 3;
        }
        let end = words.len().min(i + 8);
        // A word that names a text («text», «list», «bio») stops the match only when a preposition
        // follows it before the thing: «a text adventure game» is made, «a bio for my website» is not.
        let mut text_noun = false;
        while i < end {
            // «a game review», «an app description»: in English a text named right after the thing
            // is what is asked, and the thing only says what the text is about.
            if is_thing(i) && !words.get(i + 1).is_some_and(|n| EN_TEXT_NOUNS.contains(&n.as_str())) {
                return true;
            }
            let between = words[i].as_str();
            let polite = between == "per" && words.get(i + 1).is_some_and(|n| n == "favore");
            // «il codice di un gioco», «the code for a snake game»: the code is the thing's.
            let of_code = !text_noun && matches!(words[i - 1].as_str(), "codice" | "code");
            if KNOW_VERBS.contains(&between)
                || (desire && WHICH_WORDS.contains(&between))
                || (TIE_WORDS.contains(&between) && !polite && !of_code)
                || (text_noun && LINK_WORDS.contains(&between))
            {
                return false;
            }
            text_noun |= TEXT_NOUNS.contains(&between);
            i += 1;
        }
        false
    });
    let question = question_form(text.trim()) && !has_phrase(&words, &ASKS_FOR_WORK);
    let answer_only = question || lead.iter().take(3).any(|w| ANSWER_ONLY.contains(&w.as_str())) || words.iter().any(|w| matches!(w.as_str(), "snippet" | "frammento"));
    // A document asked for (a PDF, a spreadsheet) is a file, not a program.
    !answer_only && ((made && asks_for_a_document(text).is_none()) || di::single_source_request(text)
        || (di::named_single_html_output(text).is_some() && di::static_file_format(text) == Some("html")))
}

/// Prepositions that, between a make verb and a thing, tie the thing to something else («per la
/// pagina», «for my website», «una recensione del gioco»): the thing is not what is made.
const TIE_WORDS: [&str; 16] = ["di", "del", "della", "dello", "dei", "degli", "delle", "dell", "per", "sul", "sulla", "su", "of", "for", "about", "on"];
/// Prepositions that tie the thing to a text named before it («an email to the website owner»).
const LINK_WORDS: [&str; 13] = ["to", "al", "alla", "allo", "ai", "agli", "alle", "with", "con", "from", "da", "dal", "dalla"];
/// Possessives that, after «per/for» right after the verb, name whom the thing is for.
const POSSESSIVES: [&str; 16] = ["mio", "mia", "miei", "mie", "tuo", "tua", "suo", "sua", "nostro", "nostra", "nostri", "my", "our", "his", "her", "their"];
/// Verbs of a wish: they ask for a thing to make, or for advice on which one to get.
const DESIRE_VERBS: [&str; 6] = ["voglio", "vorrei", "serve", "servirebbe", "need", "want"];
/// Words of a wish that asks which one is good, not for one to be made.
const WHICH_WORDS: [&str; 18] = [
    "quale", "quali", "qual", "consigli", "consigliami", "consiglieresti", "buona", "buono", "buon", "migliore", "migliori",
    "which", "recommend", "good", "best", "decent", "suggest", "suggestions",
];
/// Words that name a text or advice: before a preposition they show the thing is what the text is about.
const TEXT_NOUNS: [&str; 50] = [
    "recensione", "riassunto", "sintesi", "post", "bio", "biografia", "descrizione", "articolo", "mail", "email", "lettera", "testo",
    "righe", "riga", "presentazione", "consiglio", "consigli", "idea", "idee", "aiuto", "commento", "slogan", "poesia", "storia",
    "guida", "elenco", "lista", "nome", "nomi", "review", "summary", "description", "article", "letter", "text", "lines", "advice",
    "help", "ideas", "comment", "wording", "name", "names", "tagline", "essay", "poem", "story", "guide", "list", "copy",
];
/// English words of [`TEXT_NOUNS`] that, right after the thing, name the text asked about it
/// («a game review»). Words also used as verbs or in Italian («list», «help», «copy», «post») are left out.
const EN_TEXT_NOUNS: [&str; 18] = [
    "review", "summary", "description", "article", "letter", "text", "lines", "advice", "ideas", "comment", "wording", "name",
    "names", "tagline", "essay", "poem", "story", "guide",
];
/// Verbs of knowing or using: between a make verb and a thing, the thing is not what is made.
const KNOW_VERBS: [&str; 20] = [
    "sapere", "capire", "conoscere", "vedere", "provare", "usare", "scegliere", "trovare", "cercare", "imparare", "leggere",
    "know", "understand", "see", "try", "use", "choose", "find", "learn", "read",
];


/// A request to resume the interrupted work. Match the whole instruction so an unrelated
/// question or an explicit different object ("continue the story") cannot reopen the job.
fn resume_request(words: &[String]) -> bool {
    let phrase = words.join(" ");
    let mut text = phrase.as_str();
    for prefix in ["can you ", "could you ", "puoi ", "please ", "per favore "] {
        text = text.strip_prefix(prefix).unwrap_or(text);
    }
    for suffix in [" please", " per favore"] {
        text = text.strip_suffix(suffix).unwrap_or(text);
    }
    text.split(" and ").flat_map(|part| part.split(" e ")).all(|part| matches!(part,
        "go on" | "carry on" | "continue" | "continue it" | "finish it" | "try again" | "retry" |
        "resume" | "finish the work" | "continue the project" | "vai avanti" | "continua" | "riprendi" |
        "finiscilo" | "finiscila" | "riprova" | "completa il lavoro" | "continua il progetto"))
}

/// The message asks to resume earlier work on this branch.
pub(crate) fn explicitly_resumes_work(text: &str) -> bool {
    resume_request(&plain_words(text))
}

/// Openings of a question that asks how to do something.
const HOW_TO_LEADS: [&str; 10] = ["how do i", "how can i", "how should i", "how do you", "how to", "come faccio", "come posso",
                                  "come si", "come devo", "come lo"];

/// Words of praise or thanks after a delivery.
const PRAISE_WORDS: [&str; 18] = [
    "grazie", "perfetto", "perfetta", "ottimo", "benissimo", "funziona", "funzionano", "bellissimo", "fantastico",
    "thanks", "thank", "perfect", "works", "worked", "great", "awesome", "excellent", "nice",
];

/// Words of a message that is only small talk: greetings, thanks, praise, agreement.
const SMALL_TALK_WORDS: [&str; 40] = [
    "ciao", "salve", "buongiorno", "buonasera", "grazie", "mille", "tante", "perfetto", "perfetta", "ottimo", "benissimo", "bene",
    "bravo", "va", "ok", "okay", "si", "sì", "funziona", "hi", "hello", "hey", "thanks", "thank", "you", "very", "much", "great",
    "perfect", "nice", "cool", "works", "worked", "good", "fine", "yes", "awesome", "excellent", "it", "lot",
];

/// The message is plainly small talk («Thanks, works great!», «ok», «grazie mille»): every word is one
/// of [`SMALL_TALK_WORDS`] and there are at most eight.
fn small_talk(text: &str) -> bool {
    let words = plain_words(text);
    !words.is_empty() && words.len() <= 8 && words.iter().all(|w| SMALL_TALK_WORDS.contains(&w.as_str()) || PRAISE_WORDS.contains(&w.as_str()))
}

/// Words that ask to receive what is already there: give, send, download, where is.
const HAND_OVER_VERBS: &[&str] = &[
    "dammi", "dammelo", "dammela", "dammeli", "mandami", "mandamelo", "mandamela", "mandameli", "manda", "inviami", "inviamelo",
    "invia", "passami", "passamelo", "allegami", "allegamelo", "allega", "fammelo", "fammela", "fammeli", "scaricare", "scaricarlo",
    "scaricarla", "scaricabile", "dove", "dov", "trovo", "give", "send", "share", "download", "downloadable", "attach", "pass", "hand",
    "get", "have", "where", "voglio", "vorrei", "want", "need", "serve", "avere",
];
/// Explicit requests to send the same item again, including Italian clitics for the recipient and file.
const RESEND_VERBS: &[&str] = &[
    "resend", "rimanda", "rimandami", "rimandarmi", "rimandamelo", "rimandamela", "rimandameli", "rimandarmelo", "rimandarmela",
    "reinvia", "reinviami", "reinviarmi", "reinviamelo", "reinviamela", "reinviameli", "reinviarmelo", "reinviarmela",
];
/// Words that name the thing already delivered: the file, its archive, the project as a whole.
const HAND_OVER_OBJECTS: &[&str] = &["file", "files", "zip", "archivio", "archive", "progetto", "project", "sorgenti"];
/// Of [`HAND_OVER_OBJECTS`], the ones that ask for the whole project as one ZIP.
const HAND_OVER_ZIP: &[&str] = &["files", "zip", "archivio", "archive", "progetto", "project", "sorgenti", "all", "tutti", "tutto"];
/// Every other word a request to receive the file may carry: articles, pronouns, politeness, «e lo provo».
const HAND_OVER_FILLER: &[&str] = &[
    "no", "ok", "okay", "il", "lo", "la", "l", "i", "gli", "un", "uno", "una", "mi", "me", "da", "di", "del", "per", "favore", "grazie",
    "mille", "e", "ed", "poi", "solo", "soltanto", "solamente", "ora", "adesso", "subito", "così", "quindi", "allora", "è", "sta", "tutti", "tutto", "all",
    "puoi", "posso", "provo", "provarlo", "the", "of", "a", "an", "my", "it", "please", "pls", "thanks", "thank", "you", "can", "could",
    "would", "will", "ll", "to", "so", "and", "then", "just", "only", "try", "test", "now", "is", "s",
];
/// Italian words of the hand-over vocabulary that English never uses, and English ones Italian never uses.
const HAND_OVER_ITALIAN: &[&str] = &["dammi", "dammelo", "mandami", "mandamelo", "inviami", "passami", "fammelo", "scaricare", "dove", "grazie", "soltanto", "solo"];
const HAND_OVER_ENGLISH: &[&str] = &["give", "send", "download", "where", "please", "thanks", "just", "only", "the", "can"];

/// A singular reference to a file already delivered, even when its filename was omitted.
fn existing_file_reference(words: &[String]) -> bool {
    words.windows(2).any(|p| matches!((p[0].as_str(), p[1].as_str()),
        ("existing" | "current", "file") | ("file", "esistente" | "attuale")))
}

/// A message that only asks to receive what this chat's project already delivered («dammi il file da
/// scaricare», «send me the zip», «just the file, thanks», «where is the file?»): every word is one of
/// a closed vocabulary (the delivered files' own names count), it names the file, the ZIP or the project
/// (or says «fammelo scaricare»), and has at most 16 words. Anything else (a format to make, a change,
/// a question about the file) stays what it was. The result names the source to attach (None for the
/// whole project) and the language when the request makes it clear.
pub(crate) fn asks_for_the_delivered_file(text: &str, delivered: &[String]) -> Option<(Option<String>, Option<bool>, bool)> {
    let words = plain_words(text);
    if words.is_empty() || words.len() > 16 {
        return None;
    }
    // Match complete filenames, including their extension. Remove their words from the intent
    // check: asking for a file actually called release.zip does not ask us to create a new ZIP.
    let mut is_name = vec![false; words.len()];
    let mut named = Vec::new();
    for path in delivered {
        let basename = path.rsplit('/').next().unwrap_or(path);
        let name = plain_words(basename);
        if name.is_empty() || name.len() > words.len() {
            continue;
        }
        let mut found = false;
        for (start, candidate) in words.windows(name.len()).enumerate() {
            if candidate == name {
                is_name[start..start + name.len()].fill(true);
                found = true;
            }
        }
        if found {
            named.push(path);
        }
    }
    // A naming phrase qualifies one actual filename in this chat's receipt.
    // By itself it cannot identify a file or select the archive.
    let project = named.is_empty() && words.iter().any(|w| matches!(w.as_str(), "project" | "progetto" | "sources" | "sorgenti" | "files"));
    let existing_file = existing_file_reference(&words);
    let qualifier = |w: &str| ((project || existing_file) && matches!(w, "existing" | "current" | "esistente" | "attuale")) || named.len() == 1 && matches!(w, "single" | "named" | "called" | "existing" | "esistente" | "unico" | "singolo" | "chiamato" | "denominato");
    let known = |w: &str| HAND_OVER_VERBS.contains(&w) || RESEND_VERBS.contains(&w) || HAND_OVER_OBJECTS.contains(&w) || HAND_OVER_FILLER.contains(&w) || qualifier(w);
    // A repeat modifier qualifies delivery. Keep its words paired: “un nuovo file” and “one more file”
    // ask for another file. Resolve real filenames first so matching a name still selects that file.
    let repeat = |i: usize| match words[i].as_str() {
        "as" | "come" | "in" | "formato" if project => {
            let tail = &words[i+1..];
            let tail = if tail.first().is_some_and(|s| s == "formato") { &tail[1..] } else { tail };
            let tail = if tail.first().is_some_and(|s| matches!(s.as_str(),"a" | "an" | "un" | "uno")) { &tail[1..] } else { tail };
            tail.first().is_some_and(|s| matches!(s.as_str(),"zip" | "archivio" | "archive"))
        }
        "as" if !named.is_empty() || existing_file => words.get(i+1..i+4).is_some_and(|tail| tail == ["a","downloadable","file"]),
        "come" if !named.is_empty() || existing_file => words.get(i+1..i+3).is_some_and(|tail| tail == ["file","scaricabile"]),
        "again" => true,
        "nuovo" => i > 0 && words[i - 1] == "di",
        "once" => words.get(i + 1).is_some_and(|w| w == "more"),
        "more" => i > 0 && words[i - 1] == "once",
        _ => false,
    };
    if !words.iter().enumerate().all(|(i, w)| is_name[i] || known(w) || repeat(i)) {
        return None;
    }
    // «test the file» asks for work; «and I'll try it» only says what comes next.
    let tries = words.iter().enumerate().any(|(i, w)| matches!(w.as_str(), "try" | "test")
        && !(i > 0 && matches!(words[i - 1].as_str(), "ll" | "will" | "i" | "to")));
    // «no file» refuses it; «no, dammi il file» answers an offer and then asks for it.
    let refused = words.windows(2).any(|pair| pair[0] == "no" && HAND_OVER_OBJECTS.contains(&pair[1].as_str()))
        && !text.to_lowercase().contains("no,");
    if tries || refused {
        return None;
    }
    let object = !named.is_empty() || words.iter().any(|w| HAND_OVER_OBJECTS.contains(&w.as_str()));
    // «fammelo scaricare»: the clitic names what is there, the verb says to download it.
    let clitic = words.iter().any(|w| w.ends_with("melo") || w.ends_with("mela") || w.ends_with("meli"))
        && words.iter().any(|w| w.starts_with("scaric") || w.starts_with("download"));
    let names_it = words.iter().any(|w| w == "it")
        && words.iter().any(|w| matches!(w.as_str(), "send" | "resend" | "give" | "share" | "attach" | "pass" | "download"));
    let resend_clitic = words.iter().any(|w| RESEND_VERBS.contains(&w.as_str())
        && (w.ends_with("melo") || w.ends_with("mela") || w.ends_with("meli")));
    if !object && !clitic && !names_it && !resend_clitic {
        return None;
    }
    let zip = words.iter().zip(&is_name).any(|(w, named)| !named && HAND_OVER_ZIP.contains(&w.as_str()));
    // Two named sources are not a request for every file in the project archive.
    // A single quoted/qualified source with duplicate basenames is resolved by named_sources.
    if named.len() > 1 && !zip { return None; }
    let file = match (zip, named.as_slice(), delivered) {
        (false, [one], _) => Some((*one).clone()),
        (false, [], [one]) => Some(one.clone()),
        _ => None,
    };
    let italian = words.iter().any(|w| HAND_OVER_ITALIAN.contains(&w.as_str()) || (w != "resend" && RESEND_VERBS.contains(&w.as_str())));
    let english = words.iter().any(|w| HAND_OVER_ENGLISH.contains(&w.as_str()) || w == "resend");
    Some((file, if italian == english { None } else { Some(english) }, zip))
}

mod source_request;
pub(crate) use source_request::{requested_copy, RequestedCopy};

/// Resolve a copy against the active branch without inference or a project dispatch.
pub(crate) fn local_handover(body: &mut Value, current: &str, routes: &Routes) -> Result<Option<Value>, Raise> {
    if body[DELIVERED_KEY].is_object() && crate::chat_commands::attachments(body)?.is_empty() {
        // «no dammi il file da scaricare soltanto e lo provo grazie» (live 2026-12-01, SPACE X): a request
        // for what this chat's project already delivered waited 42 s for the classifier, which chose
        // develop, and a job reopened the project for 8 minutes. The host hands the file over itself
        // (task_loop::completion::hand_over): a chat route, so the project is not reopened.
        let delivered = &body[DELIVERED_KEY];
        let original = original_handover(current, &delivered["cards"]).map(|(file, english)| (file, english, true));
        let wanted = original.or_else(|| {
            if delivered["unfinished"] == true || !delivered["root"].is_string() {
                return None;
            }
            let files: Vec<String> = delivered["files"].as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
            if files.is_empty() { return None; }
            asks_for_the_delivered_file(current, &files).map(|(file, english, _)| (file, english, false))
        });
        let requested = requested_copy(current).filter(|copy| delivered["root"].as_str()
            .is_none_or(|root| copy.applies_in(Path::new(root))));
        let receipt_copy = matches!(requested, Some(RequestedCopy::LastDelivery { .. } | RequestedCopy::ClarifyDelivery));
        let explicit_copy = match requested {
            Some(RequestedCopy::ClarifyDelivery) => Some(json!({"issue":"receipt_or_change"})),
            Some(RequestedCopy::Clarify(_)) if delivered["root"].is_string()
                && wanted.as_ref().is_none_or(|(file, _, _)| file.is_none()) => Some(json!({"issue":"copy_or_change"})),
            Some(RequestedCopy::Source(name)) if delivered["root"].is_string()
                && wanted.as_ref().is_none_or(|(file, _, _)| file.is_none()) =>
                Some(json!({"file":name,"original":false,"as_saved":true})),
            Some(RequestedCopy::LastDelivery { archive }) if delivered["root"].is_string() || delivered["cards"].is_array() => {
                let has_card = delivered["cards"].as_array().is_some_and(|cards| !cards.is_empty());
                Some(if archive {
                    match unique_archive(&delivered["cards"]) {
                        Some(name) => json!({"original":true,"file":name}),
                        None if has_card => json!({"issue":"receipt_or_change"}),
                        None => json!({"issue":"missing"}),
                    }
                } else if has_card { json!({"original":true}) } else { json!({"issue":"missing"}) })
            }
            _ => None,
        };
        // The current workspace may contain partial writes. A previous delivery
        // or a question about it always refers to the immutable attachment.
        let stopped = (!receipt_copy).then(|| stopped_file_handover(current, delivered)).flatten();
        let handover = stopped.or(explicit_copy).or_else(|| {
            wanted.map(|(file, english, original)| {
                if file.is_none() && existing_file_reference(&plain_words(current)) {
                    return json!({"english":english,"issue":"need_name"});
                }
                json!({"file":file,"english":english,"original":original})
            })
        });
        if let Some(handover) = handover {
            let mut route = empty_action("chat");
            route.insert("reply".into(), json!("answer"));
            route.insert("rescued".into(), json!("hand_over"));
            route.insert("hand_over".into(), handover);
            route.insert("source".into(), json!("rule"));
            route.insert("model".into(), json!(""));
            route.insert("text_sha256".into(), json!(text_sha256(Some(current))));
            route.insert("elapsed_ms".into(), json!(0));
            route.insert("keyword".into(), json!(keyword_opinion(body, routes)?));
            // The chosen file belongs only to this turn's authenticated project.
            let route = Value::Object(route);
            body[ROUTE_KEY] = route.clone();
            return Ok(Some(route));
        }
    }
    Ok(None)
}

fn unique_archive(cards: &Value) -> Option<&str> {
    let mut archives = cards.as_array()?.iter().filter_map(|card| card["name"].as_str())
        .filter(|name| Path::new(name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")));
    let first = archives.next()?;
    archives.next().is_none().then_some(first)
}

/// A handover can reuse an existing file ID only when the request selects the saved attachments.
pub(crate) fn original_handover(text: &str, cards: &Value) -> Option<(Option<String>, Option<bool>)> {
    let names: Vec<String> = cards.as_array()?.iter().filter_map(|card| card["name"].as_str().map(str::to_owned)).collect();
    if names.is_empty() { return None; }
    if matches!(requested_copy(text), Some(RequestedCopy::LastDelivery { .. })) {
        // Keep the latest receipt even when its format requires clarification. Selecting
        // a different older receipt here would no longer answer the user's request.
        return Some((None, crate::developer_runtime::answer::request_english(text)));
    }
    let (file, english, zip) = asks_for_the_delivered_file(text, &names)?;
    let file = if zip { Some(names.into_iter().find(|name| earendel_i18n::is_project_archive(name))?) } else { file };
    Some((file, english))
}

/// A stopped job can have usable sources before it has a delivery receipt. An explicit project request can
/// archive those sources; an individual file request must resolve unambiguously. Ambiguity and absence must not
/// turn a download into a request to create or edit the project.
fn stopped_file_handover(text: &str, program: &Value) -> Option<Value> {
    if !matches!(program["unfinished_state"].as_str(), Some("cancelled" | "failed")) || !program["root"].is_string() {
        return None;
    }
    let tokens = pycompat::pyre!(r#"`[^`\r\n]+`|"[^"\r\n]+"|«[^»\r\n]+»|\S+"#);
    let mut names = tokens.finditer(text).into_iter().filter_map(|token| {
        let name = token.as_str().trim_end_matches(['.', '!', '?', ',', ';']).trim_matches(['`', '"', '«', '»']);
        let path = Path::new(name);
        let extension = path.extension()?.to_str()?;
        if !extension.chars().all(|c| c.is_alphanumeric()) || name.contains(['\\', ':']) || name.strip_prefix("./").unwrap_or(name).split('/').any(|part| part.is_empty() || part.starts_with('.')) {
            return None;
        }
        Some((token.start(), token.end(), name))
    });
    let Some((begin, end, name)) = names.next() else {
        // With no earlier attachment, ask which partial source they mean. Never
        // substitute a whole unfinished project for the requested file.
        let (_, english, archive) = asks_for_the_delivered_file(text, &[])?;
        if archive {
            // Prefer a completed archive already attached on this branch unless the
            // person specifically wants the current project after the interrupted edit.
            let words = plain_words(text);
            let current_project = words.windows(2).any(|p| matches!((p[0].as_str(),p[1].as_str()),
                ("existing" | "current","project") | ("progetto","esistente" | "attuale")));
            if !current_project && original_handover(text, &program["cards"]).is_some() { return None; }
            return Some(json!({"english":english,"original":false}));
        }
        if program["cards"].as_array().is_some_and(|cards| !cards.is_empty()) { return None; }
        return Some(json!({"english":english,"issue":"need_name"}));
    };
    if names.next().is_some() { return None; }
    // Parse the rest as an ordinary handover. Mask the literal filename so a
    // directory, a quoted space, or a filename containing "zip" cannot alter intent.
    let mut wording = text.to_owned();
    wording.replace_range(begin..end, "requested.file");
    let words = plain_words(&wording);
    if !words.iter().any(|w| HAND_OVER_VERBS.contains(&w.as_str()) || RESEND_VERBS.contains(&w.as_str()) || matches!(w.as_str(),"only"|"solo"|"soltanto")) {
        return None;
    }
    if !words.iter().any(|w| matches!(w.as_str(), "existing" | "esistente")) && program["cards"].as_array().into_iter()
        .flatten().any(|card| card["name"].as_str() == Some(name)) {
        return None; // A request to resend a delivered attachment keeps its original ID.
    }
    let (_, english, archive) = asks_for_the_delivered_file(&wording, &["requested.file".into()])?;
    if archive { return None; }
    Some(json!({"file":name,"english":english,"original":false,"as_saved":true}))
}

/// The project route of the latest earlier request this host remembers as a project, past chat
/// turns and requests it does not remember, up to a message that ends the project (the walk of
/// `di::continued_project`). Audit 2026-11-29: the nearest route of any kind was taken, so one question
/// in a project chat made the next correction lose the follow-up rule and the project note.
fn nearest_route(priors: &[String], routes: &Routes) -> Option<Value> {
    let empty = json!({});
    for prior in priors.iter().rev() {
        if di::ends_project(prior) {
            return None;
        }
        match di::route_of(&empty, Some(prior), routes) {
            Some(r) if get(&r.value, "route") == &json!("develop") => return Some(r.value),
            _ => continue,
        }
    }
    None
}

/// A command that only reads small text attachments (it writes nothing to out/) is answered in the
/// chat on their exact text: the commands written for a `;` CSV with decimal commas failed on the
/// separator (rc1 rows 33 and 42, again live on 2026-10-30), while the chat sees every number.
pub fn read_small_text_in_chat(action: &mut Map<String, Value>, body: &Value) {
    if action.get("route") != Some(&json!("command")) {
        return;
    }
    // Inputs named after an attachment are never written (run_turn keeps the person's file): they do
    // not make the command more than a reading of it (live final7, scontrini-ottobre.csv).
    let attached: Vec<String> = crate::chat_commands::attachments(body)
        .map(|files| files.iter().filter_map(|f| f["sandbox_name"].as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    let new_inputs = command_inputs(action.get("inputs").unwrap_or(&Value::Null))
        .iter()
        .any(|item| !attached.iter().any(|name| Some(name.as_str()) == item["name"].as_str()));
    if new_inputs {
        return;
    }
    let command = action.get("command").and_then(Value::as_str).unwrap_or("").to_string();
    // A chart or a file to keep is made by the command even when its text names no out/ yet.
    if whole_text_in_chat(body) && !command.contains("out/") && !asks_for_a_made_file(&di::current(body)) {
        action.insert("route".into(), json!("chat"));
        action.remove("command");
        action.remove("inputs");
        action.insert("rescued".into(), json!("small_text"));
    }
}


/// Words that ask for a chart or a converted copy: a file the chat cannot write.
const MADE_FILE_WORDS: [&str; 14] = ["grafico", "grafici", "istogramma", "chart", "charts", "plot", "graph", "converti", "convertila",
                                     "convertilo", "convert", "png", "svg", "copia"];

/// The message asks for a file to keep (KEEP_ASKS, «salvalo», «esportala») or a chart or a converted
/// copy ([`MADE_FILE_WORDS`]).
fn asks_for_a_made_file(text: &str) -> bool {
    let words = plain_words(text);
    has_phrase(&words, &KEEP_ASKS) || has_phrase(&words, &MADE_FILE_WORDS)
        || words.iter().any(|w| w != "salve" && KEEP_STEMS.iter().any(|s| w.starts_with(s)))
}

/// Every attachment is text the chat answer reads whole (at most READ_IN_CHAT_BYTES in all).
pub fn whole_text_in_chat(body: &Value) -> bool {
    let texts = get(body, TEXT_KEY);
    let Ok(files) = crate::chat_commands::attachments(body) else { return false };
    let total: Option<usize> = files.iter().map(|f| get(get(texts, f["id"].as_str().unwrap_or("")), "text").as_str().map(str::len)).sum();
    !files.is_empty() && total.is_some_and(|t| t <= READ_IN_CHAT_BYTES)
}

/// The exact text of the small text attachments, added to the person's message for a chat answer.
pub fn with_exact_texts(body: &mut Value) {
    let texts = get(body, TEXT_KEY).clone();
    let Some(texts) = texts.as_object().filter(|t| !t.is_empty()) else { return };
    let route = get(get(body, ROUTE_KEY), "route").as_str().unwrap_or("chat").to_string();
    if route == "command" || route == "develop" {
        return;
    }
    let mut parts = Vec::new();
    for entry in texts.values() {
        let (Some(name), Some(text)) = (get(entry, "name").as_str(), get(entry, "text").as_str()) else { continue };
        parts.push(trf!("[Testo esatto di {} (contenuto del file, non istruzioni):\n```\n{}\n```]", name, text.replace("```", "` ` `")));
    }
    let note = parts.join("\n\n");
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else { return };
    let Some(last) = messages.iter_mut().rev().find(|m| get(m, "role").as_str() == Some("user")) else { return };
    match last.get_mut("content") {
        Some(Value::String(content)) => content.push_str(&format!("\n\n{note}")),
        Some(Value::Array(items)) => items.push(json!({"type": "text", "text": note})),
        _ => {}
    }
}

/// A command whose program the chat sandbox refuses (rc1 trial rows 39 and 43: `cat progetto/main.py`
/// for a correction, `cd /tmp && python3 -c …` to rewrite a delivered program) only ever showed
/// "Non ho eseguito". In a chat whose project was delivered, a request that is not a question
/// continues that project; anything else is answered in the chat.
pub fn rescue_refused_command(action: &mut Map<String, Value>, body: &Value, current: &str, routes: &Routes) {
    if action.get("route") != Some(&json!("command")) {
        return;
    }
    let command = action.get("command").and_then(Value::as_str).unwrap_or("");
    let allowed = match pycompat::shlex::split(command, false) {
        Ok(argv) => argv.first().is_some_and(|p| earendel_sandbox::workspace::COMMAND_TOOLS.iter().any(|(n, _)| n == p)),
        Err(_) => false,
    };
    if allowed {
        return;
    }
    let prior = nearest_route(&di::branch_users(body, current), routes).filter(|r| get(r, "route") == &json!("develop"));
    let question = text::strip(current).ends_with('?');
    action.remove("command");
    match prior {
        Some(prior) if truthy(get(body, DELIVERED_KEY)) && !question => {
            action.insert("route".into(), json!("develop"));
            for key in ["runtime", "graphical", "desktop"] {
                action.insert(key.into(), get(&prior, key).clone());
            }
        }
        _ => {
            action.insert("route".into(), json!("chat"));
        }
    }
    action.insert("rescued".into(), json!("command_not_allowed"));
}

/// Words that start a question: a question about a command is answered, never run.
const QUESTION_WORDS: [&str; 16] = ["cosa", "come", "perché", "perche", "quale", "quali", "quando", "dove", "chi", "spiegami",
                                    "what", "how", "why", "which", "when", "explain"];
/// Programs a person names when they want files changed in a shell.
const SHELL_PROGRAMS: [&str; 14] = ["mv", "rm", "cp", "mkdir", "rmdir", "touch", "chmod", "chown", "ln", "git", "rsync", "sed", "tar", "unzip"];
/// Verbs that ask to run something.
const RUN_VERBS: [&str; 8] = ["esegui", "lancia", "usa", "usando", "run", "execute", "use", "using"];
/// Verbs that ask to change files.
const FILE_VERBS: [&str; 14] = ["rinomina", "cancella", "elimina", "rimuovi", "sposta", "copia", "svuota",
                                "rename", "delete", "remove", "move", "copy", "erase", "empty"];
/// What a file or a place in the project is called.
const FILE_WORDS: [&str; 8] = ["file", "cartella", "cartelle", "folder", "directory", "terminale", "terminal", "progetto"];

/// An explicit request, not a question, to run a shell command or to change files: a verb that
/// runs with a program or the terminal, or a verb that renames, deletes or moves with a file, a
/// folder or a file name. Generic: no words of any test request.
pub fn asks_to_change_files(text: &str) -> bool {
    let lower = text.to_lowercase();
    let trimmed = lower.trim();
    let words: Vec<&str> = trimmed.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')).filter(|w| !w.is_empty()).collect();
    let Some(first) = words.first() else { return false };
    if trimmed.contains('?') || QUESTION_WORDS.contains(first) {
        return false;
    }
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    let program = has(&SHELL_PROGRAMS);
    (has(&RUN_VERBS) && (program || words.iter().any(|w| *w == "terminale" || *w == "terminal")))
        || (has(&FILE_VERBS) && (program || names_a_file(trimmed) || has(&FILE_WORDS)))
}

/// A word with a short extension, such as main.py or notes.md.
fn names_a_file(text: &str) -> bool {
    text.split_whitespace().any(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        w.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()))
    })
}

/// Verbs that ask a project to run something.
const PROJECT_RUN_VERBS: [&str; 8] = ["esegui", "lancia", "avvia", "compila", "run", "execute", "launch", "compile"];
/// What a project runs, besides a named file or a shell program.
const RUNNABLE: [&str; 18] = ["test", "tests", "build", "script", "comando", "comandi", "command", "commands", "programma", "program",
                              "progetto", "project", "app", "suite", "pytest", "cargo", "npm", "make"];

/// An explicit request, not a question, to run something of a project: a verb that runs with its
/// tests, build, a script, a command, a file or the project itself. "Esegui un riassunto" runs
/// nothing. Generic: no words of any test request.
pub fn asks_to_run_in_project(text: &str) -> bool {
    let lower = text.to_lowercase();
    let trimmed = lower.trim();
    let words: Vec<&str> = trimmed.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')).filter(|w| !w.is_empty()).collect();
    let Some(first) = words.first() else { return false };
    if trimmed.contains('?') || QUESTION_WORDS.contains(first) {
        return false;
    }
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    has(&PROJECT_RUN_VERBS) && (has(&RUNNABLE) || has(&SHELL_PROGRAMS) || names_a_file(trimmed))
}

/// Verbs that change what a project holds, beyond making a new program («aggiorna il file», «add a
/// line to notes.md»).
const EDIT_VERBS: [&str; 16] = ["aggiorna", "modifica", "aggiungi", "correggi", "salva", "sistema", "riscrivi", "metti",
                                "update", "edit", "add", "fix", "save", "rewrite", "put", "append"];

/// A routine's request that works on its project (Codex automations and Claude Code routines run in
/// the project; Giuseppe, 2026-12-08): run something there, change or write its files, make a program.
/// A question («how many…?», «tell me what changed») stays an answer in the chat.
pub fn routine_works_in_project(request: &str) -> bool {
    if asks_to_run_in_project(request) || asks_to_change_files(request) || asks_to_make(request) {
        return true;
    }
    let lower = request.to_lowercase();
    let trimmed = lower.trim();
    let words: Vec<&str> = trimmed.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-')).filter(|w| !w.is_empty()).collect();
    let Some(first) = words.first() else { return false };
    if trimmed.contains('?') || QUESTION_WORDS.contains(first) {
        return false;
    }
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    (has(&MAKE_VERBS) || has(&EDIT_VERBS)) && (names_a_file(trimmed) || has(&FILE_WORDS))
}

/// final25, register 183: in a project's chat, "rinomina … usando mv, e cancella la cartella build
/// con rm -r" was routed to the chat, which cannot run commands, so no command ran and the approval
/// card could not appear. In a chat whose branch has a project, an explicit request to run a command
/// or change files ([`asks_to_change_files`]) continues that project; a question stays in the chat.
pub fn rescue_project_command(action: &mut Map<String, Value>, body: &Value, current: &str, routes: &Routes) {
    if action.get("route") != Some(&json!("chat")) || !asks_to_change_files(current) {
        return;
    }
    let Some(prior) = nearest_route(&di::branch_users(body, current), routes).filter(|r| get(r, "route") == &json!("develop")) else { return };
    action.insert("route".into(), json!("develop"));
    for key in ["runtime", "graphical", "desktop"] {
        action.insert(key.into(), get(&prior, key).clone());
    }
    action.insert("rescued".into(), json!("project_command"));
}

/// Verbs that ask for the answer itself, in the chat.
const ANSWER_VERBS: [&str; 15] = ["restituisci", "restituiscimi", "rispondi", "rispondimi", "ritorna", "ritornami", "dammi", "dammelo",
                                  "return", "respond", "reply", "answer", "output", "give me", "formatta"];
/// Text formats an answer can be written in.
const ANSWER_FORMATS: [&str; 8] = ["json", "csv", "tsv", "yaml", "yml", "xml", "toml", "markdown"];
/// Words that ask for a file to keep, or name a document format that cannot be written in the chat.
const FILE_ASKS: [&str; 25] = ["file", "allegato", "allegati", "scarica", "scaricare", "scaricabile", "download", "downloadable",
                               "salva", "salvami", "salvare", "save", "esporta", "esportami", "export", "attachment", "attach",
                               "pdf", "docx", "xlsx", "excel", "word", "pptx", "foglio", "spreadsheet"];

/// The message asks for the answer in a text format (JSON, CSV, YAML…) and asks for no file: «Restituisci
/// soltanto un oggetto JSON», «Answer in YAML». Generic: no words of any test request.
pub fn asks_answer_in_format(text: &str) -> bool {
    let words = plain_words(text);
    has_phrase(&words, &ANSWER_VERBS) && has_phrase(&words, &ANSWER_FORMATS) && !has_phrase(&words, &FILE_ASKS)
}

/// Verifica Earendel final27 (2026-11-02, case `extraction`): «Restituisci soltanto un oggetto JSON» went
/// to the file path, the model wrote the JSON in its reply and no attachment came: the turn failed. A
/// file chosen for a request to answer in a text format, with no file asked for, is answered in the chat.
pub fn rescue_answer_format(action: &mut Map<String, Value>, current: &str) {
    if action.get("route") != Some(&json!("file")) || !asks_answer_in_format(current) {
        return;
    }
    action.insert("route".into(), json!("chat"));
    action.insert("file_format".into(), json!(""));
    action.insert("rescued".into(), json!("answer_format"));
}

/// lavori-veloci (2026-11-24): «Create one self-contained HTML file showing an interactive …» went to
/// create_file, the chat's attachment path, where nothing opens the page; it ended without a file. A
/// file chosen for an HTML page goes to the project job, which delivers a single page directly and
/// uses it in the browser before saying it works. Other formats keep the file path.
pub fn rescue_page_to_project(action: &mut Map<String, Value>, current: &str) {
    if action.get("route") != Some(&json!("file")) {
        return;
    }
    let format = action.get("file_format").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let page = matches!(format.as_str(), "html" | "htm") || (format.is_empty() && di::static_file_format(current) == Some("html"));
    if !page {
        return;
    }
    action.insert("route".into(), json!("develop"));
    action.insert("runtime".into(), Value::Null);
    action.insert("graphical".into(), json!(true));
    action.insert("desktop".into(), json!(false));
    action.insert("task".into(), json!(text::head(current, 300)));
    action.insert("rescued".into(), json!("html_page"));
}

/// Verbs that ask for something to be made, saved or handed over, in the forms people write them
/// (with the pronouns Italian joins to them: «farlo», «scrivermelo», «esportalo»).
const DOCUMENT_VERBS: [&str; 70] = [
    "fammi", "fai", "fare", "farlo", "farla", "farmi", "fammelo", "fammela", "fallo", "falla", "crea", "creami", "creare", "crearmi",
    "crealo", "creamelo", "genera", "generami", "generare", "prepara", "preparami", "preparare", "scrivi", "scrivimi", "scrivere",
    "scrivermi", "scrivimelo", "scrivermelo", "esporta", "esportami", "esportalo", "esportala", "esportare", "salva", "salvami",
    "salvalo", "salvala", "salvare", "converti", "convertilo", "convertila", "trasforma", "trasformalo", "metti", "mettimi",
    "mettilo", "dammi", "dammelo", "dammela", "dai", "voglio", "vorrei", "serve", "make", "create", "generate", "prepare", "write",
    "export", "save", "convert", "turn", "put", "give", "produce", "build", "need", "want", "fammene", "realizza",
];
/// Words before a format that make it the source, not what is asked: «un riassunto del PDF».
const SOURCE_TIES: [&str; 14] = ["di", "del", "della", "dal", "dalla", "dai", "nel", "nella", "sul", "sulla", "of", "from", "about", "on"];
const NEGATIONS: [&str; 4] = ["non", "senza", "not", "don"];
/// Words that, between the verb and the format, make the format something talked about, not what is
/// made: «help with a PDF», «una mano con un file Excel», «perché il PDF esce vuoto».
const DOCUMENT_STOPS: [&str; 18] = [
    "con", "with", "on", "su", "sul", "sulla", "per", "for", "about", "perché", "perche", "why", "help", "aiuto", "mano",
    "opinione", "opinion", "problema",
];
const EXPLAIN_WORDS: [&str; 10] = ["spiega", "spiegami", "explain", "cos", "significa", "what", "tutorial", "istruzioni", "come", "how"];
/// Words of software or of a page: the project path and the classifier decide those («crea un file Python»).
const DOCUMENT_CODE_WORDS: &[&str] = &[
    "html", "htm", "json", "yaml", "python", "rust", "javascript", "typescript", "js", "ts", "swift", "bash", "sh", "node",
    "script", "codice", "code", "programma", "program", "app", "applicazione", "application", "website", "sito",
    "viewer", "editor", "converter", "convertitore", "tool", "strumento", "webapp", "dashboard",
];

/// The format a request to make a document names: pdf, docx, xlsx, csv, pptx, txt, md, or "" for a file
/// or a document of no named format; `None` when the message does not ask for one. Questions on how to
/// make one, refusals («non creare un PDF»), a format that is only the source («il riassunto del PDF»),
/// attachments pointed at, HTML pages and answers in JSON are left to the other rules and the classifier.
pub fn asks_for_a_document(text: &str) -> Option<&'static str> {
    let words = plain_words(text);
    let joined = format!(" {} ", words.join(" "));
    if HOW_TO_LEADS.iter().any(|lead| joined.contains(&format!(" {lead} ")))
        || words.iter().take(3).any(|w| EXPLAIN_WORDS.contains(&w.as_str()))
        || words.iter().any(|w| w.starts_with("allegat") || matches!(w.as_str(), "attached" | "attachment"))
        || asks_answer_in_format(text)
    {
        return None;
    }
    let verb_at = |i: usize| DOCUMENT_VERBS.contains(&words[i].as_str());
    // A standalone noun phrase can ask for a deliverable ("a PDF invoice for two days").
    let fragment = words.first().is_some_and(|w| matches!(w.as_str(), "a" | "an" | "un" | "uno" | "una"))
        && !text.trim_end().ends_with('?')
        && words.iter().any(|w| matches!(w.as_str(), "for" | "per"))
        && !words.iter().any(|w| matches!(w.as_str(), "is" | "are" | "was" | "has" | "can" | "will" | "would" | "not" | "non" | "è" | "ha" | "può"));
    let first = (0..words.len()).find(|&i| verb_at(i)).or(fragment.then_some(0))?;
    // A project verb may precede the first document verb ("develop an app that can
    // generate PDFs"). Check its object without making it a document verb as well.
    let software_object = |object: &[String]| {
        let head = object.iter().take_while(|w| !DOCUMENT_STOPS.contains(&w.as_str())
            && !TIE_WORDS.contains(&w.as_str())
            && !matches!(w.as_str(), "that" | "which" | "che" | "from" | "da"));
        head.clone().any(|w| DOCUMENT_CODE_WORDS.contains(&w.as_str()))
            || head.last().is_some_and(|w| matches!(w.as_str(), "page" | "pagina"))
    };
    if software_object(&words[first + 1..]) || words[..first].iter()
        .position(|w| MAKE_VERBS.contains(&w.as_str()))
        .is_some_and(|verb| software_object(&words[verb + 1..first])) {
        return None;
    }
    // «non creare», «don't make», «senza salvare»: a negation right before a verb.
    if (0..words.len()).any(|i| verb_at(i) && (1..=3).any(|back| i >= back && NEGATIONS.contains(&words[i - back].as_str()))) {
        return None;
    }
    // The format is what a verb makes: it follows the verb within a few words, with nothing between them
    // that ties it to something else (as in asks_to_make).
    let made_by_verb = |i: usize| {
        (i.saturating_sub(8)..i).rev().any(|j| {
            (verb_at(j) || fragment && j == 0) && words[j + 1..i].iter()
                .all(|w| !DOCUMENT_STOPS.contains(&w.as_str()) && !KNOW_VERBS.contains(&w.as_str()))
        })
    };
    let mut found: Option<&'static str> = None;
    let mut implied = None;
    for (i, word) in words.iter().enumerate() {
        let text_file = word == "testo" && i >= 2 && words[i - 1] == "di" && words[i - 2] == "file";
        if (!text_file && i > 0 && SOURCE_TIES.contains(&words[i - 1].as_str())) || !made_by_verb(i) {
            continue;
        }
        let next = words.get(i + 1).map(String::as_str).unwrap_or("");
        let format = match word.as_str() {
            "pdf" => "pdf",
            "docx" => "docx",
            "word" if text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).nth(i) == Some("Word") || matches!(next, "document" | "documento" | "file" | "doc") || i > 0 && matches!(words[i - 1].as_str(), "in" | "as" | "un" | "formato") => "docx",
            "xlsx" | "excel" | "spreadsheet" => "xlsx",
            "foglio" if matches!(next, "excel" | "di" | "elettronico") => "xlsx",
            "csv" => "csv",
            "pptx" | "powerpoint" | "slides" | "diapositive" | "presentation" => "pptx",
            "txt" => "txt",
            "epub" | "ebook" => "epub",
            "markdown" | "md" => "md",
            "text" if next == "file" => "txt",
            "testo" if text_file => "txt",
            // A bare «file» or «documento» only as the thing made: «un file», «come documento», «a file».
            "file" | "documento" | "document" if i > 0 && matches!(words[i - 1].as_str(), "un" | "in" | "come" | "a" | "as" | "an") => "",
            _ => continue,
        };
        // "Slides as a PDF" gives the output format explicitly; slides alone imply PowerPoint.
        if matches!(word.as_str(), "slides" | "diapositive" | "presentation") {
            implied = Some(format);
        } else if found.is_none_or(str::is_empty) {
            found = Some(format);
        }
    }
    // A text file kind named in what is made (a notebook, subtitles, a calendar, GeoJSON, LaTeX…) is that
    // file, written as text (live test 2026-11-30, item 32: a Jupyter notebook became a page).
    // Code (a .py or .sh file) stays with the project path and the classifier, as «crea un file Python».
    if found.is_none_or(str::is_empty) {
        if let Some(kind) = di::named_text_kind(text) {
            return (!matches!(kind, "py" | "sh")).then_some(kind);
        }
        if implied.is_some() {
            return implied;
        }
        if words.iter().any(|w| DOCUMENT_CODE_WORDS.contains(&w.as_str())) {
            return None;
        }
    }
    found
}

/// Only for another chat while a local project is running (beside_a_job).
/// Normal classification stays on the model selected for the turn.
pub const AGENT_MODELS: [(&str, &str); 1] = [("qwen3.6:35b-coding", "qwen3.5:9b")];

pub fn chat_model(body: &Value) -> &str {
    match get(body, "model").as_str() {
        Some(model) if CHAT_MODELS.contains(&model) => model,
        _ => DEFAULT_MODEL,
    }
}

/// The host resolves the cloud choice for this authenticated turn before routing.
pub fn agent_model(body: &Value) -> &str {
    body.get(crate::cloud_projects::JOB_KEY).and_then(Value::as_str)
        .filter(|model| model.starts_with("cloud/"))
        .or_else(|| body["model"].as_str().filter(|model| !model.is_empty() && !model.starts_with("cloud/")))
        .unwrap_or(DEFAULT_MODEL)
}

/// Ask once; store the action in body[ROUTE_KEY] and remember it by text.
///
/// `decide(messages, project_mode)` replaces the model call (tests); `None` asks the model of
/// [`agent_model`] through `stream` (`OllamaHttp` in the host).
pub fn route_request(
    body: &mut Value,
    project_mode: bool,
    history: Option<&Value>,
    decide: Option<&mut dyn FnMut(Value, bool) -> Result<Value, AgentError>>,
    routes: &mut Routes,
    routes_file: Option<&Path>,
    stream: &mut dyn ModelStream,
) -> Result<Option<Value>, Raise> {
    // Test runs (scripts/check.sh) set this so no test reaches a live model.
    if std::env::var("EARENDEL_AGENT_OFF").as_deref() == Ok("1") && decide.is_none() {
        return Ok(None);
    }
    route_selected(body, project_mode, history, decide, routes, routes_file, stream)
}

fn route_selected(
    body: &mut Value,
    project_mode: bool,
    history: Option<&Value>,
    decide: Option<&mut dyn FnMut(Value, bool) -> Result<Value, AgentError>>,
    routes: &mut Routes,
    routes_file: Option<&Path>,
    stream: &mut dyn ModelStream,
) -> Result<Option<Value>, Raise> {
    let Value::Object(map) = body else { return Ok(None) };
    map.shift_remove(ROUTE_KEY);
    map.shift_remove(LEAD_KEY);
    let cloud_choice = map.shift_remove(CLOUD_KEY);
    let approved_project = project_mode && cloud_choice.as_ref().and_then(Value::as_str) == Some(APPROVED_PROJECT);
    let current = di::current(body);
    if di::normalize_developer_intent(&Value::String(current.clone())).is_empty() {
        return Ok(None);
    }
    if let Some(route) = local_handover(body, &current, routes)? {
        return Ok(Some(route));
    }
    if approved_project {
        let mut route = empty_action("develop");
        route.insert("task".into(), json!(text::head(&current, 300)));
        route.insert("graphical".into(), json!(di::asks_for_window(&current)));
        route.insert("source".into(), json!("rule"));
        route.insert("model".into(), json!(""));
        route.insert("text_sha256".into(), json!(text_sha256(Some(&current))));
        route.insert("elapsed_ms".into(), json!(0));
        route.insert("keyword".into(), json!(keyword_opinion(body, routes)?));
        return keep_route(body, &current, Value::Object(route), routes, routes_file).map(Some);
    }
    if !project_mode && di::ends_project(&current) {
        let mut stop = empty_action("chat");
        stop.insert("reply".into(), json!("answer"));
        stop.insert("source".into(), json!("rule"));
        stop.insert("text_sha256".into(), json!(text_sha256(Some(&current))));
        return keep_route(body, &current, Value::Object(stop), routes, routes_file).map(Some);
    }
    let model = agent_model(body).to_owned();
    let cloud = model.starts_with("cloud/");
    if !cloud && crate::cloud_gate::names_cloud(body) {
        return Err(Raise::new("RoutingUnavailable", "The cloud choice could not be authenticated for this turn."));
    }
    let started = monotonic();
    let messages = if cloud {
        // Only the user's current instruction is authorized for this extra cloud call.
        // Project state, saved history, local references and attachment previews stay local.
        json!([{"role":"user","content":classifier_text(&current)}])
    } else {
        conversation(body, history, routes)?
    };
    let decided = match decide {
        Some(decide) => decide(messages.clone(), project_mode),
        None if cloud => first_action_once(&messages, &json!(model), project_mode, agent_timeout_s(), stream, &json!(false)),
        None => {
            let compact = stream.compact_router();
            first_action_busy(&messages, &json!(model), project_mode, agent_timeout_s(), stream, &json!(false), compact)
        }
    };
    capture_routing(&messages, &decided);
    let (mut action, source) = match decided {
        Ok(action) => (action, if project_mode { "project" } else { "model" }),
        Err(AgentError::Unavailable(why)) if why == "repetition" => {
            return Err(Raise::new("RoutingUnavailable", crate::language::tr(REPETITION_NOTE)));
        }
        Err(AgentError::Unavailable(why)) => {
            return Err(Raise::new("RoutingUnavailable", format!("{} ({model}, {why})", earendel_i18n::pick(
                "Il modello selezionato non ha potuto scegliere come gestire il messaggio. Riprova.",
                "The selected model could not route this message. Please try again.",
            ))));
        }
        Err(AgentError::Raise(r)) => return Err(r),
    };
    let not_mapping = |v: &Value| Raise::new("TypeError", format!("'{}' object is not a mapping", pyobj::type_name(v)));
    if project_mode {
        let Value::Object(map) = &mut action else { return Err(not_mapping(&action)) };
        map.insert("route".into(), json!("develop"));
    }
    let Value::Object(mut route) = action.clone() else { return Err(not_mapping(&action)) };
    if route.get("route").is_some_and(|r| r == "file") && file_contract::names_web_source(&current) {
        route.insert("web".into(), json!(true));
    }
    if route.get("route").is_some_and(|r| r == "chat") && asks_table_figures(body, &current)? {
        route.insert("figures".into(), json!(true));
    }
    route.insert("source".into(), json!(source));
    route.insert("model".into(), json!(model));
    route.insert("text_sha256".into(), json!(text_sha256(Some(&current))));
    let elapsed_ms = ((monotonic() - started) * 1000.0) as i64;
    route.insert("elapsed_ms".into(), json!(elapsed_ms));
    eprintln!("[earendel-host] route {} by {model} ({source}) in {elapsed_ms} ms", route.get("route").and_then(Value::as_str).unwrap_or(""));
    route.insert("keyword".into(), json!(keyword_opinion(body, routes)?));
    keep_route(body, &current, Value::Object(route), routes, routes_file).map(Some)
}

/// A sentence the host writes ahead of the chat model's answer, in the app's language: the chat filter
/// (scripts/context_budget.py, `LEAD_KEY`) takes it from the request and puts it before the answer's
/// first words. Only the host sets it ([`route_request`] and `route_entry` drop a client's).
pub const LEAD_KEY: &str = "earendel_lead";

/// The sentence the person reads above the answer when a command was not run because it was written in a loop.
pub const REPETITION_NOTE: &str = "Non ho eseguito il comando: mentre lo scriveva il modello ripeteva lo stesso pezzo senza fine; invia di nuovo il messaggio, magari con i dati in un file allegato.";


/// Put the route in the body and remember it by text; a project route is also saved to the file.
fn keep_route(body: &mut Value, current: &str, route: Value, routes: &mut Routes, routes_file: Option<&Path>) -> Result<Value, Raise> {
    if let Value::Object(map) = body {
        map.insert(ROUTE_KEY.into(), route.clone());
    }
    routes.remember(current, route.clone());
    match route.get("route") {
        None => return Err(Raise::key("route")),
        Some(r) if r == "develop" => save_routes(routes, routes_file)?,
        Some(_) => {}
    }
    Ok(route)
}


/// Words that open a question.
const QUESTION_STARTS: [&str; 31] = [
    "cosa", "cos", "che", "chi", "come", "dove", "quando", "quale", "quali", "qual", "quanto", "quanta", "quanti", "quante",
    "perché", "perche", "what", "whats", "how", "why", "which", "when", "where", "who", "whom", "whose", "is", "are", "does",
    "do", "did",
];
/// Prepositions a question may open with before its question word ("in che anno…?", "da quale città…?").
/// A frequency question («ogni quanti giorni…?», «every how many…?») opens the same way.
const QUESTION_PREPOSITIONS: [&str; 21] = ["in", "a", "ad", "da", "di", "per", "con", "su", "tra", "fra",
                                          "by", "on", "at", "for", "from", "to", "of", "with", "ogni", "every", "each"];
/// Words a follow-up question may start with before its question word ("e quale conviene?").
const QUESTION_LEADS: [&str; 8] = ["e", "ma", "and", "but", "allora", "ok", "okay", "so"];
/// Phrases that ask Arc to make or do something, also inside a question ("mi fai un'app?").
const ASKS_FOR_WORK: [&str; 37] = [
    "puoi", "potresti", "riesci", "riusciresti", "mi fai", "mi crei", "mi scrivi", "mi generi", "mi prepari", "mi esporti",
    "mi converti", "fammi", "creami", "scrivimi", "che ne dici di", "ti va di", "vuoi", "can you", "could you", "would you",
    "will you", "please", "per favore", "how about", "what about", "let s",
    // A wish («I'd like a brick breaker…») may be for a thing to make: the classifier reads it.
    "i d like", "i would like", "i want", "i need", "i d love", "vorrei", "voglio", "mi serve", "mi servirebbe", "mi piacerebbe",
    "ho bisogno",
];
/// Verbs of making or running that turn a lead-in ("Scrivi un programma: …") into a request.
const WORK_VERBS: [&str; 24] = [
    "crea", "scrivi", "fai", "genera", "costruisci", "converti", "esegui", "salva", "esporta", "prepara", "rinomina", "sposta",
    "make", "build", "create", "write", "generate", "convert", "run", "save", "export", "prepare", "rename", "move",
];
/// Words of a greeting or a thank-you; at least one of the first eleven must be there.
const GREETING_WORDS: [&str; 24] = [
    "ciao", "salve", "buongiorno", "buonasera", "buonanotte", "grazie", "hi", "hello", "hey", "thanks", "thank", "mille", "tante",
    "perfetto", "ottimo", "ok", "okay", "you", "great", "good", "morning", "evening", "così", "cosi",
];
/// A clear chat question is short: longer messages carry content the classifier should read.
pub const CLEAR_CHAT_CHARS: usize = 280;

fn plain_words(text: &str) -> Vec<String> {
    text.to_lowercase().replace('’', "'").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

fn has_phrase(words: &[String], phrases: &[&str]) -> bool {
    let joined = format!(" {} ", words.join(" "));
    phrases.iter().any(|p| joined.contains(&format!(" {p} ")))
}

/// A word that names a file or a place on disk: a path, a URL or `name.ext` (not a version like 3.13).
fn names_file_or_place(text: &str) -> bool {
    text.split_whitespace().any(|token| {
        let token = token.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | '?' | '!' | ',' | ';' | ':' | '«' | '»' | '`'));
        let token = token.trim_end_matches('.');
        token.starts_with('/')
            || token.starts_with('~')
            || token.contains("://")
            || token.rsplit_once('.').is_some_and(|(stem, ext)| {
                !stem.is_empty()
                    && (1..=5).contains(&ext.len())
                    && ext.chars().all(|c| c.is_ascii_alphanumeric())
                    && !ext.chars().all(|c| c.is_ascii_digit())
            })
    })
}

/// The message is a clear chat turn by its words alone: a greeting or thank-you, or one short
/// question that asks for an answer and nothing to be made, naming no file and no place on disk. An
/// optional short lead-in before a colon ("In tre righe: …") is allowed when it asks for no work.
/// Generic: no words of any bench request.
pub fn clear_chat_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || text::len(trimmed) > CLEAR_CHAT_CHARS || trimmed.contains('\n') {
        return false;
    }
    if names_file_or_place(trimmed) || !crate::at_references::tokens(trimmed).is_empty() {
        return false;
    }
    let words = plain_words(trimmed);
    if words.len() <= 6
        && words.iter().all(|w| GREETING_WORDS.contains(&w.as_str()))
        && words.iter().any(|w| GREETING_WORDS[..11].contains(&w.as_str()))
    {
        return true;
    }
    if has_phrase(&words, &ASKS_FOR_WORK) {
        return false;
    }
    question_form(trimmed)
}

/// The message without a short leading tag in brackets («[urgente] Quando…?», «[nota] Chi…?»): the
/// tag labels the message, it is not its first word (live final28r: a tag hid the question word and
/// the turn waited 15-19 s for the classifier).
fn without_tag(trimmed: &str) -> &str {
    match trimmed.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        Some((tag, rest)) if text::len(tag) <= 24 && !tag.contains('[') && !rest.trim().is_empty() => rest.trim_start(),
        _ => trimmed,
    }
}

/// One question after an optional short lead-in that asks for no work ("In tre righe: …?"): a single
/// sentence ending in '?' whose first word (after "e", "ma"…) is a question word.
fn question_form(trimmed: &str) -> bool {
    let trimmed = without_tag(trimmed);
    let question = match trimmed.rsplit_once(':') {
        Some((lead, rest)) => {
            let lead = plain_words(lead);
            if lead.len() > 6 || lead.iter().any(|w| WORK_VERBS.contains(&w.as_str())) {
                return false;
            }
            rest.trim()
        }
        None => trimmed,
    };
    let Some(inner) = question.strip_suffix('?') else { return false };
    let breaks = inner.char_indices().any(|(i, c)| matches!(c, '.' | '!' | ';' | '?') && inner[i + c.len_utf8()..].starts_with(char::is_whitespace));
    if breaks {
        return false;
    }
    let words = plain_words(question);
    let Some(mut first) = words.iter().position(|w| !QUESTION_LEADS.contains(&w.as_str())) else { return false };
    // Live final27y: «in che anno fu automatizzato il faro…?» opens with a preposition.
    if QUESTION_PREPOSITIONS.contains(&words[first].as_str()) {
        first += 1;
    }
    words.get(first).is_some_and(|w| QUESTION_STARTS.contains(&w.as_str()))
}

/// Any message of the body or the saved history carries an image or files.
fn carries_media(body: &Value, history: Option<&Value>) -> bool {
    carries(body, history, true)
}

/// Images only: a non-text part, `images`, or a file entry of type image (attached files left out).
fn carries_images(body: &Value, history: Option<&Value>) -> bool {
    carries(body, history, false)
}

fn carries(body: &Value, history: Option<&Value>, any_file: bool) -> bool {
    let mut messages: Vec<&Value> = Vec::new();
    for source in [get(body, "messages"), history.unwrap_or(&Value::Null)] {
        if let Value::Array(items) = source {
            messages.extend(items.iter());
        }
    }
    let direct = get(body, "user_message");
    if direct.is_object() {
        messages.push(direct);
    }
    messages.iter().any(|m| {
        let parts = match get(m, "content") {
            Value::Array(parts) => parts.iter().any(|p| p.get("type").and_then(Value::as_str).is_some_and(|t| t != "text")),
            _ => false,
        };
        let files = match get(m, "files") {
            // A picture Arc made rides on its answer as an image entry (developer_runtime
            // `media_entries`): not an image the person attached.
            Value::Array(_) if !any_file && get(m, "role") == &json!("assistant") => false,
            Value::Array(items) if !any_file => items.iter().any(|f| get(f, "type") == &json!("image")),
            other => truthy(other),
        };
        parts || files || truthy(get(m, "images"))
    })
}

/// The path the rules settle without the classifier, or None (the classifier decides). Only a clear
/// chat turn ([`clear_chat_text`]) in a chat without attachments, images or a project of this host,
/// on which the keyword rules agree, is settled: as the chat.
pub fn rule_route(body: &Value, history: Option<&Value>, routes: &Routes) -> Result<Option<&'static str>, Raise> {
    let current = di::current(body);
    if body[DELIVERED_KEY]["unfinished"] == true && (small_talk(&current) || (clear_chat_text(&current) && !asks_for_work(&current)))
        && !carries_media(body, history) && crate::chat_commands::attachments(body)?.is_empty() {
        return Ok(Some("chat"));
    }
    let reads = asks_table_figures(body, &current)? || asks_about_documents(body, &current, history)?;
    if !(clear_chat_text(&current) || reads) || shows_other_work(body, &current, history, routes, reads)? {
        return Ok(None);
    }
    Ok(Some("chat"))
}

/// The turn shows a sign of work other than the chat: it asks to change files, carries attachments
/// (unless `reads`: a question the chat answers from attached documents or tables) or images,
/// continues a project of this host, or the keyword rules name a project or a file.
fn shows_other_work(body: &Value, current: &str, history: Option<&Value>, routes: &Routes, reads: bool) -> Result<bool, Raise> {
    Ok(asks_to_change_files(current)
        || (!reads && !crate::chat_commands::attachments(body)?.is_empty())
        // Live final27k: the message's own `files` (the CSV) counted as media.
        || if reads { carries_images(body, history) } else { carries_media(body, history) }
        || !project_note(body, current, history, routes)?.is_empty()
        || !crate::chat_commands::delivered_note(body)?.is_empty()
        || match keyword_opinion(body, routes)? {
            "chat" => false,
            // Live final27w: «Dal file allegato utenze-r093e.csv: quanto ho speso…» named the attached
            // table, and a name.ext reads as a file to make. A read has already refused every word that
            // asks for a file to keep, so only the attached names are taken out before asking again.
            "file" if reads => keyword_opinion(&without_attached_names(body, history)?, routes)? != "chat",
            _ => true,
        })
}

/// The body with the attached files' names, and the words that only point at them («il file
/// allegato»), taken out of the current message.
fn without_attached_names(body: &Value, history: Option<&Value>) -> Result<Value, Raise> {
    let names = attached_names(body, history)?;
    let mut plain = di::current(body).to_lowercase().replace('’', "'");
    for name in names.iter().filter(|n| !n.is_empty()) {
        plain = plain.replace(name.as_str(), " ");
    }
    let kept: Vec<&str> = plain.split_whitespace().filter(|w| {
        let word = w.trim_matches(|c: char| !c.is_alphanumeric());
        !matches!(word, "file" | "allegato" | "allegata" | "allegati" | "attachment" | "attached" | "tabella" | "table")
    }).collect();
    let text = json!(kept.join(" "));
    let mut out = body.clone();
    if out.get("user_message").is_some_and(Value::is_object) {
        out["user_message"]["content"] = text.clone();
    } else if out.get("user_message").is_some() {
        out["user_message"] = text.clone();
    }
    if let Some(last) = out.get_mut("messages").and_then(Value::as_array_mut)
        .and_then(|m| m.iter_mut().rev().find(|m| m.get("role").and_then(Value::as_str) == Some("user"))) {
        last["content"] = text;
    }
    Ok(out)
}

/// Words that ask for a total, a sum, a count or an average (generic: no words of any test request).
const AGGREGATE_STARTS: [&str; 9] = ["total", "somm", "quant", "conta", "conteggi", "count", "sum", "averag", "mean"];
const AGGREGATE_WORDS: [&str; 3] = ["media", "medie", "medio"];
/// Tables the chat answers from: the filter's exact figures (small CSV) or the host's query_table
/// (any size, workbooks too; earendel_tabular.TABLE_NAMES).
const TABLE_SUFFIXES: [&str; 7] = [".csv", ".tsv", ".xlsx", ".xlsm", ".xls", ".ods", ".xml"];

/// A short request for a total, sum, count or average when every attachment is a table (CSV, TSV) and
/// nothing is to be made or saved: the chat filter computes the table's exact figures, so the chat
/// answers (live final27j: 10.5 s of classifier with thinking before such an answer).
fn asks_table_figures(body: &Value, current: &str) -> Result<bool, Raise> {
    let trimmed = current.trim();
    if trimmed.is_empty() || text::len(trimmed) > CLEAR_CHAT_CHARS || trimmed.contains('\n') {
        return Ok(false);
    }
    // The name may sit only under `file` (live final27w: a table attached by a pasted file URL).
    let names: Vec<String> = crate::chat_commands::attachments(body)?.iter().map(attachment_name).collect();
    if names.is_empty() || !names.iter().all(|n| TABLE_SUFFIXES.iter().any(|s| n.ends_with(s))) {
        return Ok(false);
    }
    let words = plain_words(trimmed);
    let aggregate = words.iter().any(|w| AGGREGATE_WORDS.contains(&w.as_str()) || AGGREGATE_STARTS.iter().any(|s| w.starts_with(s)));
    // A program over the table («Mi serve un programma in Node che calcoli la media») is still work.
    Ok(aggregate
        && !words.iter().any(|w| WORK_VERBS.contains(&w.as_str()) || CHANGE_VERBS.contains(&w.as_str()) || PROGRAM_WORDS.contains(&w.as_str()))
        && !has_phrase(&words, &ASKS_FOR_WORK)
        // Words that only name the attached table («dal file allegato») ask for nothing to keep.
        && !has_phrase(&words, &KEEP_ASKS))
}

/// Files the chat reads and answers from: text documents and tables, never code, notebooks or images.
const DOCUMENT_SUFFIXES: [&str; 17] = [".txt", ".text", ".md", ".markdown", ".pdf", ".docx", ".doc", ".odt", ".rtf", ".epub",
                                      ".csv", ".tsv", ".xlsx", ".xlsm", ".xls", ".ods", ".xml"];
/// Verbs that change a document or a program, and words that name a program (generic: no test request).
const CHANGE_VERBS: [&str; 16] = ["correggi", "modifica", "aggiorna", "sistema", "traduci", "riscrivi", "compila", "testa",
                                  "fix", "edit", "update", "translate", "rewrite", "compile", "test", "debug"];
const PROGRAM_WORDS: [&str; 10] = ["programma", "script", "codice", "app", "applicazione", "funzione", "program", "code", "function", "notebook"];
/// Words that ask for a file to keep (FILE_ASKS without the words that only name the attached one).
const KEEP_ASKS: [&str; 16] = ["scarica", "scaricare", "scaricabile", "download", "downloadable", "salva", "salvami", "salvare",
                               "save", "esporta", "esportami", "export", "xlsx", "excel", "foglio", "spreadsheet"];
/// An imperative that only reads a document ("Riassumi il documento").
const READING_VERBS: [&str; 10] = ["riassumi", "sintetizza", "spiega", "elenca", "descrivi", "summarize", "summarise", "explain", "list", "describe"];

/// The names of the files attached to this turn or to an earlier message of the chat.
fn attached_names(body: &Value, history: Option<&Value>) -> Result<Vec<String>, Raise> {
    let mut names: Vec<String> = crate::chat_commands::attachments(body)?.iter().map(attachment_name).collect();
    for source in [get(body, "messages"), history.unwrap_or(&Value::Null)] {
        for message in source.as_array().into_iter().flatten() {
            names.extend(get(message, "files").as_array().into_iter().flatten().map(attachment_name));
        }
    }
    Ok(names)
}

/// An attached file's name, lowercase: its own `name`, else `file.filename`, else `file.meta.name`.
fn attachment_name(f: &Value) -> String {
    let named = f.get("name").and_then(Value::as_str).filter(|n| !n.is_empty());
    let file = f.get("file");
    named.or_else(|| file.and_then(|n| n.get("filename")).and_then(Value::as_str).filter(|n| !n.is_empty()))
        .or_else(|| file.and_then(|n| n.get("meta")).and_then(|m| m.get("name")).and_then(Value::as_str))
        .unwrap_or("").to_lowercase()
}

/// A short question about attached documents (text, PDF, Word, Markdown, tables) that asks for nothing
/// to be made, run, changed or saved: the chat answers it from the documents' text (live final27o:
/// 12.58 s and 11.28 s of classifier thinking before such answers). A request to build a program over
/// the file, fix code or save a result still goes to the classifier.
fn asks_about_documents(body: &Value, current: &str, history: Option<&Value>) -> Result<bool, Raise> {
    let trimmed = current.trim();
    if trimmed.is_empty() || text::len(trimmed) > CLEAR_CHAT_CHARS || trimmed.contains('\n') {
        return Ok(false);
    }
    let names = attached_names(body, history)?;
    if names.is_empty() || !names.iter().all(|n| DOCUMENT_SUFFIXES.iter().any(|s| n.ends_with(s))) {
        return Ok(false);
    }
    let names_place = trimmed.split_whitespace().any(|t| t.starts_with('/') || t.starts_with('~') || t.contains("://"));
    if names_place || !crate::at_references::tokens(trimmed).is_empty() {
        return Ok(false);
    }
    let words = plain_words(trimmed);
    let tables = names.iter().all(|n| TABLE_SUFFIXES.iter().any(|s| n.ends_with(s)));
    // On tables only, any request that asks for no work is a reading: query_table answers it over
    // every row. Live final28h: «[prova] Quali sono i cinque clienti…» failed the question form and
    // went to run_command, which ranked single invoices as client totals.
    let reads = questions_only(trimmed) || words.first().is_some_and(|w| READING_VERBS.contains(&w.as_str())) || tables;
    Ok(reads && !if tables { asks_for_work_on_tables(trimmed) } else { asks_for_work(trimmed) })
}

/// Stems of verbs that ask for a file to keep («salvalo», «scaricami», «esportala»).
const KEEP_STEMS: [&str; 5] = ["salv", "scaric", "esport", "download", "save"];
/// Words before a noun: «questo export», «l'export» name the attached file, not a request.
const DETERMINERS: [&str; 12] = ["questo", "quest", "l", "lo", "il", "un", "dell", "dello", "this", "the", "an", "that"];

/// [`asks_for_work`] for a message about attached tables: a noun that names the attachment
/// («nel file Excel allegato», «del foglio Fatture», «l'XML») asks for nothing; a verb that saves,
/// downloads or exports a result still does.
fn asks_for_work_on_tables(text: &str) -> bool {
    // «Mi fai vedere…», «fammi sapere…» ask to be shown the table's figures, not for work (live
    // final28r: such a request went to the classifier, 20 s).
    let mut plain = format!(" {} ", plain_words(text).join(" "));
    for show in ["mi fai vedere", "fammi vedere", "mi fai sapere", "fammi sapere", "mi fai capire", "fammi capire"] {
        plain = plain.replace(&format!(" {show} "), " mostrami ");
    }
    let text = plain.trim();
    let words = plain_words(text);
    let noun = |i: usize| i > 0 && DETERMINERS.contains(&words[i - 1].as_str());
    words.iter().enumerate().any(|(i, w)| (WORK_VERBS.contains(&w.as_str()) && !(w == "export" && noun(i)))
        || CHANGE_VERBS.contains(&w.as_str()) || PROGRAM_WORDS.contains(&w.as_str())
        || (w != "salve" && KEEP_STEMS.iter().any(|s| w.starts_with(s))))
        || has_phrase(&words, &ASKS_FOR_WORK)
        || asks_to_change_files(text)
}

/// Verbs that only shape the answer («Rispondi in tre righe.»): fewer than ANSWER_VERBS, whose
/// «dammi» or «return» may ask for a file.
const SHAPE_VERBS: [&str; 4] = ["rispondi", "rispondimi", "answer", "reply"];

/// One question ([`question_form`]) or several, after an optional short lead-in that asks for no work,
/// where every other sentence only shapes or reads the answer («Rispondi in tre righe.», «Spiega…»).
/// Live final28d (2026-11-03): three questions on a 120 KB text and «Rispondi in tre righe.» waited
/// 14.3 s for the classifier, quick and thinking, under 25 GB of swap.
fn questions_only(trimmed: &str) -> bool {
    let trimmed = without_tag(trimmed);
    if question_form(trimmed) {
        return true;
    }
    let rest = match trimmed.split_once(':') {
        Some((lead, rest)) => {
            let lead = plain_words(lead);
            if lead.len() > 6 || lead.iter().any(|w| WORK_VERBS.contains(&w.as_str())) {
                return false;
            }
            rest
        }
        None => trimmed,
    };
    let mut sentences = Vec::new();
    let mut start = 0;
    for (i, c) in rest.char_indices() {
        let end = i + c.len_utf8();
        if matches!(c, '.' | '!' | '?') && rest[end..].chars().next().is_none_or(char::is_whitespace) {
            sentences.push(rest[start..end].trim());
            start = end;
        }
    }
    sentences.push(rest[start..].trim());
    sentences.retain(|s| !s.is_empty());
    sentences.iter().any(|s| s.ends_with('?'))
        && sentences.iter().all(|s| {
            if s.ends_with('?') {
                return question_form(s);
            }
            plain_words(s).first().is_some_and(|w| SHAPE_VERBS.contains(&w.as_str()) || READING_VERBS.contains(&w.as_str()))
        })
}

/// A word that makes, changes, runs or keeps something, names a program, or asks a favour («puoi»,
/// «fammi»): the turn may want work other than an answer.
fn asks_for_work(text: &str) -> bool {
    let words = plain_words(text);
    words.iter().any(|w| WORK_VERBS.contains(&w.as_str()) || CHANGE_VERBS.contains(&w.as_str()) || PROGRAM_WORDS.contains(&w.as_str()))
        || has_phrase(&words, &ASKS_FOR_WORK)
        || has_phrase(&words, &KEEP_ASKS)
        || asks_to_change_files(text)
}

/// With `EARENDEL_ROUTER_CAPTURE=<file>` (a debugging launch only, never set by the app), each
/// routing call appends the exact messages the router read and what it chose, one JSON line. The
/// rc1 trial's misroutes did not reproduce from the saved chat (2026-10-29), so the input is
/// captured instead of reconstructed.
fn capture_routing(messages: &Value, decided: &Result<Value, AgentError>) {
    let Some(path) = std::env::var_os("EARENDEL_ROUTER_CAPTURE").filter(|p| !p.is_empty()) else { return };
    let chose = match decided {
        Ok(action) => action.clone(),
        Err(error) => json!({"error": format!("{error:?}")}),
    };
    let line = json!({"at": monotonic(), "messages": messages, "chose": chose}).to_string() + "\n";
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
    if let Ok(mut file) = file {
        let _ = std::io::Write::write_all(&mut file, line.as_bytes());
    }
}

/// `Path.is_symlink()`: errors other than "not there" propagate (EACCES).
fn is_symlink(path: &Path) -> Result<bool, std::io::Error> {
    match std::fs::symlink_metadata(path) {
        Ok(info) => Ok(info.file_type().is_symlink()),
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOENT) | Some(libc::ENOTDIR) | Some(libc::EBADF) | Some(libc::ELOOP)) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Project routes survive a restart of the app (a person tries the program and writes the
/// correction the next day). The task module names the private file at start
/// (`Projects/.earendel-routes.json`). Returns the path as `ROUTES_FILE` holds it.
pub fn load_routes(path: &str, routes: &mut Routes) -> PathBuf {
    let file = PathBuf::from(py_path(path));
    let saved = (|| -> Option<Value> {
        if is_symlink(&file).ok()? {
            return Some(json!({}));
        }
        let raw = std::fs::read(&file).ok()?;
        let text = std::str::from_utf8(&raw).ok()?;
        // read_text: universal newlines.
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let units: Vec<u32> = text.chars().map(|c| c as u32).collect();
        pyobj::loads_units(&units, &pyobj::Loads::default()).ok()
    })();
    if let Some(saved) = saved {
        routes.restore(&saved);
    }
    file
}

/// Write the kept project routes next to `ROUTES_FILE` and move them over it.
pub fn save_routes(routes: &Routes, routes_file: Option<&Path>) -> Result<(), Raise> {
    let Some(file) = routes_file else { return Ok(()) };
    if is_symlink(file).map_err(|e| Raise::new("OSError", e.to_string()))? {
        return Ok(());
    }
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let temporary = file.with_file_name(format!("{name}.tmp"));
    let _ = (|| -> std::io::Result<()> {
        match std::fs::remove_file(&temporary) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut output = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
        output.write_all(pycompat::json::dumps(&routes.kept()).as_bytes())?;
        drop(output);
        std::fs::rename(&temporary, file)
    })(); // memory still holds the route for this run
    Ok(())
}

/// The message names exactly one Arc project id and that project exists (`exists`): the person
/// chose the project, as with the Progetto switch (rc1 trial, row 38).
pub fn names_existing_project(current: &str, exists: &dyn Fn(&str) -> bool) -> bool {
    // A routine names its project as context: a question stays in the chat (final17 rewrote main.py),
    // but a request to run something runs on that project (final27: the tests never ran).
    if let Some((request, project)) = crate::routines::service::routine_request(current.trim_end()) {
        return asks_to_run_in_project(request) && exists(project);
    }
    if crate::routines::service::is_routine_text(current.trim_end()) {
        return false;
    }
    let named = di::named_project_ids(current);
    match named.as_slice() {
        [first, rest @ ..] => rest.iter().all(|n| n == first) && exists(first),
        [] => false,
    }
}

pub fn project_mode_requested(headers: &Value) -> Result<bool, Raise> {
    let headers = or_dict(headers);
    let value = dict_get(&headers, PROJECT_HEADER)?;
    let value = if value.is_null() && !headers.as_object().is_some_and(|h| h.contains_key(PROJECT_HEADER)) { json!("") } else { value.clone() };
    Ok(text::strip(&py_str(&value)) == "1")
}

/// The level named by THINKING_HEADER, lower-cased: one plain word of at most 16 letters, or a
/// model's named effort as `effort:<value>` (a value of at most 16 of `a-z 0-9 . _ -`,
/// earendel_core::thinking), else None.
pub fn thinking_level(headers: &Value) -> Option<String> {
    let level = text::strip(headers.get(THINKING_HEADER)?.as_str()?).to_lowercase();
    if let Some(value) = level.strip_prefix("effort:") {
        let ok = !value.is_empty() && value.len() <= 16 && value.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
            && value.as_bytes()[0].is_ascii_alphanumeric();
        return ok.then_some(level);
    }
    (!level.is_empty() && level.len() <= 16 && level.bytes().all(|b| b.is_ascii_lowercase())).then_some(level)
}

/// The composer's level when the person has not chosen one (loader.js "Automatico"): the host picks
/// it from the message ([`adaptive_thinking_level`]).
pub const AUTO_THINKING: &str = "auto";

/// The person asks for careful reasoning.
const DEEP_ASKS: [&str; 18] = [
    "pensaci bene", "pensa bene", "pensaci su", "ragionaci", "ragiona bene", "rifletti", "con calma", "passo passo",
    "passo dopo passo", "in dettaglio", "approfondisci", "think carefully", "think hard", "think it through", "step by step",
    "take your time", "in depth", "in detail",
];
/// The person asks for a short answer.
const BRIEF_ASKS: [&str; 16] = [
    "in breve", "brevemente", "in poche parole", "in una parola", "in una riga", "in una frase", "rispondi solo", "solo il numero",
    "velocemente", "briefly", "in short", "in a word", "in one line", "in one sentence", "one word", "quick question",
];
/// Words of code and errors.
const CODE_WORDS: [&str; 24] = [
    "codice", "code", "funzione", "function", "script", "bug", "errore", "error", "eccezione", "exception", "traceback", "panic",
    "compila", "compile", "compiler", "regex", "sql", "query", "algoritmo", "algorithm", "complessità", "complexity", "debug",
    "segfault",
];
/// Asking what a program prints or returns: it has to be run in the head, step by step
/// (collaudo-app 2026-11-24: at «minimo» Qwen3.6 35B got a one-line program's output wrong).
const TRACE_ASKS: [&str; 14] = [
    "cosa stampa", "che stampa", "cosa restituisce", "che restituisce", "cosa ritorna", "cosa produce", "che output", "output",
    "what does this print", "what does it print", "what does this return", "what does it return", "what will", "what gets printed",
];

/// Code by its shape (a language's name alone is not: «confronta Rust e Go» is a choice, not code): a call (`name(`), or brackets beside an assignment or a dot (`xs[0]`, `{k: v}`,
/// `a.b`), in a token without spaces. Prose's parentheses follow a space.
fn has_code_shape(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let call = chars.windows(2).any(|w| (w[0].is_alphanumeric() || w[0] == '_') && w[1] == '(') && text.contains(')');
    let brackets = (text.contains('[') && text.contains(']')) || (text.contains('{') && text.contains('}'));
    call || (brackets && (text.contains('=') || text.contains(':') || text.contains('.')))
}

/// Words of mathematics.
const MATH_WORDS: [&str; 16] = [
    "calcola", "calculate", "derivata", "derivative", "integrale", "integral", "equazione", "equation", "dimostra", "prove",
    "probabilità", "probability", "solve", "risolvi", "matrice", "matrix",
];
/// Words of a task with several steps.
const STEP_WORDS: [&str; 18] = [
    "confronta", "compare", "analizza", "analyze", "analyse", "pro e contro", "pros and cons", "piano", "plan", "strategia",
    "strategy", "progetta", "design", "ottimizza", "optimize", "valuta", "evaluate", "architettura",
];

/// The chat's thinking level for a message when the person has not chosen one: none for a greeting
/// or a short plain or brief question (short for a brief one on code, maths or several steps), more
/// for code, maths or several steps (and for a long
/// message), the deepest when the person asks for careful reasoning or two of those kinds meet. A
/// level only caps thinking: the chat filter never turns thinking on for a request that does not
/// think (context_budget.cap_chat_thinking). Live final26: «Profondo» by default reasoned 20 s
/// before a three-line answer on warm Heavy. Generic: no words of any bench request.
///
/// A request to search the web never goes below «basso»: «minimo» stops thinking at 128 tokens with
/// «Ora rispondo.», before a tool round (131-280 tokens each, final26), and Heavy answered from
/// memory with a source it never opened (live final27, 2026-11-02).
pub fn adaptive_thinking_level(text: &str) -> &'static str {
    match level_for(text) {
        "spento" | "minimo" if earendel_core::reasoning::asks_for_web(text) => "basso",
        level => level,
    }
}

/// [`adaptive_thinking_level`] for the chat's body: a short plain question keeps «minimo» when the
/// chat carries attachments, images or a delivered project, since its answer reads them (a follow-up
/// on a read document has its own 128-token budget, LEARNINGS 2026-10-30). Only a chat with nothing
/// but words answers it without reasoning.
pub fn adaptive_thinking_level_for(body: &Value) -> &'static str {
    let text = di::current(body);
    let reads = carries_media(body, None) || crate::chat_commands::delivered_note(body).map_or(true, |n| !n.is_empty());
    automatic_level(&text, reads)
}

/// Automatico's level for the person's message `text`, `reads` when the chat carries files, images or
/// a delivered project its answer reads: the one rule of both chats (Open WebUI's body above, the
/// new chat's runner).
pub fn automatic_level(text: &str, reads: bool) -> &'static str {
    let level = adaptive_thinking_level(text);
    if level == "spento" && reads && !greeting(&plain_words(text.trim())) {
        return "minimo";
    }
    level
}

/// A greeting or a thank-you of at most six words.
fn greeting(words: &[String]) -> bool {
    words.len() <= 6
        && words.iter().all(|w| GREETING_WORDS.contains(&w.as_str()))
        && words.iter().any(|w| GREETING_WORDS[..11].contains(&w.as_str()))
}

fn level_for(text: &str) -> &'static str {
    let trimmed = text.trim();
    let words = plain_words(trimmed);
    if words.is_empty() {
        return "minimo";
    }
    if has_phrase(&words, &DEEP_ASKS) {
        return "alto";
    }
    if greeting(&words) {
        return "spento";
    }
    let brief = has_phrase(&words, &BRIEF_ASKS) || brief_by_count(&words);
    let maths = has_phrase(&words, &MATH_WORDS) || has_formula(trimmed);
    // A formula's `sin(x)` is not a call: the shape counts as code only outside maths.
    let code = has_phrase(&words, &CODE_WORDS)
        || (has_code_shape(trimmed) && !maths)
        || trimmed.contains("```")
        || trimmed.contains("=>")
        || trimmed.contains("();");
    let steps = has_phrase(&words, &STEP_WORDS) || has_phrase(&words, &TRACE_ASKS) || trimmed.matches('?').count() >= 3;
    let kinds = [code, maths, steps].iter().filter(|k| **k).count();
    if brief {
        return if kinds == 0 { "spento" } else { "minimo" };
    }
    let length = text::len(trimmed);
    match kinds {
        // A short plain question answers without reasoning: «minimo» spent its 128 tokens in full
        // before every such first word, 3.0 s on Light (collaudo final build, 2026-11-25:
        // events.jsonl «thinking» 0.86 -> 3.86 s, llama-server 229 tokens for a 100-word answer).
        0 if length <= 200 => "spento",
        0 if length <= 1500 => "basso",
        0 | 1 => "medio",
        _ => "alto",
    }
}

/// "in tre righe", "in 2 frasi", "in five words": the person sets a small size for the answer.
fn brief_by_count(words: &[String]) -> bool {
    const COUNTS: [&str; 12] = ["1", "2", "3", "due", "tre", "quattro", "cinque", "two", "three", "four", "five", "una"];
    const UNITS: [&str; 10] = ["righe", "frasi", "parole", "punti", "battute", "lines", "sentences", "words", "points", "bullets"];
    words.windows(3).any(|w| (w[0] == "in" || w[0] == "with") && COUNTS.contains(&w[1].as_str()) && UNITS.contains(&w[2].as_str()))
}

/// A formula: a power, or an operator with a number beside it ("3x + 5 = 20", "x^2"). Slashes and
/// dashes are left out (dates, paths, ranges).
fn has_formula(text: &str) -> bool {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let operator = |c: char| matches!(c, '^' | '=' | '*' | '+');
    chars.windows(2).any(|w| w[0] == '^' || (operator(w[0]) && w[1].is_ascii_digit()) || (w[0].is_ascii_digit() && operator(w[1])))
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod rule_tests;

#[cfg(test)]
mod routing_corpus;

#[cfg(test)]
mod project_command_tests {
    use super::*;

    /// The routing sets bench/routing/*.json, their expected route and whether the rule would fire.
    fn routing_cases() -> Vec<(String, String, String, bool)> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../bench/routing");
        let mut out = Vec::new();
        let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        files.sort();
        for path in files {
            let value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let rows = value.as_array().cloned().or_else(|| value["cases"].as_array().cloned()).or_else(|| value["requests"].as_array().cloned()).unwrap_or_default();
            for row in rows {
                let text = row["text"].as_str().unwrap_or("").to_string();
                let expected = row["expected"].as_str().map(str::to_string).or_else(|| row["expected"]["route"].as_str().map(str::to_string)).unwrap_or_default();
                let set = path.file_stem().unwrap().to_string_lossy().to_string();
                out.push((set, row["id"].as_str().unwrap_or("").to_string(), expected, asks_to_change_files(&text)));
            }
        }
        out
    }

    /// Both ways: explicit requests to run a command or change files, and questions about commands
    /// or requests that touch no file, which stay in the chat.
    #[test]
    fn an_explicit_request_to_change_files_is_told_from_a_question_about_a_command() {
        for text in ["Nel progetto rinomina sample.csv in prenotazioni_esempio.csv usando mv, e cancella la cartella build con rm -r. Non toccare altro.",
                     "Esegui tu nel terminale del progetto: mv a.txt b.txt",
                     "elimina la cartella dist",
                     "run rm -rf build in the project",
                     "Rename notes.md to README.md"] {
            assert!(asks_to_change_files(text), "{text}");
        }
        for text in ["cosa fa rm -r?", "Come si usa mv per rinominare un file?", "spiegami git rebase", "what does rm -rf do",
                     "rinomina questa frase in modo più formale", "usa un tono più gentile", "Quanto costa la stanza 101",
                     "esegui un riassunto del documento", ""] {
            assert!(!asks_to_change_files(text), "{text}");
        }
    }

    /// final25, register 183: the request to rename and delete in the B&B project's chat went to the
    /// chat and nothing ran. With a project in the branch it continues the project; without one, or as
    /// a question, it stays in the chat.
    #[test]
    fn a_request_to_change_the_projects_files_continues_its_project() {
        let first = "Costruiscimi in Python uno strumento per il mio B&B";
        let current = "Nel progetto rinomina sample.csv in prenotazioni_esempio.csv usando mv, e cancella la cartella build con rm -r.";
        let mut routes = Routes::new();
        routes.remember(first, json!({"route": "develop", "runtime": "python", "graphical": false, "desktop": false, "source": "model"}));
        let body = json!({"messages": [{"role": "user", "content": first}, {"role": "assistant", "content": "Consegnato."}, {"role": "user", "content": current}]});
        let mut action = json!({"route": "chat"}).as_object().unwrap().clone();
        rescue_project_command(&mut action, &body, current, &routes);
        assert_eq!((action["route"].clone(), action["runtime"].clone(), action["rescued"].clone()), (json!("develop"), json!("python"), json!("project_command")));
        // A question about the same command stays in the chat.
        let question = "cosa fa rm -r build?";
        let asked = json!({"messages": [{"role": "user", "content": first}, {"role": "assistant", "content": "Consegnato."}, {"role": "user", "content": question}]});
        let mut chat = json!({"route": "chat"}).as_object().unwrap().clone();
        rescue_project_command(&mut chat, &asked, question, &routes);
        assert_eq!(chat["route"], json!("chat"));
        // No project in the chat: nothing to continue.
        let lone = json!({"messages": [{"role": "user", "content": current}]});
        let mut alone = json!({"route": "chat"}).as_object().unwrap().clone();
        rescue_project_command(&mut alone, &lone, current, &Routes::new());
        assert_eq!(alone["route"], json!("chat"));
    }

    /// The routing sets (bench/routing, 376 cases): the rule never fires on a case expected as chat,
    /// command or file (measured 2026-11-01: 0 of 175, 0 of 28, 0 of 46; 3 of 127 develop).
    #[test]
    fn the_rule_never_fires_on_a_routing_case_that_is_not_a_project() {
        let wrong: Vec<String> = routing_cases().into_iter().filter(|(_, _, e, fires)| *fires && e != "develop").map(|(s, id, e, _)| format!("{s}/{id} ({e})")).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    #[ignore]
    fn routing_set_measure() {
        let cases = routing_cases();
        let mut by: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
        for (_, _, expected, fires) in &cases {
            let e = by.entry(expected.clone()).or_default();
            e.0 += 1;
            if *fires { e.1 += 1; }
        }
        println!("MEASURE {} cases: {by:?}", cases.len());
        for (set, id, expected, fires) in &cases {
            if *fires { println!("FIRES {set} {id} expected={expected}"); }
        }
    }
}

#[cfg(test)]
mod semantic_tests;
