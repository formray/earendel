//! `earendel-job-runner`: one developer job with the real Rust pieces, as `bench/run.py`'s
//! `run_job` runs it on the Python host (seam S3 exit, bench parity).
//!
//! What `run_job` and the Python path it calls do, in order, and where each step lives here:
//! - `routed_body` + `developer_intent.developer_request` → [`contract_for`] (Rust
//!   `developer_intent`, the route from task.json, never a model);
//! - `job_class_for` → `developer_runtime.developer_job_class` with the engine forced to the bench
//!   loop → [`JobClass::select`]; `developer_runtime.review_model` → [`review_model`] (Heavy when
//!   `/api/tags` lists it), both ported here because `developer_runtime` is not ported yet;
//! - `Workspace(project)` + `admission()` + the prerequisite check → [`RustWs`] over the Rust
//!   `earendel_sandbox::Workspace` with the Rust copied-data store (`WorkspaceStore`, the
//!   `earendel-migrate` runner next to this binary);
//! - `job_class(workspace, contract, model, notify=notify)` and `job.run()` → [`run`], with the
//!   production defaults the Python class gets (`chat=chat_turn`, `reviewer=generate_review`, the
//!   brief and review v2 through `chat_turn`) as Rust callables on one configurable
//!   Ollama endpoint ([`Endpoint`]). The Python code hard-codes port 11434 in those defaults; the
//!   runner takes the endpoint from `OLLAMA_URL` (the same variable `resident_model` reads) so
//!   tests can point it at a fake server.
//!
//! Output: JSON lines on stdout ([`Out`]): `log`, `notify`, `progress`, then one `result`,
//! `harness_error` or `exception` line. Values keep the bridge's `pyobj` tags (tuples, bytes,
//! non-finite floats), so the Python wrapper rebuilds the exact Python values `run_job` returns.
//!
//! Not supported (bench tasks never need them): migration and read-only verification contracts
//! (the plan engine's copied-data stage/promote path), chat-kind tasks (`run_chat_job`), and the
//! person's attached files (`bench/run.py` passes none to developer jobs).

use earendel_core::developer_contract::Field;
mod traced;
pub use traced::Traced;

use crate::developer_job::{ClassAttrs, Host, Job, Kind, Transport};
use crate::developer_jobs::JobsConfig;
use crate::pyshared::Fut;
use crate::developer_tools::ToolsConfig;
use crate::jobs_host::{monotonic, Callable, Cancel, JobError, Scope, Workspace, JR};
use crate::jobs_py::{self as py, s};
use earendel_core::developer_context::{pyobj, WorkspaceLimits};
use earendel_sandbox::exec::Event;
use earendel_sandbox::observe::Number;
use earendel_sandbox::runs::{Argv, Identity, Input};
use earendel_sandbox::workspace::{Error as WsError, HostConfig};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// `heavy_model.MODEL` (`resident_model.CHAT_MODELS[2]`).
pub const HEAVY_MODEL: &str = "qwen3.6:35b-coding";
/// `bench/run.py` `REQUIRED_TOOLS`.
pub const REQUIRED_TOOLS: [(&str, &[&str]); 4] = [("rust", &["rustc", "clang"]), ("python", &["python"]), ("node", &["node"]), ("shell", &[])];

// ---------------------------------------------------------------------------------------------
// Output

/// The JSON-lines channel to the wrapper (stdout).
pub struct Out(Mutex<Box<dyn Write + Send>>);

impl Out {
    pub fn stdout() -> Out {
        Out(Mutex::new(Box::new(std::io::stdout())))
    }
    pub fn to(writer: Box<dyn Write + Send>) -> Out {
        Out(Mutex::new(writer))
    }
    pub fn send(&self, value: &Value) {
        let mut out = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(out, "{value}");
        let _ = out.flush();
    }
}

// ---------------------------------------------------------------------------------------------
// The run's inputs

/// The loopback Ollama endpoint every model call of the job uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub url: String,
    pub port: u16,
}

impl Endpoint {
    /// `http://127.0.0.1:<port>` or `http://localhost:<port>`: the Rust transport (like the Python
    /// one) only ever connects to 127.0.0.1.
    pub fn parse(url: &str) -> Result<Endpoint, String> {
        let url = url.trim_end_matches('/');
        let rest = url.strip_prefix("http://").ok_or_else(|| format!("OLLAMA_URL must be http://127.0.0.1:<port>, got {url}"))?;
        let (host, port) = match rest.rsplit_once(':') {
            Some((host, port)) => (host, port.parse::<u16>().map_err(|_| format!("OLLAMA_URL port is not a number: {url}"))?),
            None => (rest, 80),
        };
        if host != "127.0.0.1" && host != "localhost" {
            return Err(format!("OLLAMA_URL must be loopback (127.0.0.1 or localhost), got {url}"));
        }
        Ok(Endpoint { url: url.to_string(), port })
    }
}

/// One job, as `run_job(task, request, model, loop, project, evidence, log)` receives it.
#[derive(Debug, Clone)]
pub struct Spec {
    pub request: String,
    /// The task.json fields `routed_body` reads: `language`, `graphical`, `desktop`.
    pub task: Value,
    pub model: String,
    /// `plan` or `tool`.
    pub loop_name: String,
    pub project: PathBuf,
    pub python: String,
    pub scripts_dir: PathBuf,
    pub endpoint: Endpoint,
    /// `--review-model` (`bench/run.py REVIEW_MODEL`), else the app's choice.
    pub review_model: Option<String>,
    pub brief: bool,
    pub shell: bool,
    /// `bench/run.py --delegate`: Arc may hand focused questions to subagents (off by default).
    pub delegate: bool,
    /// Builder parts that may work at once (developer_builder.rs; the app takes the engine's slots).
    pub parallel: usize,
    /// Write the Agenti board (what `/earendel/agents` serves) here once a second, as JSON lines.
    pub board_log: Option<PathBuf>,
    /// `earendel-migrate` (default: next to this binary).
    pub migrate: Option<PathBuf>,
    /// `EARENDEL_BRIEF_LANGUAGE` is read by the brief itself, from the environment.
    pub max_turns: i64,
    /// Parity tooling: log every workspace call here ([`Traced`]).
    pub trace: Option<PathBuf>,
    /// A stop from outside the job (an editor's Stop through `earendel-host acp`): the job's
    /// cancellation event, which every workspace call and tool watches and the app's stop sets for
    /// its own jobs. `None`: the job makes its own, as before.
    pub stop: Option<Event>,
    /// Journal the job as the app does (`.earendel/journal`, its starting snapshot, every command),
    /// so it can be reviewed and undone afterwards. Off for the bench.
    pub journal: bool,
}

