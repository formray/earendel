//! Earendel as an MCP server inside the signed host binary (`earendel-host mcp`), for agents
//! and apps such as Claude Desktop, Claude Code, Cursor and Hermes Agent.
//!
//! ```text
//! earendel-host mcp                          # MCP over stdio (newline-delimited JSON-RPC 2.0)
//! earendel-host mcp --http 127.0.0.1:47330   # streamable HTTP, loopback only (external::mcp_http)
//! ```
//!
//! Two kinds of tools. The build tools below run the developer job in this process. The Arc
//! tools (`external::mcp_tools`: chat with the model choice, documents, projects, artifacts,
//! routines, agents, stop) go through the running app with a per-client token the person
//! approves in the app the first time the client connects (`external::clients`); until then they
//! answer with what to approve. Snippets for each client: docs/external-clients.md.
//!
//! Two tools, because a verified build takes tens of minutes and MCP clients time out tool calls:
//! `start_build` starts the same developer job the app and Arc Bench run (brief, tool loop,
//! acceptance by execution, mandatory checks, review) in a fresh project folder and returns at
//! once; `build_status` reports progress and, at the end, whether the host accepted the program.
//! `ok` is true only when Earendel's own checks accepted it; the caller's opinion never counts.
//! One build at a time (one model job per Mac, AGENTS.md); a second start is refused, not queued.
//!
//! Environment: EARENDEL_MCP_MODEL (default Heavy), EARENDEL_PROJECTS_DIR (as the app).
//! No network beyond the local Ollama the job already uses; no tool accepts a path from the caller.
//!
//! Parity with the Python server: the same bytes on stdout for the same input lines (Python's
//! `json.loads` through `pyobj::loads_units`, `json.dumps` with `ensure_ascii` through `jobs_py`,
//! `str()`/`repr()` of the caller's values, the same key order), the same folder names and the
//! same one-build rule. Malformed lines get JSON-RPC errors (-32700, -32600, -32602, -32601) and
//! any other failure in a handler -32603 `internal error: <type>`; the server stays up. Only a
//! failing stdin read or stdout write ends it ([`Fatal`], status 1).
//!
//! The job runs in-process ([`JobRunner`]: `earendel_job::job_runner::run`, the Rust developer
//! job). Differential runs replace it with [`CommandRunner`] (`EARENDEL_MCP_RUNNER`, honoured only
//! under `EARENDEL_TEST_ISOLATION=1`), which `tests/rust_port/mcp/` gives the same fake job as the
//! Python server.

use crate::resident_model::io as rio;
use earendel_core::developer_context::pyobj;
use earendel_core::developer_contract::Contract;
use earendel_job::jobs_py as py;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const PROTOCOL: &str = "2025-06-18";
/// Protocol revisions this server speaks, newest first; `initialize` answers the client's own
/// revision when it is one of these, else the newest. (2026-07-28 drops `initialize`; its
/// clients fall back to these revisions, see docs/external-clients.md.)
pub const SUPPORTED: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

/// The revision `initialize` answers for the client's `protocolVersion`: its own when supported,
/// [`PROTOCOL`] when it names none (as before), the newest for an unknown one.
pub fn negotiate(requested: Option<&str>) -> &'static str {
    match requested {
        None => PROTOCOL,
        Some(v) => SUPPORTED.iter().copied().find(|s| *s == v).unwrap_or(SUPPORTED[0]),
    }
}
pub const LANGUAGES: [&str; 3] = ["python", "rust", "node"];
pub const DEFAULT_MODEL: &str = "qwen3.6:35b-coding";
pub const MAX_REQUEST: usize = 20_000;
pub const PROGRESS_LINES: usize = 20;

/// `TOOLS`, in the Python literal's key order.
pub fn tools() -> Value {
    json!([
        {"name": "start_build",
         "description": "Ask Earendel to build a small program on this Mac and verify it for real: it builds, runs and tests the program and reviews it against the request with a local model, offline. Returns a build_id at once; poll build_status. Takes 10-60 minutes. One build at a time.",
         "inputSchema": {"type": "object", "additionalProperties": false, "required": ["request", "language"],
                         "properties": {
                             "request": {"type": "string", "description": "The full request, as a person would write it."},
                             "language": {"type": "string", "enum": LANGUAGES},
                             "name": {"type": "string", "description": "Optional short project name."}}}},
        {"name": "build_status",
         "description": "Progress of a build started with start_build. When state is \"done\", ok is true only if Earendel's host checks and review accepted the program; reason says why not.",
         "inputSchema": {"type": "object", "additionalProperties": false, "required": ["build_id"],
                         "properties": {"build_id": {"type": "string"}}}}
    ])
}

// ---------------------------------------------------------------------------------------------
// Python semantics

/// An exception the Python handler does not catch: the process prints it and exits 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fatal {
    pub kind: String,
    pub message: String,
}

impl Fatal {
    fn new(kind: &str, message: impl Into<String>) -> Fatal {
        Fatal { kind: kind.into(), message: message.into() }
    }
}

/// What `_call` turns into a tool error (ValueError, RuntimeError) or lets through.
#[derive(Debug)]
enum CallErr {
    Tool(Value),
    Fatal(Fatal),
}

impl From<Fatal> for CallErr {
    fn from(f: Fatal) -> CallErr {
        CallErr::Fatal(f)
    }
}

/// A plain JSON object (`isinstance(v, dict)` for what `json.loads` returns).
fn as_dict(v: &Value) -> Option<&Map<String, Value>> {
    match v {
        Value::Object(map) if pyobj::kind(v).is_none() => Some(map),
        _ => None,
    }
}

/// `v.get(key)` on a value that must be a dict; AttributeError otherwise.
fn dict_get<'a>(v: &'a Value, key: &str) -> Result<&'a Value, Fatal> {
    static NONE: Value = Value::Null;
    match as_dict(v) {
        Some(map) => Ok(map.get(key).unwrap_or(&NONE)),
        None => Err(Fatal::new("AttributeError", format!("'{}' object has no attribute 'get'", pyobj::type_name(v)))),
    }
}

/// `str(v)` as code points.
fn str_units(v: &Value) -> Vec<u32> {
    pyobj::str_units(v)
}

/// A Python str value from code points (tagged when it holds lone surrogates).
fn units_value(units: Vec<u32>) -> Value {
    pyobj::units_value(units)
}