impl Spec {
    /// From the wrapper's JSON object.
    pub fn from_json(v: &Value) -> Result<Spec, String> {
        let text = |key: &str| v[key].as_str().map(str::to_string).ok_or_else(|| format!("missing string field {key}"));
        let flag = |key: &str| v.get(key).map(py::truthy).unwrap_or(true);
        let url = match v["ollama_url"].as_str() {
            Some(u) => u.to_string(),
            None => std::env::var("OLLAMA_URL").unwrap_or_else(|_| earendel_address::url()),
        };
        Ok(Spec {
            request: text("request")?,
            task: v["task"].clone(),
            model: text("model")?,
            loop_name: v["loop"].as_str().unwrap_or("tool").to_string(),
            project: PathBuf::from(text("project")?),
            python: text("python")?,
            scripts_dir: PathBuf::from(text("scripts_dir")?),
            endpoint: Endpoint::parse(&url)?,
            review_model: v["review_model"].as_str().filter(|m| !m.is_empty()).map(str::to_string),
            brief: flag("brief"),
            shell: flag("shell"),
            delegate: v.get("delegate").map(py::truthy).unwrap_or(false),
            parallel: v["parallel"].as_u64().map(|n| n.clamp(1, 4) as usize).unwrap_or(1),
            board_log: v["board_log"].as_str().map(PathBuf::from),
            migrate: v["migrate"].as_str().map(PathBuf::from),
            max_turns: v["max_turns"].as_i64().unwrap_or(crate::developer_tools::MAX_TURNS),
            trace: v["trace"].as_str().map(PathBuf::from),
            stop: None,
            journal: v.get("journal").map(py::truthy).unwrap_or(false),
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Contract, job class, review model (bench/run.py + developer_runtime, ported for the runner)

/// `developer_request(routed_body(task, request))`: the route comes from task.json.
pub fn contract_for(task: &Value, request: &str) -> Option<Value> {
    use earendel_core::developer_intent as di;
    let mut body = Map::new();
    body.insert("user_message".into(), s(request));
    let current = di::current(&Value::Object(body.clone()));
    let flag = |key: &str| json!(task.get(key).map(py::truthy).unwrap_or(false));
    let route = py::dict(vec![
        ("route", s("develop")),
        ("runtime", task.get("language").cloned().unwrap_or(Value::Null)),
        ("graphical", flag("graphical")),
        ("desktop", flag("desktop")),
        ("file_format", s("")),
        ("task", s("")),
        ("source", s("bench")),
        ("text_sha256", s(&py::sha256_hex(current.as_bytes()))),
    ]);
    body.insert("earendel_route".into(), route);
    di::developer_request(&Value::Object(body), true, &di::Routes::new())
}

/// `developer_runtime.developer_job_class(contract)` with the app setting forced to the bench
/// loop, then the bench's brief and shell settings.
#[derive(Debug, Clone)]
pub struct JobClass {
    pub kind: Kind,
    pub attrs: ClassAttrs,
    pub name: &'static str,
}

impl JobClass {
    pub fn select(contract: &Value, loop_name: &str, review_model: Option<&str>, brief: bool, shell: bool) -> JobClass {
        let engine = if loop_name == "plan" { "plan" } else { "tools" };
        if engine != "tools" || py::get(contract, Field::NeedsMigration.name()) == &json!(true) || py::get(contract, Field::SourceReadonly.name()) == &json!(true) {
            return JobClass { kind: Kind::default(), attrs: ClassAttrs::default(), name: "DeveloperJob" };
        }
        Self::tools(review_model, brief, shell)
    }

    /// The tool loop's class (`select` past the plan engine's choice, and a project past its frame).
    pub fn tools(review_model: Option<&str>, brief: bool, shell: bool) -> JobClass {
        let attrs = ClassAttrs {
            brief_first: brief,
            shell,
            review_v2_model: review_model.map(s).unwrap_or(Value::Null),
            ..ClassAttrs::default()
        };
        JobClass { kind: Kind { tool_loop: true, review_v2: true }, attrs, name: "ToolLoopJobReviewV2" }
    }

    /// `getattr(job_class, 'review_v2_model', None)`.
    pub fn review_v2_model(&self) -> Option<String> {
        if self.kind.review_v2 {
            self.attrs.review_v2_model.as_str().map(str::to_string)
        } else {
            None
        }
    }
}

/// `developer_runtime.review_model()`: Heavy when Ollama lists it, else None (any error: None).
pub fn review_model(endpoint: &Endpoint) -> Option<String> {
    let reply = http_get_json(endpoint.port, "/api/tags").ok()?;
    let models = reply.get("models")?.as_array()?;
    models
        .iter()
        .any(|item| item.get("name").and_then(Value::as_str).is_some_and(|n| !n.is_empty() && n == HEAVY_MODEL))
        .then(|| HEAVY_MODEL.to_string())
}

/// A small blocking `GET` on 127.0.0.1 (`urllib.request.urlopen(url, timeout=5)`).
pub fn http_get_json(port: u16, path: &str) -> Result<Value, String> {
    use std::io::Read;
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(|e| e.to_string())?;
    let head = format!("GET {path} HTTP/1.1\r\nAccept-Encoding: identity\r\nHost: 127.0.0.1:{port}\r\nUser-Agent: {}\r\nConnection: close\r\n\r\n", crate::ollama::URLLIB_AGENT);
    stream.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    stream.take(64 * 1024 * 1024).read_to_end(&mut data).map_err(|e| e.to_string())?;
    let split = data.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no HTTP head")?;
    let head = String::from_utf8_lossy(&data[..split]).to_string();
    let mut body = data[split + 4..].to_vec();
    let status = head.split_whitespace().nth(1).unwrap_or("");
    if status != "200" {
        return Err(format!("HTTP {status}"));
    }
    if head.lines().any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked")) {
        body = dechunk(&body)?;
    }
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}

fn dechunk(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let line_end = data.windows(2).position(|w| w == b"\r\n").ok_or("bad chunk")?;
        let size_text = String::from_utf8_lossy(&data[..line_end]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16).map_err(|e| e.to_string())?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if data.len() < size + 2 {
            return Err("short chunk".into());
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size + 2..];
    }
}

/// The module constants the Python job reads (`developer_jobs`, `developer_tools`,
/// `developer_workspace`), as the jobs bridge receives them from Python.
pub fn configs(scripts_dir: &Path) -> (JobsConfig, ToolsConfig) {
    use earendel_sandbox::paths;
    let sorted = |items: &[&str]| {
        let mut v: Vec<String> = items.iter().map(|x| x.to_string()).collect();
        v.sort();
        v
    };
    let jobs = JobsConfig {
        ws: WorkspaceLimits {
            max_files: 128,
            max_file_bytes: earendel_sandbox::MAX_FILE_BYTES,
            max_source_bytes: 1024 * 1024,
            internal: sorted(paths::INTERNAL),
            secret_names: sorted(paths::SECRET_NAMES),
            secret_suffixes: sorted(paths::SECRET_SUFFIXES),
        },
        scripts_dir: scripts_dir.to_path_buf(),
        ..JobsConfig::default()
    };
    (jobs, ToolsConfig::default())
}

// ---------------------------------------------------------------------------------------------
// The Rust Workspace behind the job's Workspace trait

fn strerror(errno: i32) -> String {
    // SAFETY: strerror returns a pointer to a static, NUL-terminated message.
    let text = unsafe { std::ffi::CStr::from_ptr(libc::strerror(errno)) };
    text.to_string_lossy().into_owned()
}

/// The exception the Python workspace raises for the same failure.
pub fn ws_error(error: WsError) -> JobError {
    match error {
        WsError::Workspace(e) => JobError::raise("WorkspaceError", e.code()),
        WsError::Os(errno) => JobError::raise("OSError", format!("[Errno {errno}] {}", strerror(errno))),
        WsError::Data(code) => JobError::raise("DataError", code),
        WsError::Value => JobError::raise("ValueError", "embedded null byte"),
        WsError::Timeout => JobError::raise("TimeoutExpired", "Command 'helper' timed out after 0 seconds"),
        WsError::Aborted => JobError::cancelled(),
    }
}

/// The sandbox crate's helper tags (`$bytes`, `$tuple`, `$path`) as the job's `pyobj` values.
pub fn tags_to_py(v: Value) -> Value {
    match v {
        Value::Array(items) => Value::Array(items.into_iter().map(tags_to_py).collect()),
        Value::Object(map) => {
            if map.len() == 1 {
                let (key, inner) = map.iter().next().map(|(k, v)| (k.clone(), v.clone())).unwrap_or_default();
                match key.as_str() {
                    "$bytes" => {
                        let hex = inner.as_str().unwrap_or("");
                        let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect();
                        return py::bytes_value(&bytes);
                    }
                    "$tuple" => return py::tuple(inner.as_array().cloned().unwrap_or_default().into_iter().map(tags_to_py).collect()),
                    "$path" => return inner,
                    _ => {}
                }
            }
            Value::Object(map.into_iter().map(|(k, v)| (k, tags_to_py(v))).collect())
        }
        other => other,
    }
}

/// A path argument: a string, or `"\0"` (refused with `unsafe_path`, as Python's `_parts`).
fn path_arg(v: &Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| "\0".into())
}

/// `isinstance(x, (int, float))` as f64, NaN otherwise.
fn number(v: &Value) -> f64 {
    if v.is_boolean() {
        return if v == &json!(true) { 1.0 } else { 0.0 };
    }
    py::num(v).unwrap_or(f64::NAN)
}

fn input_arg(v: &Value) -> Input {
    match v {
        Value::Null => Input::None,
        other => py::bytes_of(other).map(Input::Bytes).unwrap_or(Input::Invalid),
    }
}

fn argv_arg(v: &Value) -> Argv {
    match py::items(v) {
        Some(items) if items.iter().all(Value::is_string) => Argv::Strings(items.iter().map(py::str_of).collect()),
        _ => Argv::Invalid,
    }
}

fn identity_value(identity: &Identity, profile: &Value, path: &Value) -> Value {
    let strings = |items: &[String]| items.iter().map(|x| s(x)).collect::<Vec<_>>();
    match identity {
        Identity::Raw => py::tuple(vec![profile.clone(), path.clone()]),
        Identity::Rust(p, commands) => py::tuple(vec![s(p), py::tuple(commands.iter().map(|c| py::tuple(strings(c))).collect())]),
        Identity::Python(p, path) => py::tuple(vec![s(p), s(path)]),
        Identity::Node(p, files) => py::tuple(vec![s(p), py::tuple(strings(files))]),
    }
}

/// `developer_workspace.Workspace(root)` in Rust, for the job.
pub struct RustWs {
    ws: Arc<Mutex<earendel_sandbox::Workspace>>,
    root: String,
    config: HostConfig,
    migrate: Option<PathBuf>,
    /// The job's cancellation event, as every workspace call receives it.
    cancel: Event,
    /// "strict", "protected", "ask" or "open" ([`RustWs::set_terminal`]).
    terminal: String,
}

impl RustWs {
    pub fn open(root: &Path, config: &HostConfig, migrate: Option<&Path>, cancel: Event) -> JR<RustWs> {
        RustWs::open_at(root, config, migrate, cancel, earendel_sandbox::terminal::DEFAULT_LEVEL)
    }