fn text_units(s: &str) -> Vec<u32> {
    s.chars().map(|c| c as u32).collect()
}

/// `repr(str)` for code points, with CPython's `str.isprintable` (Unicode 15.0 tables).
pub fn repr_str(units: &[u32]) -> String {
    let has_single = units.contains(&('\'' as u32));
    let has_double = units.contains(&('"' as u32));
    let quote = if has_single && !has_double { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for &u in units {
        match char::from_u32(u) {
            Some(c) if c == quote || c == '\\' => {
                out.push('\\');
                out.push(c);
            }
            Some('\t') => out.push_str("\\t"),
            Some('\n') => out.push_str("\\n"),
            Some('\r') => out.push_str("\\r"),
            Some(c) if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            Some(c) if (c as u32) < 0x7f => out.push(c),
            Some(c) if pycompat::text::is_printable(c) => out.push(c),
            _ if u < 0x100 => out.push_str(&format!("\\x{u:02x}")),
            _ if u < 0x10000 => out.push_str(&format!("\\u{u:04x}")),
            _ => out.push_str(&format!("\\U{u:08x}")),
        }
    }
    out.push(quote);
    out
}

/// `text[:n]` on code points.
fn head(units: &[u32], n: usize) -> Vec<u32> {
    units[..units.len().min(n)].to_vec()
}

/// `str(Path(text))`: pathlib's lexical normalisation on POSIX.
pub fn py_path(text: &str) -> String {
    let prefix = if text.starts_with("//") && !text.starts_with("///") {
        "//"
    } else if text.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<&str> = text.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    let joined = format!("{prefix}{}", parts.join("/"));
    if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// `str(Path(base) / name)` for a normalised `base` and a single-part `name`.
pub fn py_join(base: &str, name: &str) -> String {
    if base == "." {
        name.into()
    } else if base.ends_with('/') {
        format!("{base}{name}")
    } else {
        format!("{base}/{name}")
    }
}

/// `round(x, 1)`.
fn round1(x: f64) -> f64 {
    format!("{x:.1}").parse().unwrap_or(x)
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

// ---------------------------------------------------------------------------------------------
// Folders

/// `projects_root()`.
pub fn projects_root() -> String {
    let base = match std::env::var("EARENDEL_PROJECTS_DIR") {
        Ok(dir) => dir,
        Err(_) => py_join(&py_path(&rio::support_dir().to_string_lossy()), "Projects"),
    };
    py_join(&py_path(&base), "mcp")
}

/// `_slug(text)`: `re.sub(r'[^a-z0-9]+', '-', text.lower()).strip('-')[:40] or 'program'`.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in pycompat::text::lower(text).chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            gap = false;
        } else if !gap {
            out.push('-');
            gap = true;
        }
    }
    let out: String = out.trim_matches('-').chars().take(40).collect();
    if out.is_empty() {
        "program".into()
    } else {
        out
    }
}

/// `Path.mkdir(parents=True)` (exist_ok False), with the OSError Python raises.
fn mkdir_parents(path: &Path) -> Result<(), Fatal> {
    let os = |e: std::io::Error| {
        let kind = match e.kind() {
            std::io::ErrorKind::AlreadyExists => "FileExistsError",
            std::io::ErrorKind::PermissionDenied => "PermissionError",
            std::io::ErrorKind::NotFound => "FileNotFoundError",
            _ => "OSError",
        };
        let errno = e.raw_os_error().unwrap_or(0);
        let message = format!("[Errno {errno}] {}: {}", strerror(errno), repr_str(&text_units(&path.to_string_lossy())));
        Fatal::new(kind, message)
    };
    match std::fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).map_err(os)?;
            }
            std::fs::create_dir(path).map_err(os)
        }
        Err(e) => Err(os(e)),
    }
}

fn strerror(errno: i32) -> String {
    // SAFETY: strerror returns a pointer to a static, NUL-terminated message.
    let text = unsafe { std::ffi::CStr::from_ptr(libc::strerror(errno)) };
    text.to_string_lossy().into_owned()
}

/// `sorted(str(p.relative_to(project)) for p in project.rglob('*') if p.is_file() and no part
/// starts with '.' or is build/target)[:50]`. Like 3.12's `rglob`, symlinked folders are listed
/// but not entered; `is_file()` follows links.
pub fn project_files(project: &Path) -> Vec<String> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let relative = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let hidden = name.starts_with('.') || name == "build" || name == "target";
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                if !hidden {
                    walk(&path, &relative, out);
                }
            } else if !hidden && path.is_file() {
                out.push(relative);
            }
        }
    }
    let mut out = Vec::new();
    walk(project, "", &mut out);
    out.sort();
    out.truncate(50);
    out
}

// ---------------------------------------------------------------------------------------------
// Builds

/// `progress(text)`: the job's notifications, as `str(text)`.
pub type Progress = Arc<dyn Fn(String) + Send + Sync>;

/// What the runner returns (`result`, a dict) or raises (`type(error).__name__`, `str(error)`).
pub type JobOutcome = Result<Value, (String, String)>;

/// `runner(request, language, project, model, progress)`.
pub trait Runner: Send + Sync {
    fn run(&self, request: &str, language: &str, project: &Path, model: &str, progress: Progress) -> JobOutcome;

    /// `run`, stopped when `stop` is set (the job's own cancellation event, as the app's stop
    /// sets it). A runner that cannot be stopped runs to its end.
    fn run_until(&self, request: &str, language: &str, project: &Path, model: &str, progress: Progress, stop: earendel_sandbox::exec::Event) -> JobOutcome {
        let _ = stop;
        self.run(request, language, project, model, progress)
    }
}

#[derive(Debug, Clone)]
struct Build {
    state: &'static str,
    project: String,
    language: String,
    progress: Vec<String>,
    started: f64,
    ok: Value,
    reason: Value,
    minutes: Option<f64>,
}

/// Background builds, one at a time.
pub struct Builds {
    runner: Arc<dyn Runner>,
    root: Option<String>,
    model: String,
    builds: Arc<Mutex<HashMap<String, Build>>>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
}

impl Builds {
    pub fn new(runner: Arc<dyn Runner>, root: Option<&str>, model: Option<&str>) -> Builds {
        let model = match model.filter(|m| !m.is_empty()) {
            Some(m) => m.to_string(),
            None => std::env::var("EARENDEL_MCP_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into()),
        };
        Builds {
            runner,
            root: root.map(py_path),
            model,
            builds: Arc::new(Mutex::new(HashMap::new())),
            threads: Mutex::new(Vec::new()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Build>> {
        self.builds.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `start(request, language, name)`; `name` is `args.get('name') or ''`.
    fn start(&self, request: &Value, language: &Value, name: &Value) -> Result<String, CallErr> {
        let request_text = match pyobj::py_str(request) {
            Some(s) => {
                let units = s.units();
                let blank = units.iter().all(|&u| char::from_u32(u).is_some_and(pycompat::text::is_space));
                if blank || units.len() > MAX_REQUEST {
                    None
                } else {
                    Some(s.lossy())
                }
            }
            None => None,
        };
        let Some(request_text) = request_text else {
            return Err(CallErr::Tool(json!(format!("request must be non-empty text of at most {MAX_REQUEST} characters"))));
        };
        let language = match language.as_str().filter(|l| LANGUAGES.contains(l)) {
            Some(l) => l.to_string(),
            None => return Err(CallErr::Tool(json!(format!("language must be one of {}", LANGUAGES.join(", "))))),
        };
        let (build_id, project) = {
            let mut builds = self.lock();
            if builds.values().any(|b| b.state == "running") {
                return Err(CallErr::Tool(json!("another build is running; one model job at a time on this Mac")));
            }
            let build_id: String = rio::uuid4_hex().chars().take(12).collect();
            let source = if py::truthy(name) { name } else { request };
            let Some(text) = pyobj::py_str(source) else {
                return Err(Fatal::new("AttributeError", format!("'{}' object has no attribute 'lower'", pyobj::type_name(source))).into());
            };
            let root = self.root.clone().unwrap_or_else(projects_root);
            if rio::test_isolation() && rio::in_real_support(Path::new(&root)) {
                return Err(Fatal::new("PermissionError", format!("test isolation: refusing the real Earendel support folder ({root})")).into());
            }
            let project = py_join(&root, &format!("{}-{build_id}", slug(&text.lossy())));
            mkdir_parents(Path::new(&project))?;
            let build = Build {
                state: "running",
                project: project.clone(),
                language: language.clone(),
                progress: Vec::new(),
                started: now(),
                ok: Value::Null,
                reason: Value::Null,
                minutes: None,
            };
            builds.insert(build_id.clone(), build);
            (build_id, project)
        };
        let (runner, builds, model, id) = (self.runner.clone(), self.builds.clone(), self.model.clone(), build_id.clone());
        let handle = std::thread::spawn(move || run_build(runner, builds, id, request_text, language, PathBuf::from(project), model));
        self.threads.lock().unwrap_or_else(|e| e.into_inner()).push(handle);
        Ok(build_id)
    }

    /// `status(build_id)`.
    fn status(&self, build_id: &Value) -> Result<Value, CallErr> {
        if matches!(build_id, Value::Array(_)) || as_dict(build_id).is_some() {
            return Err(Fatal::new("TypeError", format!("unhashable type: '{}'", pyobj::type_name(build_id))).into());
        }
        let build = match build_id.as_str() {
            Some(id) => self.lock().get(id).cloned(),
            None => None,
        };
        let Some(build) = build else {
            return Err(CallErr::Tool(json!(format!("unknown build_id: {}", repr_str(&head(&str_units(build_id), 40))))));
        };
        let mut report = Map::new();
        report.insert("state".into(), json!(build.state));
        report.insert("project".into(), json!(build.project));
        report.insert("language".into(), json!(build.language));
        report.insert("progress".into(), json!(build.progress));
        report.insert("ok".into(), build.ok.clone());
        report.insert("reason".into(), build.reason.clone());
        if let Some(minutes) = build.minutes {
            report.insert("minutes".into(), pycompat::json::float(minutes));
        }
        let project = Path::new(&build.project);
        if build.state == "done" && project.is_dir() {
            report.insert("files".into(), json!(project_files(project)));
        }
        Ok(Value::Object(report))
    }

    /// Waits for every build thread (tests).
    pub fn join(&self) {
        let threads: Vec<_> = std::mem::take(&mut *self.threads.lock().unwrap_or_else(|e| e.into_inner()));
        for t in threads {
            let _ = t.join();
        }
    }
}

/// `_run`: the job's own failure is reported, never raised to the client.
fn run_build(runner: Arc<dyn Runner>, builds: Arc<Mutex<HashMap<String, Build>>>, id: String, request: String, language: String, project: PathBuf, model: String) {
    let progress: Progress = {
        let (builds, id) = (builds.clone(), id.clone());
        Arc::new(move |text: String| {
            let line: String = text.chars().take(300).collect();
            let mut all = builds.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(build) = all.get_mut(&id) {
                build.progress.push(line);
                let extra = build.progress.len().saturating_sub(PROGRESS_LINES);
                build.progress.drain(..extra);
            }
        })
    };
    let (ok, reason) = match runner.run(&request, &language, &project, &model, progress) {
        Ok(result) => match as_dict(&result) {
            Some(map) => (map.get("ok").is_some_and(py::truthy), map.get("reason").cloned().unwrap_or(Value::Null)),
            None => (false, json!(format!("AttributeError: '{}' object has no attribute 'get'", pyobj::type_name(&result)).chars().take(300).collect::<String>())),
        },
        Err((kind, message)) => {
            let units = text_units(&format!("{kind}: {message}"));
            (false, units_value(head(&units, 300)))
        }
    };
    let mut all = builds.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(build) = all.get_mut(&id) {
        build.state = "done";
        build.ok = json!(ok);
        build.reason = if ok {
            Value::Null
        } else if py::truthy(&reason) {
            reason
        } else {
            json!("not accepted")
        };
        build.minutes = Some(round1((now() - build.started) / 60.0));
    }
}

// ---------------------------------------------------------------------------------------------
// Server

/// Connects the Arc tools for a client name (stdio: the name from `initialize`).
pub type Connect = Box<dyn Fn(&str) -> Result<crate::external::mcp_tools::ArcTools, String> + Send + Sync>;

/// MCP JSON-RPC handler; `handle` returns the response, or None for notifications.
pub struct Server {
    pub builds: Builds,
    /// How to reach the app for the Arc tools (`None`: build tools only).
    pub connect: Option<Connect>,
    arc: Mutex<Option<Arc<crate::external::mcp_tools::ArcTools>>>,
    client: Mutex<String>,
    /// The client name was given on the command line (`--name`): `initialize` does not change it.
    named: bool,
}

fn result(ident: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": ident, "result": result})
}

impl Server {
    pub fn new(builds: Builds) -> Server {
        Server { builds, connect: None, arc: Mutex::new(None), client: Mutex::new("MCP client".into()), named: false }
    }

    pub fn with_connect(mut self, connect: Connect) -> Server {
        self.connect = Some(connect);
        self
    }

    /// Pairs under `name` (the one given to `mcp pair --name`), whatever the client calls itself.
    pub fn named(mut self, name: String) -> Server {
        self.client = Mutex::new(name);
        self.named = true;
        self
    }

    /// The Arc tools of this stdio session, connected on first use.
    fn stdio_arc(&self) -> Result<Arc<crate::external::mcp_tools::ArcTools>, String> {
        let mut arc = self.arc.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tools) = arc.as_ref() {
            return Ok(tools.clone());
        }
        let connect = self.connect.as_ref().ok_or("Arc tools are not available in this server")?;
        let name = self.client.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let tools = Arc::new(connect(&name)?);
        *arc = Some(tools.clone());
        Ok(tools)
    }

    /// `handle(message)`: never raises; a malformed request gets a JSON-RPC error and the server
    /// stays up (any other exception: -32603 with its type name).
    pub fn handle(&self, message: &Value) -> Option<Value> {
        self.handle_with(message, None)
    }

    /// `handle` with the Arc tools of one HTTP request (its client's token); stdio passes `None`
    /// and connects them itself.
    pub fn handle_with(&self, message: &Value, arc: Option<&crate::external::mcp_tools::ArcTools>) -> Option<Value> {
        match self.handle_inner(message, arc) {
            Ok(response) => response,
            Err(fatal) => {
                let ident = dict_get(message, "id").ok().filter(|v| valid_id(v)).cloned().unwrap_or(Value::Null);
                Some(error(&ident, -32603, &format!("internal error: {}", fatal.kind)))
            }
        }
    }

    fn handle_inner(&self, message: &Value, arc: Option<&crate::external::mcp_tools::ArcTools>) -> Result<Option<Value>, Fatal> {
        let method = dict_get(message, "method")?;
        let ident = dict_get(message, "id")?;
        if ident.is_null() {
            return Ok(None);
        }
        if !valid_id(ident) {
            return Ok(Some(error(&Value::Null, -32600, "id must be a string or an integer")));
        }
        let arc_listed = arc.is_some() || self.connect.is_some();
        let response = match method.as_str() {
            Some("initialize") => {
                let params = dict_get(message, "params").ok().cloned().unwrap_or(Value::Null);
                if let Some(name) = params.pointer("/clientInfo/name").and_then(Value::as_str).and_then(crate::external::clients::clean_name).filter(|_| !self.named) {
                    *self.client.lock().unwrap_or_else(|e| e.into_inner()) = name;
                }
                if arc.is_none() && self.connect.is_some() {
                    // Pair now, so the app asks the person while the client is starting; a refusal
                    // or a closed app is told by the first Arc tool instead.
                    let _ = self.stdio_arc();
                }
                let version = negotiate(params.get("protocolVersion").and_then(Value::as_str));
                result(ident, json!({"protocolVersion": version, "capabilities": {"tools": {"listChanged": false}},
                                     "serverInfo": {"name": "earendel", "title": "Earendel (Arc)", "version": env!("CARGO_PKG_VERSION")},
                                     "instructions": "Arc is Earendel's local assistant on this Mac: it runs open-weight models offline. Use chat for questions, ask_document for files, project_start to have a program built and verified (follow with project_status)."}))
            }
            Some("ping") => result(ident, json!({})),
            Some("tools/list") => {
                let mut all = tools().as_array().cloned().unwrap_or_default();
                if arc_listed {
                    all.extend(crate::external::mcp_tools::tools().as_array().cloned().unwrap_or_default());
                }
                result(ident, json!({"tools": all}))
            }
            Some("tools/call") => {
                let params = dict_get(message, "params")?;
                let shaped = as_dict(params).and_then(|map| {
                    let name = map.get("name").filter(|n| pyobj::py_str(n).is_some())?;
                    match map.get("arguments") {
                        None => Some((name, json!({}))),
                        Some(arguments) if as_dict(arguments).is_some() => Some((name, arguments.clone())),
                        Some(_) => None,
                    }
                });
                match shaped {
                    Some((name, arguments)) => result(ident, self.call(name, &arguments, arc)?),
                    None => error(ident, -32602, r#"params must be {"name": string, "arguments": object}"#),
                }
            }
            _ => error(ident, -32601, "unknown method"),
        };
        Ok(Some(response))
    }

    fn call(&self, name: &Value, args: &Value, arc: Option<&crate::external::mcp_tools::ArcTools>) -> Result<Value, Fatal> {
        let outcome: Result<Value, CallErr> = (|| match name.as_str() {
            Some("start_build") => {
                let strings = ["request", "language", "name"].iter().all(|key| as_dict(args).and_then(|m| m.get(*key)).is_none_or(|v| pyobj::py_str(v).is_some()));
                if !strings {
                    return Err(CallErr::Tool(json!("request, language and name must be strings")));
                }
                let request = dict_get(args, "request")?;
                let language = dict_get(args, "language")?;
                let given = dict_get(args, "name")?;
                let empty = json!("");
                let given = if py::truthy(given) { given } else { &empty };
                let build_id = self.builds.start(request, language, given)?;
                Ok(json!({"build_id": build_id, "state": "running", "next": "call build_status with this build_id every few minutes"}))
            }
            Some("build_status") => {
                let build_id = dict_get(args, "build_id")?;
                if pyobj::py_str(build_id).is_none() {
                    return Err(CallErr::Tool(json!("build_id must be a string")));
                }
                self.builds.status(build_id)
            }
            Some(arc_tool) if crate::external::mcp_tools::names().iter().any(|n| n == arc_tool) && (arc.is_some() || self.connect.is_some()) => {
                let outcome = match arc {
                    Some(tools) => tools.call(arc_tool, args),
                    None => self.stdio_arc().and_then(|tools| tools.call(arc_tool, args)),
                };
                outcome.map_err(|text| CallErr::Tool(json!(text)))
            }
            _ => {
                let mut text = text_units("unknown tool: ");
                text.extend(str_units(name));
                Err(CallErr::Tool(units_value(text)))
            }
        })();
        match outcome {
            Ok(payload) => {
                // json.dumps(payload, ensure_ascii=False): the payload holds only host-made text.
                let text = py::dumps_utf8(&payload).map_err(|e| Fatal::new(&e.type_name(), e.message()))?;
                Ok(json!({"content": [{"type": "text", "text": text}], "structuredContent": payload, "isError": false}))
            }
            Err(CallErr::Tool(text)) => Ok(json!({"content": [{"type": "text", "text": text}], "isError": true})),
            Err(CallErr::Fatal(f)) => Err(f),
        }
    }

    /// `serve(reader, writer)`: lines in as bytes, one ASCII-escaped JSON line out per request.
    pub fn serve(&self, reader: &mut dyn BufRead, writer: &mut dyn Write) -> Result<(), Fatal> {
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match reader.read_until(b'\n', &mut raw) {
                Ok(0) => return Ok(()),
                Ok(_) => {}
                Err(e) => return Err(Fatal::new("OSError", e.to_string())),
            }
            let parse_error = || Some(error(&Value::Null, -32700, "parse error"));
            let response = match std::str::from_utf8(&raw) {
                Err(_) => parse_error(),
                Ok(line) if pycompat::text::strip(line).is_empty() => continue,
                // bad JSON, too deep (RecursionError), too many digits (ValueError)
                Ok(line) => match pyobj::loads_units(&text_units(line), &pyobj::Loads::default()) {
                    Err(_) => parse_error(),
                    Ok(message) if as_dict(&message).is_some() => self.handle(&message),
                    Ok(_) => Some(error(&Value::Null, -32600, "request must be a JSON object")),
                },
            };
            if let Some(response) = response {
                let text = py::dumps_default(&response).map_err(|e| Fatal::new(&e.type_name(), e.message()))?;
                let written = writer.write_all(text.as_bytes()).and_then(|_| writer.write_all(b"\n")).and_then(|_| writer.flush());
                if let Err(e) = written {
                    return Err(Fatal::new("BrokenPipeError", e.to_string()));
                }
            }
        }
    }
}

/// `isinstance(ident, (str, int)) and not isinstance(ident, bool)`.
fn valid_id(ident: &Value) -> bool {
    pyobj::py_str(ident).is_some() || pyobj::is_int(ident)
}

fn error(ident: &Value, code: i64, text: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": ident, "error": {"code": code, "message": text}})
}

// ---------------------------------------------------------------------------------------------
// Runners

/// `run_developer_job`: the app's developer job on `request`, in this process (the route given
/// by the caller, as bench/run.py does; the job loop the app's settings select).
pub struct JobRunner;

/// The job's JSON lines (`earendel_job::job_runner::Out`): `notify` texts become progress.
struct NotifySink {
    buffer: Vec<u8>,
    progress: Progress,
}

impl Write for NotifySink {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buffer.extend_from_slice(data);
        while let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            if let Ok(event) = serde_json::from_slice::<Value>(&line) {
                if event.get("event").and_then(Value::as_str) == Some("notify") {
                    (self.progress)(py::str_of(event.get("text").unwrap_or(&Value::Null)));
                }
            }
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl JobRunner {
    /// `developer_settings.engine()` as `job_runner`'s loop name.
    pub(crate) fn loop_name() -> Result<&'static str, (String, String)> {
        use crate::resident_model::{io::Overrides, Config, Native, Resident};
        let exc = |e: rio::PyExc| (e.mro.first().cloned().unwrap_or_else(|| "Exception".into()), e.message.clone());
        let over = Overrides::none();
        let cfg = Config::from_env().map_err(exc)?;
        let resident = Resident { cfg, sys: &Native, over: &over };
        let engine = crate::developer_settings::engine(&resident).map_err(exc)?;
        Ok(if engine == "tools" { "tool" } else { "plan" })
    }
}

impl Runner for JobRunner {
    fn run(&self, request: &str, language: &str, project: &Path, model: &str, progress: Progress) -> JobOutcome {
        self.job(request, language, project, model, progress, None)
    }

    fn run_until(&self, request: &str, language: &str, project: &Path, model: &str, progress: Progress, stop: earendel_sandbox::exec::Event) -> JobOutcome {
        self.job(request, language, project, model, progress, Some(stop))
    }
}

fn rejected_request(contract: Option<Contract>) -> Option<Value> {
    let reason = match contract {
        Some(contract) if py::truthy(contract.as_value()) => contract.skill_error()?.clone(),
        _ => json!("request_not_selected"),
    };
    Some(json!({"ok": false, "reason": reason}))
}

impl JobRunner {
    fn job(&self, request: &str, language: &str, project: &Path, model: &str, progress: Progress, stop: Option<earendel_sandbox::exec::Event>) -> JobOutcome {
        use earendel_job::job_runner::{self as jr, Outcome};
        let task = json!({"language": language, "graphical": false, "desktop": false});
        // developer_request(body) with the route source 'mcp': the contract does not keep the
        // source (measured: same contract as source 'bench'), so job_runner's contract is this one.
        if let Some(reply) = rejected_request(jr::contract_for(&task, request).map(Contract::from)) {
            return Ok(reply);
        }
        let loop_name = Self::loop_name()?;
        let endpoint = jr::Endpoint::parse(&crate::chat_agent::ollama_url()).map_err(|e| ("ValueError".to_string(), e))?;
        let spec = jr::Spec {
            request: request.to_string(),
            task,
            model: model.to_string(),
            loop_name: loop_name.to_string(),
            project: project.to_path_buf(),
            python: crate::task_loop::state::host_python(),
            scripts_dir: crate::task_loop::app::scripts_dir(),
            endpoint,
            review_model: None,
            brief: true,
            shell: true,
            delegate: false,
            parallel: 1,
            migrate: None,
            max_turns: earendel_job::developer_tools::MAX_TURNS,
            trace: None,
            board_log: None,
            board: None,
            stop,
            chat: None,
            inbox: None,
            journal: false,
            // An editor's job runs at the person's terminal level, as the chats' jobs do.
            level: Some(crate::task_loop::project_server::terminal_level()),
            extras: Default::default(),
        };
        let out = jr::Out::to(Box::new(NotifySink { buffer: Vec::new(), progress }));
        match earendel_job::bridge::block_on(jr::run(&spec, &out)) {
            Outcome::Result { result, .. } => Ok(result),
            Outcome::Harness(message) => Ok(json!({"ok": false, "reason": message})),
            Outcome::Exception { kind, message, .. } => Err((kind, message)),
        }
    }
}

/// A job in another process, for differential runs: `argv` gets
/// `{"request", "language", "project", "model"}` on stdin and answers with JSON lines
/// (`{"event": "notify", "text"}`, then `{"event": "result", "result"}` or
/// `{"event": "exception", "type", "message"}`), as `tests/rust_port/mcp/python_server.py`'s
/// runner reads them for the Python server.
pub struct CommandRunner {
    pub argv: Vec<String>,
}

impl Runner for CommandRunner {
    fn run(&self, request: &str, language: &str, project: &Path, model: &str, progress: Progress) -> JobOutcome {
        use std::ffi::CString;
        use std::os::fd::AsFd;
        let fail = |m: String| ("OSError".to_string(), m);
        let spec = json!({"request": request, "language": language, "project": project.to_string_lossy(), "model": model});
        let args: Vec<CString> = self.argv.iter().map(|a| CString::new(a.as_str())).collect::<Result<_, _>>().map_err(|e| fail(e.to_string()))?;
        let envp: Vec<CString> = std::env::vars_os()
            .filter_map(|(k, v)| {
                let mut kv = k.into_encoded_bytes();
                kv.push(b'=');
                kv.extend(v.into_encoded_bytes());
                CString::new(kv).ok()
            })
            .collect();
        let path = args.first().cloned().ok_or_else(|| fail("empty EARENDEL_MCP_RUNNER".into()))?;
        let pipe = || -> Result<_, (String, String)> {
            let (r, w) = rustix::pipe::pipe().map_err(|e| fail(e.to_string()))?;
            for fd in [&r, &w] {
                rustix::io::fcntl_setfd(fd, rustix::io::FdFlags::CLOEXEC).map_err(|e| fail(e.to_string()))?;
            }
            Ok((r, w))
        };
        let (in_r, in_w) = pipe()?;
        let (out_r, out_w) = pipe()?;
        // SAFETY: descriptor 2 of this process, borrowed only for the spawn.
        let stderr = unsafe { std::os::fd::BorrowedFd::borrow_raw(2) };
        let pid = earendel_sandbox::ffi::spawn(&earendel_sandbox::ffi::Spawn {
            path: &path,
            argv: &args,
            envp: &envp,
            cwd: None,
            stdin: earendel_sandbox::ffi::Stdin::Fd(in_r.as_fd()),
            stdout: out_w.as_fd(),
            stderr,
            inherit: &[],
            new_session: false,
            limits: None,
        })
        .map_err(|e| fail(e.to_string()))?;
        drop(in_r);
        drop(out_w);
        {
            let mut stdin = std::fs::File::from(in_w);
            let _ = stdin.write_all(spec.to_string().as_bytes());
        }
        let mut final_line: Option<JobOutcome> = None;
        for line in std::io::BufReader::new(std::fs::File::from(out_r)).split(b'\n').map_while(Result::ok) {
            let Ok(event) = serde_json::from_slice::<Value>(&line) else { continue };
            match event.get("event").and_then(Value::as_str) {
                Some("notify") => progress(py::str_of(event.get("text").unwrap_or(&Value::Null))),
                Some("result") => final_line = Some(Ok(event.get("result").cloned().unwrap_or(Value::Null))),
                Some("exception") => {
                    let field = |k: &str| event.get(k).map(py::str_of).unwrap_or_default();
                    final_line = Some(Err((field("type"), field("message"))));
                }
                _ => {}
            }
        }
        let mut status = 0;
        // SAFETY: waits for the child spawned above; status is a valid out-pointer.
        unsafe { libc::waitpid(pid, &mut status, 0) };
        let code = if libc::WIFSIGNALED(status) { -libc::WTERMSIG(status) } else { libc::WEXITSTATUS(status) };
        final_line.unwrap_or_else(|| Err(("RuntimeError".into(), format!("job runner exited {code} without a result"))))
    }
}

// ---------------------------------------------------------------------------------------------
// Process

/// `earendel-host mcp [--root DIR] [--http 127.0.0.1:PORT] [--builds-only] [--name NAME]`.
/// `--name` pairs under that name (the token `mcp pair --name NAME` saved) instead of the name the
/// client gives in `initialize`. `--root` is the
/// folder the build folders go in (instead of `EARENDEL_PROJECTS_DIR/mcp`); `--http` serves
/// streamable HTTP on that loopback address instead of stdio; `--builds-only` leaves out the
/// Arc tools (no pairing with the app).
pub fn main_with(args: &[String]) -> i32 {
    let mut root = None;
    let mut http = None;
    let mut arc = true;
    let mut name = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--root" => root = rest.next().cloned(),
            "--http" => http = rest.next().cloned(),
            "--builds-only" => arc = false,
            "--name" => match rest.next().and_then(|n| crate::external::clients::clean_name(n)) {
                Some(n) => name = Some(n),
                None => {
                    eprintln!("earendel-host mcp: --name needs a client name");
                    return 2;
                }
            },
            other => {
                eprintln!("earendel-host mcp: unknown argument {other}");
                return 2;
            }
        }
    }
    let runner: Arc<dyn Runner> = match std::env::var("EARENDEL_MCP_RUNNER") {
        Ok(text) if rio::test_isolation() => match serde_json::from_str::<Vec<String>>(&text) {
            Ok(argv) if !argv.is_empty() => Arc::new(CommandRunner { argv }),
            _ => {
                eprintln!("earendel-host mcp: EARENDEL_MCP_RUNNER must be a JSON list of strings");
                return 2;
            }
        },
        Ok(_) => {
            eprintln!("earendel-host mcp: EARENDEL_MCP_RUNNER is honoured only under EARENDEL_TEST_ISOLATION=1; ignored");
            Arc::new(JobRunner)
        }
        Err(_) => Arc::new(JobRunner),
    };
    let mut server = Server::new(Builds::new(runner, root.as_deref(), None));
    if let Some(name) = name {
        server = server.named(name);
    }
    if let Some(addr) = http {
        return crate::external::mcp_http::main(server, &addr, arc);
    }
    // Under test isolation the server never pairs with a running app.
    if arc && !rio::test_isolation() {
        server = server.with_connect(Box::new(|client: &str| {
            use crate::external::backend::{host_addr, token_for, HostApi};
            let addr = host_addr()?;
            let token = token_for(addr, &crate::external::support_dir(), client, "mcp")?;
            Ok(crate::external::mcp_tools::ArcTools::new(Arc::new(HostApi { addr, token })))
        }));
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    match server.serve(&mut stdin.lock(), &mut stdout.lock()) {
        Ok(()) => 0,
        Err(fatal) => {
            eprintln!("Traceback (most recent call last):\n  File \"earendel-host mcp\"\n{}: {}", fatal.kind, fatal.message);
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Stands in for the developer job (tests/test_earendel_mcp.py `FakeJob`).
    struct Fake {
        result: JobOutcome,
        hold: Arc<(Mutex<bool>, std::sync::Condvar)>,
        calls: AtomicUsize,
    }

    impl Fake {
        fn new(result: JobOutcome, held: bool) -> Arc<Fake> {
            Arc::new(Fake { result, hold: Arc::new((Mutex::new(held), std::sync::Condvar::new())), calls: AtomicUsize::new(0) })
        }
        fn release(&self) {
            *self.hold.0.lock().unwrap() = false;
            self.hold.1.notify_all();
        }
    }

    impl Runner for Fake {
        fn run(&self, _request: &str, _language: &str, project: &Path, _model: &str, progress: Progress) -> JobOutcome {
            self.calls.fetch_add(1, Ordering::SeqCst);
            progress("brief written".into());
            std::fs::write(project.join("main.py"), "print(1)\n").unwrap();
            let mut held = self.hold.0.lock().unwrap();
            while *held {
                held = self.hold.1.wait(held).unwrap();
            }
            self.result.clone()
        }
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-mcp-{tag}-{}", rio::uuid4_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn line(server: &Server, input: &str) -> (String, Result<(), Fatal>) {
        let mut out = Vec::new();
        let done = server.serve(&mut input.as_bytes(), &mut out);
        (String::from_utf8(out).unwrap(), done)
    }

    #[test]
    fn contract_rejections_keep_the_original_reason_and_default() {
        let missing = Some(json!({"ok": false, "reason": "request_not_selected"}));
        assert_eq!(rejected_request(None), missing);
        for wire in [Value::Null, json!({}), json!([]), json!({(pyobj::PY): "tuple", "items": []})] {
            assert_eq!(rejected_request(Some(Contract::from(wire))), missing);
        }
        for error in [Value::Null, json!(false), json!(""), json!([]), json!({(pyobj::PY): "bytes", "hex": ""})] {
            assert_eq!(rejected_request(Some(Contract::from(json!({"skill_error": error})))), None);
        }
        for error in [json!("reason"), json!([1]), json!({(pyobj::PY): "bytes", "hex": "01"})] {
            assert_eq!(rejected_request(Some(Contract::from(json!({"skill_error": error})))), Some(json!({"ok": false, "reason": error})));
        }
        assert_eq!(rejected_request(Some(Contract::from(json!({(pyobj::PY): "dict", "items": [["k", 1]], "skill_error": true})))), None);
    }

    #[test]
    fn slug_and_paths_follow_python() {
        assert_eq!(slug("Somma CSV"), "somma-csv");
        assert_eq!(slug("!!!"), "program");
        assert_eq!(slug("Città dei Ñandú"), "citt-dei-and");
        assert_eq!(slug(&"ab ".repeat(30)).len(), 40);
        assert_eq!(py_path("//a//b/./c/"), "//a/b/c");
        assert_eq!(py_path("///a"), "/a");
        assert_eq!(py_path(""), ".");
        assert_eq!(py_join(".", "mcp"), "mcp");
        assert_eq!(py_join("/", "mcp"), "/mcp");
        assert_eq!(repr_str(&text_units("it's")), "\"it's\"");
        assert_eq!(repr_str(&[0xd800, 0x7f, 0xe9]), "'\\ud800\\x7fé'");
        assert_eq!(round1(0.04), 0.0);
    }

    #[test]
    fn a_build_reports_progress_then_the_verdict_and_one_runs_at_a_time() {
        let root = scratch("build");
        let fake = Fake::new(Ok(json!({"ok": true})), true);
        let server = Server::new(Builds::new(fake.clone(), Some(&root.to_string_lossy()), Some("m")));
        let start = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"start_build","arguments":{"request":"uno","language":"rust","name":"Somma CSV"}}}"#;
        let (out, done) = line(&server, &format!("{start}\n"));
        done.unwrap();
        let reply: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(reply["result"]["isError"], json!(false));
        let id = reply["result"]["structuredContent"]["build_id"].as_str().unwrap().to_string();
        let (out, _) = line(&server, &format!("{start}\n"));
        assert!(out.contains("one model job at a time"), "{out}");
        fake.release();
        server.builds.join();
        let status = server.builds.status(&json!(id)).map_err(|_| ()).unwrap();
        assert_eq!(status["ok"], json!(true));
        assert_eq!(status["files"], json!(["main.py"]));
        assert_eq!(status["progress"], json!(["brief written"]));
        assert!(status["project"].as_str().unwrap().ends_with(&format!("/somma-csv-{id}")));
        let keys: Vec<&String> = status.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["state", "project", "language", "progress", "ok", "reason", "minutes", "files"]);
        assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failures_crashes_and_bad_arguments() {
        let root = scratch("fail");
        for (result, reason) in [
            (Ok(json!({"ok": false, "reason": "turn_limit"})), json!("turn_limit")),
            (Ok(json!({"ok": false})), json!("not accepted")),
            (Err(("RuntimeError".to_string(), "engine down".to_string())), json!("RuntimeError: engine down")),
            (Ok(json!([1])), json!("AttributeError: 'list' object has no attribute 'get'")),
        ] {
            let builds = Builds::new(Fake::new(result, false), Some(&root.to_string_lossy()), Some("m"));
            let id = builds.start(&json!("x"), &json!("python"), &json!("")).map_err(|_| ()).unwrap();
            builds.join();
            let status = builds.status(&json!(id)).map_err(|_| ()).unwrap();
            assert_eq!((status["ok"].clone(), status["reason"].clone()), (json!(false), reason));
        }
        let fake = Fake::new(Ok(json!({"ok": true})), false);
        let server = Server::new(Builds::new(fake.clone(), Some(&root.to_string_lossy()), Some("m")));
        let input = [
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
            "not json",
            "   ",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"start_build","arguments":{"request":"","language":"python"}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"build_status","arguments":{"build_id":"nope"}}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"rm_rf"}}"#,
        ]
        .join("\n");
        let (out, done) = line(&server, &input);
        done.unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], r#"{"jsonrpc": "2.0", "id": 1, "result": {}}"#);
        assert_eq!(lines[1], r#"{"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}"#);
        assert_eq!(lines[2], r#"{"jsonrpc": "2.0", "id": 3, "error": {"code": -32601, "message": "unknown method"}}"#);
        assert!(lines[3].contains(r#""isError": true"#));
        assert!(lines[4].contains(r#"unknown build_id: 'nope'"#));
        assert!(lines[5].contains("unknown tool: rm_rf"));
        assert_eq!(lines.len(), 6);
        assert_eq!(fake.calls.load(Ordering::SeqCst), 0);
        let (out, done) = line(&server, "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":[1]}\n\u{ff}\n[1]\n{\"id\":true,\"method\":\"ping\"}\n{\"id\":\"\\ud800\",\"method\":\"x\"}\n{\"id\":2,\"method\":\"ping\"}\n");
        done.unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], r#"{"jsonrpc": "2.0", "id": 1, "error": {"code": -32602, "message": "params must be {\"name\": string, \"arguments\": object}"}}"#);
        assert_eq!(lines[1], r#"{"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}}"#);
        assert_eq!(lines[2], r#"{"jsonrpc": "2.0", "id": null, "error": {"code": -32600, "message": "request must be a JSON object"}}"#);
        assert_eq!(lines[3], r#"{"jsonrpc": "2.0", "id": null, "error": {"code": -32600, "message": "id must be a string or an integer"}}"#);
        assert_eq!(lines[4], r#"{"jsonrpc": "2.0", "id": "\ud800", "error": {"code": -32601, "message": "unknown method"}}"#);
        assert_eq!(lines[5], r#"{"jsonrpc": "2.0", "id": 2, "result": {}}"#);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn initialize_negotiates_the_revision_and_names_the_client() {
        let server = Server::new(Builds::new(Fake::new(Ok(json!({"ok": true})), false), Some("/tmp/x"), Some("m")));
        let init = |v: &str| server.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": v, "clientInfo": {"name": "Cursor"}}})).unwrap();
        assert_eq!(init("2025-06-18")["result"]["protocolVersion"], json!("2025-06-18"));
        assert_eq!(init("2024-11-05")["result"]["protocolVersion"], json!(SUPPORTED[0]));
        let bare = server.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})).unwrap();
        assert_eq!(bare["result"]["protocolVersion"], json!(PROTOCOL), "no version named: the revision it always answered");
        assert_eq!(*server.client.lock().unwrap(), "Cursor");
        // Without a connection to the app, only the build tools are listed.
        let listed = server.handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn arc_tools_reach_the_app_through_the_connection_and_explain_pairing() {
        use crate::external::backend::fake::{reply, rule, FakeHost};
        let host = Arc::new(FakeHost::new(vec![
            rule(|m, p, _| (m == "GET" && p == "/earendel/agents").then(|| reply(200, json!({"agents": [{"id": "a1"}]})))),
            rule(|m, p, _| (m == "GET" && p == "/earendel/artifacts").then(|| reply(401, json!({"reason": "client_not_approved", "detail": "Approva questo collegamento in Earendel."})))),
        ]));
        let named = Arc::new(Mutex::new(String::new()));
        let (h, n) = (host.clone(), named.clone());
        let server = Server::new(Builds::new(Fake::new(Ok(json!({"ok": true})), false), Some("/tmp/x"), Some("m"))).with_connect(Box::new(move |client: &str| {
            *n.lock().unwrap() = client.to_string();
            Ok(crate::external::mcp_tools::ArcTools::new(h.clone()))
        }));
        server.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "Claude Desktop"}}}));
        let listed = server.handle(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(&names[..2], ["start_build", "build_status"]);
        assert!(names.contains(&"chat") && names.contains(&"stop"));
        let call = |name: &str| server.handle(&json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": name, "arguments": {}}})).unwrap();
        let agents = call("agents_status");
        assert_eq!(agents["result"]["isError"], json!(false));
        assert_eq!(agents["result"]["structuredContent"]["agents"][0]["id"], json!("a1"));
        assert_eq!(*named.lock().unwrap(), "Claude Desktop", "the pairing uses the client's own name");
        let refused = call("list_artifacts");
        assert_eq!(refused["result"]["isError"], json!(true));
        assert!(refused["result"]["content"][0]["text"].as_str().unwrap().contains("Approva questo collegamento"));
    }

    #[test]
    fn a_named_server_pairs_under_the_name_from_mcp_pair() {
        use crate::external::backend::fake::FakeHost;
        let named = Arc::new(Mutex::new(String::new()));
        let n = named.clone();
        let server = Server::new(Builds::new(Fake::new(Ok(json!({"ok": true})), false), Some("/tmp/x"), Some("m")))
            .with_connect(Box::new(move |client: &str| {
                *n.lock().unwrap() = client.to_string();
                Ok(crate::external::mcp_tools::ArcTools::new(Arc::new(FakeHost::new(vec![]))))
            }))
            .named("Cursor".into());
        server.handle(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"clientInfo": {"name": "cursor-vscode"}}}));
        assert_eq!(*named.lock().unwrap(), "Cursor", "the saved pairing, not a second request under the client's own name");
    }

    #[test]
    fn tools_list_matches_the_python_schema_bytes() {
        let text = py::dumps_utf8(&tools()).unwrap();
        assert!(text.starts_with(r#"[{"name": "start_build", "description": "Ask Earendel"#));
        assert!(text.contains(r#""enum": ["python", "rust", "node"]"#));
    }
}