    /// [`RustWs::open`] with the terminal at `level` from the start ([`RustWs::set_terminal`]'s words).
    pub fn open_at(root: &Path, config: &HostConfig, migrate: Option<&Path>, cancel: Event, level: &str) -> JR<RustWs> {
        use earendel_sandbox::terminal::Terminal;
        let (name, terminal) = match level {
            "protected" | "ask" | "open" => (level, Terminal::of_setting(level)),
            _ => ("strict", Terminal::Strict),
        };
        let mut ws = earendel_sandbox::Workspace::new_at(root, config, terminal).map_err(ws_error)?;
        let runner = match migrate {
            Some(path) => Some(path.to_path_buf()),
            None => earendel_data::workspace_store::default_runner().ok(),
        };
        if let Some(runner) = &runner {
            ws.set_data_store_factory(earendel_data::workspace_store::WorkspaceStore::factory(runner.clone()));
        }
        let root = ws.root().to_string_lossy().into_owned();
        Ok(RustWs { ws: Arc::new(Mutex::new(ws)), root, config: config.clone(), migrate: runner, cancel, terminal: name.to_string() })
    }

    /// How open the job's terminal is, from the person's choice in Settings › Security:
    /// "open" (the default of a job in the app since 2026-11-29), "protected" or "ask" (protected,
    /// and what goes outside is asked), or "strict" (the fenced sandbox, which a test names).
    pub fn set_terminal(&mut self, level: &str) {
        use earendel_sandbox::terminal::Terminal;
        let (name, terminal) = match level {
            "protected" | "ask" | "open" => (level, Terminal::of_setting(level)),
            _ => ("strict", Terminal::Strict),
        };
        self.terminal = name.to_string();
        self.ws.lock().unwrap_or_else(|e| e.into_inner()).set_terminal(terminal);
    }

    /// The same workspace, watching `cancel` instead of the job's own event (the checks run at a Stop,
    /// when the job's event is already set).
    pub fn with_cancel(&self, cancel: Event) -> RustWs {
        RustWs { ws: self.ws.clone(), root: self.root.clone(), config: self.config.clone(), migrate: self.migrate.clone(), cancel, terminal: self.terminal.clone() }
    }

    fn with<T>(&self, f: impl FnOnce(&mut earendel_sandbox::Workspace) -> Result<T, WsError>) -> JR<T> {
        let mut ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut ws).map_err(ws_error)
    }

    /// A blocking workspace call off the job's event loop (Python: `asyncio.to_thread`).
    fn blocking<'a>(&'a self, f: impl FnOnce(&mut earendel_sandbox::Workspace) -> Result<Value, WsError> + Send + 'static) -> Fut<'a, JR<Value>> {
        let ws = self.ws.clone();
        Box::pin(async move {
            let joined = tokio::task::spawn_blocking(move || {
                let mut ws = ws.lock().unwrap_or_else(|e| e.into_inner());
                f(&mut ws)
            })
            .await;
            match joined {
                Ok(result) => result.map(tags_to_py).map_err(ws_error),
                Err(e) => Err(JobError::raise("RuntimeError", format!("workspace call failed: {e}"))),
            }
        })
    }

    /// `async admission()`.
    pub async fn admission(&self) -> JR<Value> {
        self.blocking(|ws| ws.admission()).await
    }

    fn event(&self, cancel: &Value) -> Option<Event> {
        (!cancel.is_null()).then(|| self.cancel.clone())
    }

    /// The sandbox workspace itself (the host's own calls on it: source export, Desktop copy).
    pub fn shared(&self) -> Arc<Mutex<earendel_sandbox::Workspace>> {
        self.ws.clone()
    }

}

impl RustWs {
    /// A `run_shell` on a [`earendel_sandbox::Workspace::command_runner`] twin, on a thread of its own
    /// ([`ShellRun`]); `idle_s`: the twin's idle stop (infinite: none). The twin keeps no verified
    /// artifacts of its own: when the run changed the project's sources, the job's workspace forgets
    /// what it built from the old ones, as a run on it does (review 2026-11-29: foreground commands
    /// now run on the twin too).
    fn start_run(&self, line: &str, timeout: f64, stdin: Option<Vec<u8>>, idle_s: f64) -> JR<Option<Arc<dyn crate::jobs_host::Background>>> {
        let live = earendel_sandbox::exec::LiveOutput::default();
        let (mut runner, state, before) = {
            let mut ws = self.ws.lock().unwrap_or_else(|e| e.into_inner());
            // The venv first, here (the job made it off its event loop already, so this is quick): on
            // the twin its run would publish its own ports as the command's.
            ws.prepare_background(line, Some(&self.cancel));
            (ws.command_runner(live.clone()), ws.state(), source_hashes(&ws))
        };
        runner.idle_stop_s = idle_s;
        let mut run = ShellRun { live, stop: earendel_sandbox::exec::Event::new(), result: Arc::new(Mutex::new(None)), ports: Vec::new() };
        let (stop, result, line, main) = (run.stop.clone(), run.result.clone(), line.to_string(), self.ws.clone());
        let input = stdin.map(Input::Bytes).unwrap_or(Input::None);
        std::thread::Builder::new()
            .name("earendel-background".into())
            .spawn(move || {
                let report = match runner.run_shell(Some(&line), Some(&stop), timeout, &input) {
                    Ok(report) => tags_to_py(report.to_json()),
                    Err(_) => serde_json::json!({"ok": false, "reason": "workspace_io_error", "exit_code": null, "stdout": "", "stderr": ""}),
                };
                *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(report);
                let mut ws = main.lock().unwrap_or_else(|e| e.into_inner());
                if source_hashes(&ws) != before {
                    ws.forget_built();
                }
            })
            .map_err(|e| JobError::raise("OSError", e.to_string()))?;
        // Its ports are leased on its thread right before it starts: the model needs them now.
        let asked = std::time::Instant::now();
        while asked.elapsed() < std::time::Duration::from_secs(5) {
            if let Some(ports) = state.background_ports() {
                run.ports = ports;
                break;
            }
            if run.result.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Ok(Some(Arc::new(run)))
    }
}

/// The project's sources and their hashes, to tell whether a run on the twin changed them.
fn source_hashes(ws: &earendel_sandbox::Workspace) -> Option<Vec<(String, String)>> {
    ws.sources().ok().map(|rows| rows.into_iter().map(|r| (r.path, r.sha256)).collect())
}

/// A `run_shell` on a [`earendel_sandbox::Workspace::command_runner`] twin, on a
/// thread of its own: the job's workspace lock is free while it runs.
struct ShellRun {
    live: earendel_sandbox::exec::LiveOutput,
    stop: earendel_sandbox::exec::Event,
    result: Arc<Mutex<Option<Value>>>,
    ports: Vec<u16>,
}

impl crate::jobs_host::Background for ShellRun {
    fn output_since(&self, from: usize) -> (String, usize, usize) {
        self.live.lock().unwrap_or_else(|e| e.into_inner()).since(from)
    }
    fn bytes_since(&self, from: usize) -> (Vec<u8>, usize, usize) {
        self.live.lock().unwrap_or_else(|e| e.into_inner()).bytes_since(from)
    }
    fn finished(&self) -> Option<Value> {
        self.result.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn stop(&self) {
        self.stop.set();
    }
    fn ports(&self) -> Vec<u16> {
        self.ports.clone()
    }
}

impl Workspace for RustWs {
    fn has(&self, _name: &str) -> bool {
        true
    }
    fn start_shell(&self, line: &str, timeout: f64, stdin: Option<Vec<u8>>) -> JR<Option<Arc<dyn crate::jobs_host::Background>>> {
        // A background command: no idle stop (a server waits for requests by design).
        self.start_run(line, timeout, stdin, f64::INFINITY)
    }
    fn start_shell_idle(&self, line: &str, timeout: f64, stdin: Option<Vec<u8>>, idle_s: f64) -> JR<Option<Arc<dyn crate::jobs_host::Background>>> {
        self.start_run(line, timeout, stdin, idle_s)
    }
    fn prepare_background<'a>(&'a self, line: &'a str) -> Fut<'a, JR<()>> {
        let (line, cancel) = (line.to_string(), self.cancel.clone());
        Box::pin(async move {
            self.blocking(move |ws| {
                ws.prepare_background(&line, Some(&cancel));
                Ok(Value::Null)
            })
            .await
            .map(|_| ())
        })
    }
    fn root(&self) -> JR<Option<String>> {
        Ok(Some(self.root.clone()))
    }
    fn list_files(&self) -> JR<Value> {
        self.with(|ws| ws.list_files()).map(|rows| Value::Array(rows.iter().map(|r| tags_to_py(r.to_json())).collect()))
    }
    fn read_file(&self, path: &Value) -> JR<Value> {
        self.with(|ws| ws.read_file(&path_arg(path))).map(Value::String)
    }
    fn write_file(&self, path: &Value, text: &Value) -> JR<()> {
        let Some(content) = text.as_str() else { return Err(JobError::raise("WorkspaceError", "invalid_text")) };
        self.with(|ws| ws.write_file(&path_arg(path), content)).map(|_| ())
    }
    fn rollback_file(&self, path: &Value) -> JR<()> {
        self.with(|ws| ws.rollback_file(&path_arg(path)))
    }
    fn delete_file(&self, path: &Value) -> JR<Value> {
        self.with(|ws| ws.delete_file(&path_arg(path))).map(tags_to_py)
    }
    fn read_output(&self, path: &Value, limit: usize) -> JR<Value> {
        self.with(|ws| ws.read_output(&path_arg(path), limit)).map(Value::String)
    }
    fn read_output_bytes(&self, path: &str, limit: usize) -> JR<Option<Vec<u8>>> {
        Ok(self.with(|ws| ws.read_output_bytes(path, limit)).ok())
    }
    fn parts(&self, path: &Value) -> JR<()> {
        earendel_sandbox::paths::parts(&path_arg(path), false).map(|_| ()).map_err(|e| JobError::raise("WorkspaceError", e.code()))
    }
    fn lock(&self) -> JR<()> {
        Ok(())
    }
    fn unlock(&self) -> JR<()> {
        Ok(())
    }
    /// Whether the project files are held now (a check, a command, an owned API); a background
    /// command alone does not hold them (`Workspace::writes_held`).
    fn running(&self) -> JR<bool> {
        Ok(self.ws.lock().unwrap_or_else(|e| e.into_inner()).writes_held())
    }
    fn prerequisites(&self) -> JR<Value> {
        self.with(|ws| Ok(ws.prerequisites().to_json())).map(tags_to_py)
    }
    fn commands(&self) -> JR<Value> {
        self.with(|ws| Ok(ws.commands())).map(tags_to_py)
    }
    fn check_identity(&self, profile: &Value, path: &Value) -> JR<Value> {
        match (profile.as_str(), path.as_str()) {
            (Some(p), Some(q)) => self.with(|ws| Ok(ws.check_identity(p, q))).map(|id| identity_value(&id, profile, path)),
            _ => Ok(identity_value(&Identity::Raw, profile, path)),
        }
    }
    fn run<'a>(&'a self, profile: Value, path: Value, cancel: Value, timeout: Value) -> Fut<'a, JR<Value>> {
        let event = self.event(&cancel);
        let (profile, path, timeout) = match (profile.as_str(), path.as_str()) {
            (Some(p), Some(q)) => (p.to_string(), q.to_string(), number(&timeout)),
            (_, q) => (String::new(), q.unwrap_or("").to_string(), f64::NAN),
        };
        self.blocking(move |ws| ws.run(&profile, &path, event.as_ref(), timeout).map(|r| r.to_json()))
    }
    fn run_command<'a>(&'a self, argv: Value, cancel: Option<Value>, timeout: Value, stdin: Option<Value>) -> Fut<'a, JR<Value>> {
        let event = cancel.as_ref().and_then(|c| self.event(c));
        let argv = argv_arg(&argv);
        let timeout = number(&timeout);
        let input = stdin.as_ref().map(input_arg).unwrap_or(Input::None);
        let limit = Some(earendel_sandbox::MAX_ARCHIVE_BYTES as i128);
        self.blocking(move |ws| ws.run_command(&argv, event.as_ref(), timeout, "", limit, &input).map(|r| r.to_json()))
    }
    fn run_command_in<'a>(&'a self, argv: Value, cancel: Option<Value>, timeout: Value, stdin: Option<Value>, cwd: String) -> Fut<'a, JR<Value>> {
        let event = cancel.as_ref().and_then(|c| self.event(c));
        let argv = argv_arg(&argv);
        let timeout = number(&timeout);
        let input = stdin.as_ref().map(input_arg).unwrap_or(Input::None);
        let limit = Some(earendel_sandbox::MAX_ARCHIVE_BYTES as i128);
        self.blocking(move |ws| ws.run_command(&argv, event.as_ref(), timeout, &cwd, limit, &input).map(|r| r.to_json()))
    }
    fn run_shell<'a>(&'a self, line: Value, cancel: Value, timeout: Value, stdin: Value) -> Fut<'a, JR<Value>> {
        let event = self.event(&cancel);
        let script = line.as_str().map(str::to_string);
        let timeout = number(&timeout);
        let input = input_arg(&stdin);
        self.blocking(move |ws| ws.run_shell(script.as_deref(), event.as_ref(), timeout, &input).map(|r| r.to_json()))
    }
    fn terminal(&self) -> String {
        self.terminal.clone()
    }
    fn run_shell_open<'a>(&'a self, line: Value, cancel: Value, timeout: Value, stdin: Value) -> Fut<'a, JR<Value>> {
        let event = self.event(&cancel);
        let script = line.as_str().map(str::to_string);
        let timeout = number(&timeout);
        let input = input_arg(&stdin);
        self.blocking(move |ws| ws.run_shell_open(script.as_deref(), event.as_ref(), timeout, &input).map(|r| r.to_json()))
    }
    fn list_other_files(&self) -> JR<Value> {
        self.with(|ws| ws.other_files()).map(|rows| Value::Array(rows.iter().map(|r| r.to_json()).collect()))
    }
    fn manifest(&self) -> JR<Option<std::collections::BTreeMap<String, String>>> {
        self.with(|ws| ws.listing()).map(|(sources, others)| Some(sources.into_iter().chain(others).map(|row| (row.path, row.sha256)).collect()))
    }
    fn clone_into(&self, copy_root: &Path) -> JR<Option<Value>> {
        // Only a folder of this project's own host folder: the clone goes through its descriptors.
        let Ok(relative) = copy_root.strip_prefix(&self.root) else { return Ok(None) };
        let Some(relative) = relative.to_str().filter(|r| r.starts_with(".earendel/")) else { return Ok(None) };
        self.with(|ws| ws.clone_listed_into(relative)).map(|(files, how)| Some(json!({"files": files, "how": how.as_str()})))
    }
    fn observe_app<'a>(&'a self, seconds: Value, keys: Value, cancel: Value, screen: Value, screen_after: Value) -> Fut<'a, JR<Value>> {
        let event = self.event(&cancel);
        let seconds = match &seconds {
            Value::Bool(b) => Some(Number::Int(i64::from(*b))),
            v if py::is_int(v) => v.as_i64().map(Number::Int),
            v => py::num(v).map(Number::Float),
        };
        let (keys, screen, after) = (keys.as_str().map(str::to_string), screen.as_str().map(str::to_string), screen_after.as_str().map(str::to_string));
        self.blocking(move |ws| ws.observe_app(seconds, keys.as_deref(), event.as_ref(), screen.as_deref(), after.as_deref()))
    }
    fn check_web<'a>(&'a self, path: Value, steps: Value, cancel: Value, print: bool) -> Fut<'a, JR<Value>> {
        let event = self.event(&cancel);
        let path = path.as_str().unwrap_or("").to_string();
        self.blocking(move |ws| ws.check_web_with_print(&path, &steps, event.as_ref(), print))
    }
    fn remove_output(&self, path: &str) -> JR<()> {
        self.with(|ws| ws.remove_output(path))
    }
    fn write_output(&self, path: &str, data: &Value) -> JR<()> {
        let payload = py::bytes_of(data);
        self.with(|ws| ws.write_output(path, payload.as_deref()))
    }
    fn remove_stray_outputs(&self) -> JR<Value> {
        self.with(|ws| ws.remove_stray_outputs()).map(|v| json!(v))
    }
    fn bring_libraries(&self) -> JR<Value> {
        self.with(|ws| ws.bring_libraries()).map(|v| json!(v))
    }
    fn install_package(&self, name: &Value, ecosystem: &Value) -> JR<Value> {
        // Synchronous in the trait: the job's own stop event ends the install (pip or npm) early.
        let (name, ecosystem, cancel) = (py::str_of(name), ecosystem.as_str().unwrap_or("").to_owned(), self.cancel.clone());
        // No wall clock (founder decision 2026-11-29; it had 180 s): the sandbox's idle stop ends a
        // hang, and the job's stop ends it at once.
        self.with(|ws| ws.install_offline(&name, &ecosystem, Some(&cancel), f64::INFINITY)).map(tags_to_py)
    }
    fn package_app(&self) -> JR<()> {
        self.with(|ws| ws.package_app("Progetto")).map(|_| ())
    }
    fn export_declared_archive(&self, name: &str, digest: &str) -> JR<(Value, bool)> {
        self.with(|ws| ws.export_project_zip(Some((name, digest)))).map(|(bytes, matched)| (py::bytes_value(&bytes), matched))
    }
    fn export_zip(&self) -> JR<Value> {
        self.with(|ws| ws.export_zip()).map(|b| py::bytes_value(&b))
    }
    fn read_memory(&self) -> JR<Value> {
        self.with(|ws| ws.read_memory()).map(|m| m.map(Value::String).unwrap_or(Value::Null))
    }
    fn write_memory(&self, text: &str) -> JR<()> {
        self.with(|ws| ws.write_memory(Some(text)))
    }
    fn read_recipe(&self) -> JR<Option<Value>> {
        self.with(|ws| ws.read_recipe())
    }
    fn run_recipe<'a>(&'a self, step: Value, cancel: Value, timeout: Value) -> Fut<'a, JR<Value>> {
        let event = self.event(&cancel);
        let step = step.as_str().unwrap_or("").to_string();
        let timeout = number(&timeout);
        self.blocking(move |ws| ws.run_recipe(&step, event.as_ref(), timeout).map(|r| r.to_json()))
    }
    fn data_inspect(&self, _data_id: &Value) -> JR<Value> {
        Err(unsupported("copied data"))
    }
    fn discard_migration(&self, _stage: &Value) -> JR<()> {
        Err(unsupported("migrations"))
    }
    fn promote_migration(&self, _stage: &Value, _cancel: Value) -> JR<Value> {
        Err(unsupported("migrations"))
    }
    fn recover_migration_promotion(&self, _stage: &Value) -> JR<Value> {
        Err(unsupported("migrations"))
    }
    fn stage_migration<'a>(&'a self, _data_id: Value, _version: Value, _path: Value, _cancel: Value, _timeout: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async { Err(unsupported("migrations")) })
    }
    fn open_fresh<'a>(&'a self, root: &'a Path) -> Fut<'a, JR<Box<dyn Workspace + 'a>>> {
        Box::pin(async move {
            let fresh = RustWs::open_at(root, &self.config, self.migrate.as_deref(), self.cancel.clone(), &self.terminal)?;
            Ok(Box::new(fresh) as Box<dyn Workspace + 'a>)
        })
    }
}

fn unsupported(what: &str) -> JobError {
    JobError::raise("RuntimeError", format!("earendel-job-runner does not support {what} (the plan engine's copied-data path)"))
}

/// The board's snapshots on a thread, once a second, until dropped.
struct BoardLog(Arc<std::sync::atomic::AtomicBool>);

impl BoardLog {
    fn start(board: Arc<crate::agent_board::Board>, path: PathBuf) -> BoardLog {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else { return };
            while !flag.load(std::sync::atomic::Ordering::SeqCst) {
                use std::io::Write;
                let _ = writeln!(file, "{}", json!({"t": crate::journal::now_s(), "tree": board.snapshot(crate::jobs_host::monotonic())}));
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
        BoardLog(stop)
    }
}

impl Drop for BoardLog {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The job's `asyncio.Event`.
pub struct RunnerCancel(pub Event);

impl Cancel for RunnerCancel {
    fn is_set(&self) -> bool {
        self.0.is_set()
    }
    fn set(&self) {
        self.0.set();
    }
    fn as_value(&self) -> Value {
        json!({pyobj::PY: "object", "type": "Event", "repr": "<asyncio.locks.Event>", "ref": 0})
    }
}

// ---------------------------------------------------------------------------------------------
// Model calls on the configured endpoint

fn raised_error(raised: &Value) -> JobError {
    let kind = py::str_of(&raised["kind"]);
    let message = py::list(&raised["args"]).first().map(py::str_of).unwrap_or_default();
    let mut error = JobError::raise(&kind, message);
    if let Some(m) = raised.get("metrics") {
        error = error.with("metrics", m.clone());
    }
    error
}

/// The pieces of a Host that stream progress needs (`job.stream_progress`, the live sink).
/// Resolves once the job's cancel is set, looking every 200 ms; never without one.
pub async fn on_cancel(stop: Option<&dyn Cancel>) {
    loop {
        if stop.is_some_and(|c| c.is_set()) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}

#[derive(Clone, Copy)]
pub struct Observers<'a> {
    pub job: &'a Job,
    pub workspace: &'a dyn Workspace,
    pub cancel: &'a dyn Cancel,
    pub transport: &'a dyn Transport,
    pub progress_observer: Option<&'a dyn Callable>,
    pub live_sink: Option<&'a dyn Callable>,
}

impl<'a> Observers<'a> {
    fn host(&self) -> Host<'a> {
        Host {
            workspace: self.workspace,
            cancel: self.cancel,
            generator: None,
            reviewer: None,
            chat: None,
            notify: None,
            briefer: None,
            progress_observer: self.progress_observer,
            live_sink: self.live_sink,
            vision: None,
            review_v2_generate: None,
            overrides: HashMap::new(),
            connectors: None,
            engine_probe: None,
            thinking_supported: None,
            chat_turn_module: None,
            chat_turn_default: None,
            transport: self.transport,
            web: None,
            today: None,
        }
    }
}

/// `_STREAM_PROGRESS` (the job's `stream_progress`) and `LIVE` (its live sink) for one call.
struct StreamSink<'a> {
    observers: Option<Observers<'a>>,
    stream: bool,
    live: bool,
}

impl earendel_core::ollama_stream::Sink for StreamSink<'_> {
    fn live(&mut self, kind: &'static str, text: &str) {
        if !self.live {
            return;
        }
        if let Some(sink) = self.observers.and_then(|o| o.live_sink) {
            let _ = sink.call_sync(vec![s(kind), s(text)], Map::new());
        }
    }

    fn progress(&mut self, outputbytes: usize, thinkingbytes: usize) -> Result<(), earendel_core::ollama_stream::Fail> {
        if self.stream {
            if let Some(o) = self.observers {
                let host = o.host();
                o.job.stream_progress(&host, &json!({"outputbytes": outputbytes, "thinkingbytes": thinkingbytes}));
            }
        }
        Ok(())
    }

    /// A write_file the rewrite rule refuses stops the turn as soon as the engine names it.
    fn call_started(&mut self, name: &str, path: &str) -> Result<(), earendel_core::ollama_stream::Fail> {
        if let Some(o) = self.observers {
            if o.job.refuse_rewrite_early(&o.host(), name, path) {
                return Err(earendel_core::ollama_stream::Fail::Value(crate::tool_loop::EARLY_REFUSAL.into()));
            }
        }
        Ok(())
    }
}

/// `developer_tools.chat_turn` on the configured port: the job's `chat`, the brief's and the
/// review v2 `ollama_generate`'s `chat` default. The `port` the Python callers pass
/// (11434) is replaced by the endpoint's.
pub struct ChatFn<'a> {
    /// Lease opened by the native host for this job and closed after its last turn.
    pub engine_job_id: Option<&'a str>,
    pub port: u16,
    pub observers: Mutex<Option<Observers<'a>>>,
}

impl<'a> ChatFn<'a> {
    pub fn new(port: u16) -> ChatFn<'a> {
        ChatFn { port, engine_job_id: None, observers: Mutex::new(None) }
    }
    pub fn attach(&self, observers: Observers<'a>) {
        *self.observers.lock().unwrap_or_else(|e| e.into_inner()) = Some(observers);
    }
}

impl Callable for ChatFn<'_> {
    fn identity(&self) -> u64 {
        self as *const _ as *const u8 as u64
    }

    fn call<'b>(&'b self, args: Vec<Value>, kwargs: Map<String, Value>, scope: Scope) -> Fut<'b, JR<Value>> {
        Box::pin(async move {
            // chat_turn(model, messages, tools, timeout, port=11434, *, format_schema=None,
            //           think=False, num_predict=TURN_OUTPUT_TOKENS, num_ctx=None,
            //           model_sampling=False, think_budget=None)
            let arg = |i: usize, name: &str| kwargs.get(name).cloned().or_else(|| args.get(i).cloned());
            let model = arg(0, "model").unwrap_or(Value::Null);
            let timeout = arg(3, "timeout").unwrap_or(Value::Null);
            let think_budget = kwargs.get("think_budget").filter(|v| py::truthy(v)).and_then(py::num);
            let turn = crate::ollama::ChatTurn {
                model: py::str_of(&model),
                messages: arg(1, "messages").unwrap_or(Value::Null),
                tools: arg(2, "tools").unwrap_or(Value::Null),
                timeout: py::num(&timeout),
                port: self.port,
                format_schema: kwargs.get("format_schema").filter(|v| !v.is_null()).cloned(),
                think: kwargs.get("think").cloned().unwrap_or(json!(false)),
                num_predict: kwargs.get("num_predict").cloned().unwrap_or(json!(crate::developer_tools::TURN_OUTPUT_TOKENS)),
                num_ctx: kwargs.get("num_ctx").cloned().unwrap_or(Value::Null),
                model_sampling: kwargs.get("model_sampling").map(py::truthy).unwrap_or(false),
                think_budget,
                actor_num_ctx: json!(crate::developer_tools::actor_num_ctx()),
                keep_alive: s(crate::ollama::KEEP_ALIVE),
                stream_limit: crate::developer_tools::STREAM_LIMIT_BYTES,
                max_plan_bytes: crate::developer_tools::TURN_STREAM_BYTES,
                silence_s: None,
                wire: crate::ollama::Wire::for_job(&py::str_of(&model)),
            };
            let observers = *self.observers.lock().unwrap_or_else(|e| e.into_inner());
            let mut sink = StreamSink { observers, stream: scope.stream, live: scope.live };
            let budget = kwargs.get("thinking_budget_tokens").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok());
            // The person's Stop ends the model turn in progress, not only the next one (motore-difetti,
            // 2026-11-25: job 16cba03b generated 53 s after the Stop before it saw the cancel).
            let cancelled = on_cancel(observers.map(|o| o.cancel));
            let (chat, answer) = observers.map(|o| o.job.with_state(|st| {
                let answer = (st.model == model).then(|| st.tl.assistant_message_id.clone());
                (Some(st.tl.chat_id.clone()), answer)
            })).unwrap_or_default();
            match crate::ollama::chat_turn_with_budget(&turn, &mut sink, cancelled, budget, chat.as_deref(), self.engine_job_id, answer.as_deref()).await {
                Ok((reply, metrics)) => Ok(py::tuple(vec![reply, Value::Object(metrics)])),
                Err(crate::ollama::Raised(raised)) => Err(raised_error(&raised)),
            }
        })
    }

    fn call_sync(&self, _args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        Err(JobError::raise("TypeError", "chat_turn is a coroutine function"))
    }
}

/// `thinking_supported` and the engine probe (`wait_for_engine`) on the configured port.
pub struct PortTransport {
    pub port: u16,
}

/// `developer_tools._THINKS`: one per process, as Python's module global, so a job never asks
/// `/api/show` again for a model an earlier job of the same host already asked about (http_diff
/// delivery scenarios, 2026-10-26: the Rust host asked once per job, Python once per process).
static THINKS: std::sync::LazyLock<Mutex<Map<String, Value>>> = std::sync::LazyLock::new(|| Mutex::new(Map::new()));

impl PortTransport {
    pub fn new(port: u16) -> PortTransport {
        PortTransport { port }
    }
}

impl Transport for PortTransport {
    fn thinking_supported<'a>(&'a self, model: &'a Value) -> Fut<'a, JR<bool>> {
        Box::pin(async move {
            let known = THINKS.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let model = py::str_of(model);
            match crate::ollama::thinking_supported(&model, self.port, &known).await {
                Ok(t) => {
                    if t.cache {
                        THINKS.lock().unwrap_or_else(|e| e.into_inner()).insert(model, json!(t.value));
                    }
                    Ok(t.value)
                }
                Err(crate::ollama::Raised(raised)) => Err(raised_error(&raised)),
            }
        })
    }

    fn served_context<'a>(&'a self, model: &'a Value) -> Fut<'a, Option<i64>> {
        Box::pin(async move { crate::ollama::served_context(&py::str_of(model), self.port).await })
    }

    fn engine_answers<'a>(&'a self, limit: f64) -> Fut<'a, JR<bool>> {
        Box::pin(async move {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
            let deadline = monotonic() + limit;
            while monotonic() < deadline {
                let attempt = async {
                    let stream = tokio::net::TcpStream::connect(("127.0.0.1", self.port)).await.ok()?;
                    let mut stream = tokio::io::BufReader::new(stream);
                    stream.get_mut().write_all(b"GET /api/version HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n").await.ok()?;
                    let mut line = Vec::new();
                    stream.read_until(b'\n', &mut line).await.ok()?;
                    Some(line.windows(5).any(|w| w == b" 200 "))
                };
                if let Ok(Some(true)) = tokio::time::timeout(std::time::Duration::from_secs(4), attempt).await {
                    return Ok(true);
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Ok(false)
        })
    }
}

/// `notify(text)`: a `notify` line for the wrapper's log.
pub struct NotifyFn<'a>(pub &'a Out);

impl Callable for NotifyFn<'_> {
    fn identity(&self) -> u64 {
        self as *const _ as *const u8 as u64
    }
    fn call<'b>(&'b self, args: Vec<Value>, _kwargs: Map<String, Value>, _scope: Scope) -> Fut<'b, JR<Value>> {
        Box::pin(async move {
            self.0.send(&json!({"event": "notify", "text": args.first().map(py::str_of).unwrap_or_default()}));
            Ok(Value::Null)
        })
    }
    fn call_sync(&self, args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        self.0.send(&json!({"event": "notify", "text": args.first().map(py::str_of).unwrap_or_default()}));
        Ok(Value::Null)
    }
}

/// `progress_observer(snapshot)`: live progress as `progress` lines (observability only).
pub struct ProgressFn<'a>(pub &'a Out);

impl Callable for ProgressFn<'_> {
    fn identity(&self) -> u64 {
        self as *const _ as *const u8 as u64
    }
    fn call<'b>(&'b self, args: Vec<Value>, kwargs: Map<String, Value>, _scope: Scope) -> Fut<'b, JR<Value>> {
        let result = self.call_sync(args, kwargs);
        Box::pin(async move { result })
    }
    fn call_sync(&self, args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        self.0.send(&json!({"event": "progress", "value": args.first().cloned().unwrap_or(Value::Null)}));
        Ok(Value::Null)
    }
}

// ---------------------------------------------------------------------------------------------
// The run

/// How the run ended, as `run_job` ends: a result, a `HarnessError`, or another exception.
#[derive(Debug)]
pub enum Outcome {
    Result { result: Value, transcript: Option<Value> },
    Harness(String),
    Exception { kind: String, message: String, transcript: Option<Value> },
}

impl Outcome {
    pub fn to_line(&self) -> Value {
        match self {
            Outcome::Result { result, transcript } => json!({"event": "result", "result": result, "transcript": transcript}),
            Outcome::Harness(message) => json!({"event": "harness_error", "message": message}),
            Outcome::Exception { kind, message, transcript } => json!({"event": "exception", "type": kind, "message": message, "transcript": transcript}),
        }
    }
}

/// `job.messages`: the complete transcript (None when empty, as `if transcript:`).
fn transcript(job: &Job) -> Option<Value> {
    job.with_state(|st| {
        let mut out = st.tl.opening.clone();
        out.extend(st.tl.exchanges.iter().flatten().cloned());
        (!out.is_empty()).then_some(Value::Array(out))
    })
}

/// `run_job` without the evidence writes (the wrapper writes transcript and payload).
/// The bench's terminal level: EARENDEL_TERMINAL when it names one, else the app's default, the
/// Mac's own terminal (founder decision 2026-11-30: everything is measured as the person runs it; it
/// was protected). A fenced level is measured by naming it.
pub fn bench_level(named: Option<&str>) -> String {
    named.filter(|n| !n.is_empty()).unwrap_or(earendel_sandbox::terminal::DEFAULT_LEVEL).to_string()
}

/// The job's action journal, opened as the app opens it when a job runs (runtime_env `run_job`): the
/// bench's time breakdown reads its tool calls, file writes and model turns (bench/quick), and a job
/// with a journal behaves as the app's does (a declared archive is exported from it). Until
/// 2026-12-03 bench jobs ran without one. `EARENDEL_JOURNAL=0` still turns it off.
pub fn open_bench_journal(job: &Job, engine: &str, model: &str, runtime: &str, request: &str, ws: &dyn Workspace) {
    job.defer_journal(json!({"route": "developer", "engine": engine, "model": model, "runtime": runtime, "request": request, "source": "bench"}));
    job.open_journal(ws);
}

pub async fn run(spec: &Spec, out: &Out) -> Outcome {
    let Some(contract) = contract_for(&spec.task, &spec.request) else {
        return Outcome::Harness("request_not_selected: developer_request() returned no contract".into());
    };
    if py::truthy(py::get(&contract, Field::SkillError.name())) {
        return Outcome::Harness(format!("request_rejected: {}", py::str_of(py::get(&contract, Field::SkillError.name()))));
    }
    let review = match &spec.review_model {
        Some(model) => Some(model.clone()),
        None => review_model(&spec.endpoint),
    };
    let mut class = JobClass::select(&contract, &spec.loop_name, review.as_deref(), spec.brief, spec.shell);
    class.attrs.delegate = spec.delegate;
    let cancel_event = spec.stop.clone().unwrap_or_default();
    let config = HostConfig { python: spec.python.clone(), support_dir: Some(spec.scripts_dir.join("developer-support")) };
    let trace = match &spec.trace {
        Some(path) => match std::fs::OpenOptions::new().create(true).append(true).open(path) {
            Ok(file) => Some(Arc::new(Mutex::new(file))),
            Err(error) => return Outcome::Harness(format!("trace file: {error}")),
        },
        None => None,
    };
    let level = bench_level(std::env::var("EARENDEL_TERMINAL").ok().as_deref());
    let opened = RustWs::open_at(&spec.project, &config, spec.migrate.as_deref(), cancel_event.clone(), &level);
    if let Some(log) = &trace {
        Traced::note(log, "__init__", s(&spec.project.to_string_lossy()), &opened.as_ref().map(|_| Value::Null).map_err(Clone::clone));
    }
    let rust_ws = match opened {
        Ok(ws) => ws,
        Err(error) => return Outcome::Exception { kind: error.type_name(), message: error.message().to_string(), transcript: None },
    };
    let admitted = rust_ws.admission().await;
    if let Some(log) = &trace {
        Traced::note(log, "admission", Value::Null, &admitted);
    }
    let admission = match admitted {
        Ok(v) => v,
        Err(error) => return Outcome::Exception { kind: error.type_name(), message: error.message().to_string(), transcript: None },
    };
    let workspace: Box<dyn Workspace> = match &trace {
        Some(log) => Box::new(Traced::new(Box::new(rust_ws), log.clone())),
        None => Box::new(rust_ws),
    };
    let workspace = &*workspace;
    if !py::truthy(py::get(&admission, "ok")) {
        return Outcome::Harness(format!("workspace admission failed: {}", py::str_of(py::get(&admission, "reason"))));
    }
    let tools = py::get(py::get(&admission, "prerequisites"), "tools");
    let runtime = py::str_of(py::get(&contract, Field::Runtime.name()));
    let required = REQUIRED_TOOLS.iter().find(|(r, _)| *r == runtime).map(|(_, t)| *t).unwrap_or(&[]);
    let missing: Vec<&str> = required.iter().copied().filter(|name| !py::truthy(py::get(tools, name))).collect();
    if !missing.is_empty() {
        return Outcome::Harness(format!("project_prerequisite_missing: {}", missing.join(", ")));
    }
    out.send(&json!({"event": "started"}));
    let (cfg, tools_cfg) = configs(&spec.scripts_dir);
    // As the app does (runtime_env `construct_job`): a project past the plan engine's one message runs
    // on the tool loop, which reads it in parts.
    if !class.kind.tool_loop {
        match crate::developer_jobs::plan_frame_fits(workspace, &cfg) {
            Ok(true) => {}
            Ok(false) => {
                class = JobClass::tools(review.as_deref(), spec.brief, spec.shell);
                class.attrs.delegate = spec.delegate;
            }
            Err(error) => return Outcome::Exception { kind: error.type_name(), message: error.message().to_string(), transcript: None },
        }
    }
    let review_name = class.review_v2_model();
    let job = Job::new(class.kind.clone(), class.attrs.clone(), cfg.clone(), contract, s(&spec.model), Value::Null);
    job.with_state(|st| st.tl.parallel = spec.parallel);
    let _board = spec.board_log.clone().map(|path| BoardLog::start(job.board(), path));
    job.with_state(|st| st.tl.cfg = tools_cfg);
    out.send(&json!({"event": "log", "text": format!("job class {}, runtime {}, review model {}", class.name, runtime, review_name.clone().unwrap_or_else(|| spec.model.clone()))}));
    open_bench_journal(&job, class.name, &spec.model, &runtime, &spec.request, workspace);

    if spec.journal {
        job.defer_journal(json!({"model": spec.model, "request": spec.request, "route": "developer"}));
        job.open_journal(workspace);
    }
    let journal = job.journal();
    let journaled = journal.clone().map(|j| crate::journal::Journaled::new(workspace, j));
    let workspace: &dyn Workspace = match &journaled {
        Some(journaled) => journaled,
        None => workspace,
    };
    let cancel = RunnerCancel(cancel_event);
    let transport = PortTransport::new(spec.endpoint.port);
    let chat = ChatFn::new(spec.endpoint.port);
    let notify = NotifyFn(out);
    let progress = ProgressFn(out);
    let generator = crate::jobs_bridge::NativePlan { assistant_message_id: None, review: false, cfg: cfg.clone(), port: spec.endpoint.port };
    let reviewer = crate::jobs_bridge::NativePlan { assistant_message_id: None, review: true, cfg: cfg.clone(), port: spec.endpoint.port };
    chat.attach(Observers { job: &job, workspace, cancel: &cancel, transport: &transport, progress_observer: Some(&progress), live_sink: None });
    let host = Host {
        workspace,
        cancel: &cancel,
        generator: Some(&generator),
        reviewer: Some(&reviewer),
        chat: Some(&chat),
        notify: Some(&notify),
        briefer: None,
        progress_observer: Some(&progress),
        live_sink: None,
        vision: None,
        review_v2_generate: None,
        overrides: HashMap::new(),
        connectors: None,
        engine_probe: None,
        thinking_supported: None,
        chat_turn_module: Some(&chat),
        chat_turn_default: Some(&chat),
        transport: &transport,
        web: None,
        today: None,
    };
    let outcome: JR<Value> = async {
        // The tool loop runs read-only requests and migrations too (review 2026-11-29): a project
        // past the plan engine's frame gets it above.
        job.init(&host, Value::Null).await?;
        if job.kind.tool_loop {
            job.init_tool_loop(spec.max_turns);
        }
        let ran = if job.kind.tool_loop { job.run_tool_loop(&host).await } else { job.run_plan(&host).await };
        if let Some(journal) = &journal {
            crate::journal::finish_job(journal, &ran, workspace);
        }
        let mut result = ran?;
        // Python's result holds `self.history` itself (rows appended after the result was built).
        if py::has(&result, "history") {
            result["history"] = Value::Array(job.history());
        }
        Ok(result)
    }
    .await;
    if let Some(journal) = job.journal() {
        crate::journal::finish_job(&journal, &outcome, workspace);
    }
    let transcript = transcript(&job);
    match outcome {
        Ok(mut result) => {
            py::set(&mut result, "review_model", s(&review_name.unwrap_or_else(|| spec.model.clone())));
            py::set(&mut result, "job_class", s(class.name));
            py::set(&mut result, "contract", job.inputs.runner_summary());
            Outcome::Result { result, transcript }
        }
        Err(error) => Outcome::Exception { kind: error.type_name(), message: error.message().to_string(), transcript },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// librerie-offline, 2026-11-25: the job's install_package tool reaches the offline mirror
    /// through the runner's workspace (the path a job in the app takes): a listed name is installed
    /// in the real sandbox, an unlisted one is refused with close names. Skipped without the mirror.
    ///
    /// The interpreter is the one a job in the app gets: EARENDEL_PYTHON (the app's own Python 3.12,
    /// which the copy's wheels are filled for: engine mirror.rs, python/cp312). It took Homebrew's
    /// python3 instead, a 3.15 no job of the app runs, for which the copy holds no wheels, and failed on
    /// this Mac (wheels are per interpreter). Without EARENDEL_PYTHON, an interpreter the copy has
    /// wheels for, as python_test_runs_pytest_when_the_venv_has_it does (56a12468).
    #[test]
    fn install_package_through_the_job_workspace_uses_the_offline_mirror() {
        let Some(packages) = earendel_sandbox::toolchains::offline_packages() else {
            eprintln!("no offline mirror here: skipped");
            return;
        };
        let root = std::env::temp_dir().join(format!("earendel-job-install-{}", std::process::id()));
        let app = std::env::var("EARENDEL_PYTHON").ok().filter(|p| Path::new(p).exists());
        let has_wheels = |p: &str| earendel_sandbox::offline::wheelhouse(&packages, &earendel_sandbox::sweep::py_realpath(p)).is_some();
        let candidates = ["/opt/homebrew/bin/python3.12", "/usr/local/bin/python3.12", "/opt/homebrew/bin/python3", "/usr/bin/python3"];
        let python = app.unwrap_or_else(|| {
            candidates.iter().find(|p| Path::new(p).exists() && has_wheels(p)).map(|p| p.to_string())
                .unwrap_or_else(|| panic!("the offline copy {} has wheels for none of {candidates:?}: set EARENDEL_PYTHON to the app's Python", packages.display()))
        });
        let python = python.as_str();
        // About the fenced workspace's install_package, offline: named strict (2026-11-30).
        let ws = RustWs::open_at(&root, &HostConfig { python: python.into(), support_dir: None }, None, Event::default(), "strict").unwrap();
        let installed = ws.install_package(&json!("pyyaml"), &json!(null)).unwrap();
        assert_eq!((installed["ok"].clone(), installed["ecosystem"].clone()), (json!(true), json!("pip")), "{installed}");
        assert!(root.join("build/venv/bin/python").exists());
        let missing = ws.install_package(&json!("pyyml"), &json!("pip")).unwrap();
        assert_eq!(missing["reason"], json!("not_available_offline"), "{missing}");
        assert!(missing["close"].as_array().unwrap().iter().any(|n| n == "PyYAML (pip)"), "{missing}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Founder decision 2026-11-29, in the real sandbox: a foreground run the job may hand over has the
    /// idle stop (nothing printed, no CPU), a background command started by the model has none (a
    /// server waits by design), and neither has a wall clock of its own.
    #[test]
    fn a_run_to_hand_over_has_the_idle_stop_and_a_background_command_none() {
        let root = std::env::temp_dir().join(format!("earendel-job-idle-{}", std::process::id()));
        let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].into_iter().find(|p| Path::new(p).exists()).unwrap();
        let ws = RustWs::open(&root, &HostConfig { python: python.into(), support_dir: None }, None, Event::default()).unwrap();
        let wait = |run: &Arc<dyn crate::jobs_host::Background>, seconds: u64| {
            let started = std::time::Instant::now();
            while run.finished().is_none() && started.elapsed() < std::time::Duration::from_secs(seconds) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            run.finished()
        };
        let idle = ws.start_shell_idle("echo waiting; sleep 30", f64::INFINITY, None, 1.0).unwrap().unwrap();
        let stopped = wait(&idle, 20).expect("stopped by the idle rule");
        assert_eq!((stopped["timed_out"].clone(), stopped["reason"].clone()), (json!(true), json!("idle_stopped")), "{stopped}");
        let background = ws.start_shell("sleep 2; echo done", f64::INFINITY, None).unwrap().unwrap();
        let ended = wait(&background, 20).expect("ends on its own");
        assert_eq!((ended["ok"].clone(), ended["stdout"].clone()), (json!(true), json!("done\n")), "silent for 2 s and not stopped: {ended}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 2026-11-29, through the app's own workspace (RustWs, as runtime_env uses it): a server the
    /// job started with start_shell (the background command) serves a page on its leased port, and
    /// check_web of that address opens it while the command runs. Skipped without the host's browser
    /// (no swiftc) or with the screen asleep (no frames), as the sandbox's web tests are.
    #[test]
    fn check_web_through_the_job_workspace_opens_the_background_servers_page() {
        let root = std::env::temp_dir().join(format!("earendel-job-served-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].into_iter().find(|p| Path::new(p).exists()).unwrap();
        let support = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts/developer-support");
        let ws = RustWs::open_at(&root, &HostConfig { python: python.into(), support_dir: Some(support) }, None, Event::default(), "protected").unwrap();
        std::fs::write(root.join("serve.py"), "import http.server, os\nport = int(os.environ['EARENDEL_TEST_PORTS'].split(',')[0])\n\
            class H(http.server.BaseHTTPRequestHandler):\n    def do_GET(self):\n        self.send_response(200); self.send_header('Content-Type', 'text/html'); self.end_headers(); self.wfile.write(b'<!doctype html><title>S</title><p>Served by the job</p>')\n    def log_message(self, *a):\n        pass\n\
            http.server.HTTPServer(('127.0.0.1', port), H).serve_forever()\n").unwrap();
        let run = ws.start_shell("python3 serve.py", f64::INFINITY, None).unwrap().expect("a background run");
        let started = std::time::Instant::now();
        let port = loop {
            if let Some(port) = run.ports().first().copied() {
                break port;
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(30), "no ports");
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let result = crate::bridge::block_on(ws.check_web(json!(format!("http://127.0.0.1:{port}/")), json!([]), Value::Null, false)).unwrap();
        run.stop();
        let _ = std::fs::remove_dir_all(&root);
        if matches!(result["reason"].as_str(), Some("no_frames" | "web_check_unavailable")) {
            eprintln!("SKIPPED: {result}");
            return;
        }
        assert_eq!(result["ok"], json!(true), "{result}");
        assert!(result["text"].as_str().unwrap_or("").contains("Served by the job"), "{result}");
    }

    /// Python's `_THINKS` is a module global: a second job of the same host does not ask
    /// `/api/show` again (the cache used to live in each job's transport).
    #[test]
    fn a_second_transport_reuses_the_capabilities_an_earlier_one_read() {
        use std::io::{Read, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            while !seen.ends_with(b"}") {
                let n = conn.read(&mut buf).unwrap();
                if n == 0 { break; }
                seen.extend_from_slice(&buf[..n]);
            }
            let body = br#"{"capabilities": ["completion"]}"#;
            write!(conn, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            conn.write_all(body).unwrap();
            listener.set_nonblocking(true).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(300));
            listener.accept().is_ok() // a second request would be a cache miss
        });
        let model = json!("thinks-cache-test-model");
        let first = crate::bridge::block_on(PortTransport::new(port).thinking_supported(&model)).unwrap();
        let second = crate::bridge::block_on(PortTransport::new(port).thinking_supported(&model)).unwrap();
        assert!(!first && !second);
        assert!(!server.join().unwrap(), "the second transport asked /api/show again");
    }

    #[test]
    fn endpoint_is_loopback_only() {
        assert_eq!(Endpoint::parse("http://127.0.0.1:11434").unwrap().port, 11434);
        assert_eq!(Endpoint::parse("http://localhost:5/").unwrap().port, 5);
        assert!(Endpoint::parse("http://10.0.0.2:11434").is_err());
        assert!(Endpoint::parse("https://127.0.0.1:1").is_err());
    }

    #[test]
    fn public_bench_contracts_keep_their_serialized_bytes() {
        let tasks = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../bench/tasks");
        let mut count = 0;
        for entry in std::fs::read_dir(tasks).unwrap() {
            let folder = entry.unwrap().path();
            if !folder.is_dir() {
                continue;
            }
            let task: Value = serde_json::from_slice(&std::fs::read(folder.join("task.json")).unwrap()).unwrap();
            if task["kind"] == "chat" {
                continue;
            }
            let request = std::fs::read_to_string(folder.join("request.txt")).unwrap();
            let wire = contract_for(&task, &request).unwrap_or_else(|| panic!("no developer contract for {}", folder.display()));
            let bytes = serde_json::to_vec(&wire).unwrap();
            let typed: earendel_core::developer_contract::Contract = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(serde_json::to_vec(&typed).unwrap(), bytes, "{}", folder.display());
            count += 1;
        }
        assert!(count > 0);
    }

    #[test]
    fn result_contract_keeps_the_received_fields_after_job_initialization() {
        let wire = json!({"request": "Create a standalone HTML page.", "runtime": "node", "limit_s": "60"});
        let job = Job::new(Kind::default(), ClassAttrs::default(), JobsConfig::default(), wire, Value::Null, Value::Null);
        assert_eq!(job.inputs.static_format(), Some("html"));
        assert_eq!(job.inputs.runner_summary().to_string(), r#"{"runtime":"node","role":null,"request_sha256":null,"limit_s":"60"}"#);
    }

    #[test]
    fn contract_follows_the_route_of_task_json() {
        let task = json!({"language": "python"});
        let contract = contract_for(&task, "Scrivi un programma Python decoder.py che decodifica i frame.").expect("contract");
        assert_eq!(contract["runtime"], json!("python"));
    }

    #[test]
    fn legacy_acceptance_option_does_not_change_the_bench_job_class() {
        let mut input = json!({"request":"run it","model":"fixture","project":".","python":"python3","scripts_dir":".",
            "ollama_url":"http://127.0.0.1:11434","brief":false,"shell":true});
        for legacy_value in [None, Some(true), Some(false)] {
            if let Some(value) = legacy_value {
                input["acceptance"] = json!(value);
            }
            let spec = Spec::from_json(&input).unwrap();
            let class = JobClass::select(&json!({"runtime":"python"}), &spec.loop_name, None, spec.brief, spec.shell);
            assert_eq!(class.name, "ToolLoopJobReviewV2");
            assert!(class.kind.tool_loop && !class.attrs.brief_first && class.attrs.shell);
        }
    }

    #[test]
    fn job_class_matches_developer_runtime() {
        let contract = json!({"runtime": "python"});
        let class = JobClass::select(&contract, "tool", Some(HEAVY_MODEL), true, true);
        assert_eq!(class.name, "ToolLoopJobReviewV2");
        assert!(class.attrs.brief_first && class.attrs.shell);
        assert_eq!(class.review_v2_model().as_deref(), Some(HEAVY_MODEL));
        let off = JobClass::select(&contract, "tool", None, false, false);
        assert!(!off.attrs.brief_first && !off.attrs.shell);
        assert_eq!(off.review_v2_model(), None);
        assert_eq!(JobClass::select(&contract, "plan", None, true, true).name, "DeveloperJob");
        let migration = json!({"runtime": "python", "needs_migration": true});
        assert_eq!(JobClass::select(&migration, "tool", None, true, true).name, "DeveloperJob");
    }

    #[test]
    fn helper_tags_become_python_values() {
        let v = tags_to_py(json!({"a": {"$tuple": [1, {"$bytes": "6869"}]}, "p": {"$path": "/x"}}));
        assert_eq!(pyobj::kind(&v["a"]), Some("tuple"));
        assert_eq!(py::bytes_of(&py::items(&v["a"]).unwrap()[1]).unwrap(), b"hi");
        assert_eq!(v["p"], json!("/x"));
    }

    #[test]
    fn dechunk_reads_chunked_bodies() {
        assert_eq!(dechunk(b"3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n").unwrap(), b"abcde");
    }

    /// motore-difetti, 2026-11-25: the model turn in progress ignored the Stop for 53 s. The turn's
    /// cancel future now ends within a second of the Stop (chat_turn already stops on it).
    #[test]
    fn a_stop_ends_the_turn_in_progress_within_a_second() {
        struct Later(std::time::Instant);
        impl Cancel for Later {
            fn is_set(&self) -> bool { self.0.elapsed() >= std::time::Duration::from_millis(300) }
            fn set(&self) {}
            fn as_value(&self) -> Value { Value::Null }
        }
        let started = std::time::Instant::now();
        let stop = Later(started);
        crate::bridge::block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(1), on_cancel(Some(&stop))).await.expect("cancelled within 1 s");
        });
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        let never = crate::bridge::block_on(async { tokio::time::timeout(std::time::Duration::from_millis(500), on_cancel(None)).await });
        assert!(never.is_err(), "no cancel: the turn is never cut");
    }
}
