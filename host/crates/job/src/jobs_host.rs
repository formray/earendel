//! What the developer job receives from its host, as traits, and the exception type the job
//! code raises and catches.
//!
//! Python's `DeveloperJob` duck-types its collaborators: a workspace (files, sandboxed checks,
//! commands, packaging, copied data), awaitable callables (the plan generator, the reviewer, the
//! tool-loop chat, the briefer, the notifier), plain callables (the progress observer, the live
//! sink) and an `asyncio.Event` for cancellation. Each becomes a trait here. The production host
//! implements them in Rust (S4); the bridge implements them with the Python objects the unchanged
//! tests pass (`jobs_bridge`). Values cross as `serde_json::Value` with the `pyobj` tags for what
//! JSON cannot carry (bytes, tuples, lone surrogates), so Python's dict order, ints and floats
//! survive unchanged.

use crate::pyshared::{Fut, PyFail};
use earendel_core::developer_context::pyobj;
use serde_json::{json, Map, Value};

/// A Python exception the job raises or catches: the exception itself and the attributes the job
/// code reads (`metrics`, `plan_error`, `__cause__.metrics` as `cause_metrics`, `response_value`).
#[derive(Debug, Clone, PartialEq)]
pub struct JobError {
    pub fail: PyFail,
    /// Boxed: a `JR<T>` stays small.
    pub attrs: Box<Map<String, Value>>,
}

pub type JR<T> = Result<T, JobError>;

/// Base classes (most derived first, without `object`) of the exceptions this code raises.
fn mro(kind: &str) -> &'static [&'static str] {
    match kind {
        "ValueError" => &["ValueError", "Exception", "BaseException"],
        "DataError" => &["DataError", "ValueError", "Exception", "BaseException"],
        "WorkspaceError" => &["WorkspaceError", "ValueError", "Exception", "BaseException"],
        "OutputLimit" => &["OutputLimit", "ValueError", "Exception", "BaseException"],
        "TimeoutError" => &["TimeoutError", "OSError", "Exception", "BaseException"],
        "OSError" => &["OSError", "Exception", "BaseException"],
        "KeyError" => &["KeyError", "LookupError", "Exception", "BaseException"],
        "IndexError" => &["IndexError", "LookupError", "Exception", "BaseException"],
        "TypeError" => &["TypeError", "Exception", "BaseException"],
        "AttributeError" => &["AttributeError", "Exception", "BaseException"],
        "RuntimeError" => &["RuntimeError", "Exception", "BaseException"],
        "RecursionError" => &["RecursionError", "RuntimeError", "Exception", "BaseException"],
        "CancelledError" => &["CancelledError", "BaseException"],
        _ => &["Exception", "BaseException"],
    }
}

impl JobError {
    pub fn raise(kind: &str, message: impl Into<String>) -> JobError {
        JobError { fail: PyFail::raise(kind, message), attrs: Box::default() }
    }
    pub fn value(message: impl Into<String>) -> JobError {
        JobError::raise("ValueError", message)
    }
    pub fn timeout(message: impl Into<String>) -> JobError {
        JobError::raise("TimeoutError", message)
    }
    pub fn cancelled() -> JobError {
        JobError::raise("CancelledError", "")
    }
    pub fn with(mut self, key: &str, value: Value) -> JobError {
        self.attrs.insert(key.to_string(), value);
        self
    }
    /// The class names, most derived first.
    pub fn kinds(&self) -> Vec<String> {
        match &self.fail {
            PyFail::Callback { kinds, .. } => kinds.clone(),
            PyFail::Raise { kind, .. } => {
                let own = mro(kind);
                if own[0] == kind {
                    own.iter().map(|k| k.to_string()).collect()
                } else {
                    std::iter::once(kind.clone()).chain(own.iter().map(|k| k.to_string())).collect()
                }
            }
        }
    }
    /// `type(error).__name__`.
    pub fn type_name(&self) -> String {
        self.kinds().into_iter().next().unwrap_or_else(|| "Exception".into())
    }
    /// `isinstance(error, kind)`.
    pub fn is(&self, kind: &str) -> bool {
        self.kinds().iter().any(|k| k == kind)
    }
    /// `isinstance(error, asyncio.CancelledError)` (a BaseException: `except Exception` misses it).
    pub fn is_cancelled(&self) -> bool {
        self.is("CancelledError")
    }
    /// `except Exception` catches it.
    pub fn is_exception(&self) -> bool {
        self.is("Exception")
    }
    /// `str(error)`.
    pub fn message(&self) -> &str {
        self.fail.message()
    }
    pub fn attr(&self, name: &str) -> Option<&Value> {
        self.attrs.get(name)
    }
    pub fn has(&self, name: &str) -> bool {
        self.attrs.contains_key(name)
    }
    /// `getattr(error, 'metrics', getattr(error.__cause__, 'metrics', {}))`.
    pub fn metrics_or_cause(&self) -> Value {
        self.attrs
            .get("metrics")
            .or_else(|| self.attrs.get("cause_metrics"))
            .cloned()
            .unwrap_or_else(|| json!({}))
    }
    /// `getattr(error, 'metrics', {})`.
    pub fn metrics(&self) -> Value {
        self.attrs.get("metrics").cloned().unwrap_or_else(|| json!({}))
    }
}

impl From<PyFail> for JobError {
    fn from(fail: PyFail) -> JobError {
        crate::jobs_bridge::attach_attrs(fail)
    }
}

impl From<earendel_core::rpc::PyErr> for JobError {
    fn from(error: earendel_core::rpc::PyErr) -> JobError {
        JobError::from(PyFail::from(error))
    }
}

impl From<pyobj::PyErr> for JobError {
    fn from(error: pyobj::PyErr) -> JobError {
        JobError::raise(error.kind, error.msg)
    }
}

impl JobError {
    /// For code ported by other agents that takes [`PyFail`]: the attributes travel with an id
    /// (`jobs_bridge::stash`) and come back on the way out.
    pub fn into_fail(self) -> PyFail {
        crate::jobs_bridge::stash(self)
    }
}

/// How an awaitable callable is awaited: inside `asyncio.timeout(deadline - now)` when the job
/// set one, with the job's stream observer (`_STREAM_PROGRESS`) and the live view (`LIVE`) set
/// as the Python job sets those context variables around a generation.
#[derive(Debug, Clone, Default)]
pub struct Scope {
    /// Absolute `time.monotonic()` deadline.
    pub deadline: Option<f64>,
    pub stream: bool,
    pub live: bool,
}

/// A host callable: `await f(*args, **kwargs)` (or `f(*args, **kwargs)` for a plain one).
pub trait Callable {
    /// `id(f)`: the job compares reviewers with `is`.
    fn identity(&self) -> u64;
    fn call<'a>(&'a self, args: Vec<Value>, kwargs: Map<String, Value>, scope: Scope) -> Fut<'a, JR<Value>>;
    /// A plain (synchronous) call.
    fn call_sync(&self, args: Vec<Value>, kwargs: Map<String, Value>) -> JR<Value>;
}

/// A background command's handle.
pub trait Background: Send + Sync {
    fn submit_line(&self, _line: &str) -> bool { false }
    fn close_input(&self) -> bool { false }
    /// Explicit local inspection, run on a blocking thread for listener discovery.
    fn console_tail(&self, limit: usize) -> (Vec<u8>, usize, Vec<u16>) {
        let (bytes, end, _) = self.bytes_since(0);
        (bytes[bytes.len().saturating_sub(limit)..].to_vec(), end, Vec::new())
    }
    /// What it printed after the first `from` bytes: (text, the next `from`, bytes no longer kept).
    fn output_since(&self, from: usize) -> (String, usize, usize);
    /// The same as raw bytes: the offsets count bytes, and text decoded lossily is longer than the
    /// bytes it came from when they are not UTF-8. A handle that holds raw bytes overrides it.
    fn bytes_since(&self, from: usize) -> (Vec<u8>, usize, usize) {
        let (text, next, missed) = self.output_since(from);
        (text.into_bytes(), next, missed)
    }
    /// Its result, as `run_shell` returns it, once it has ended.
    fn finished(&self) -> Option<Value>;
    /// Stop it (its process group is killed); `finished` follows shortly.
    fn stop(&self);
    /// From now on the idle stop does not apply to it: a foreground command found listening on a
    /// port it printed is a server waiting for visitors, moved to the background like an explicit
    /// one (which never had the idle stop). Required, so a wrapper cannot drop it unnoticed.
    fn lift_idle_stop(&self);
    /// The loopback ports a server it starts may listen on (`$EARENDEL_TEST_PORTS`); a command
    /// run beside it may connect to them.
    fn ports(&self) -> Vec<u16> {
        Vec::new()
    }
}

/// The workspace the job works in (Python `developer_workspace.Workspace` or a test fake).
/// Methods mirror the Python calls the job makes, argument for argument; `cancel` is the job's
/// cancellation event as the workspace receives it (`cancel_event=`).
pub trait Workspace {
    /// `hasattr(workspace, name)` (and, for `check_identity`, `callable(getattr(...))`).
    fn has(&self, name: &str) -> bool;
    /// `str(workspace.root)`, or None when the workspace has no `root`.
    fn root(&self) -> JR<Option<String>>;
    fn list_files(&self) -> JR<Value>;
    fn read_file(&self, path: &Value) -> JR<Value>;
    fn write_file(&self, path: &Value, text: &Value) -> JR<()>;
    fn rollback_file(&self, path: &Value) -> JR<()>;
    /// `workspace.delete_file(path)`: the workspace's reply (`{'path', 'deleted': True}`).
    fn delete_file(&self, path: &Value) -> JR<Value>;
    /// `workspace.read_output(path, limit)`: a text file a run wrote under build/.
    fn read_output(&self, path: &Value, limit: usize) -> JR<Value>;
    /// `workspace.read_output_bytes(path, limit)` (the acceptance checker's image and data files);
    /// None when this workspace has no such method or the file cannot be read.
    fn read_output_bytes(&self, _path: &str, _limit: usize) -> JR<Option<Vec<u8>>> {
        Ok(None)
    }
    /// `workspace._parts(path)`.
    fn parts(&self, path: &Value) -> JR<()>;
    /// `with workspace._lock:` enter / exit, and `workspace._running`.
    fn lock(&self) -> JR<()>;
    fn unlock(&self) -> JR<()>;
    fn running(&self) -> JR<bool>;
    fn prerequisites(&self) -> JR<Value>;
    fn commands(&self) -> JR<Value>;
    fn check_identity(&self, profile: &Value, path: &Value) -> JR<Value>;
    fn run<'a>(&'a self, profile: Value, path: Value, cancel: Value, timeout: Value) -> Fut<'a, JR<Value>>;
    /// `run_command(argv, [cancel_event=...,] timeout=..., [stdin=...])`: the keywords present
    /// as the caller passes them.
    fn run_command<'a>(&'a self, argv: Value, cancel: Option<Value>, timeout: Value, stdin: Option<Value>) -> Fut<'a, JR<Value>>;
    /// `run_command` in the working folder `cwd` (a folder under build/): the acceptance checker
    /// runs a program that writes its output file next to itself. A workspace that cannot answers
    /// `cwd_unavailable` without running anything.
    fn run_command_in<'a>(&'a self, _argv: Value, _cancel: Option<Value>, _timeout: Value, _stdin: Option<Value>, _cwd: String) -> Fut<'a, JR<Value>> {
        Box::pin(async { Ok(serde_json::json!({"ok": false, "reason": "cwd_unavailable", "exit_code": null, "stdout": "", "stderr": ""})) })
    }
    fn run_shell<'a>(&'a self, line: Value, cancel: Value, timeout: Value, stdin: Value) -> Fut<'a, JR<Value>>;
    /// How open this workspace's terminal is (Settings › Security): "open" (the default, the Mac's
    /// own terminal, founder decision 2026-11-30), or a fenced level a workspace names: "protected",
    /// "ask" or "strict".
    fn terminal(&self) -> String {
        earendel_sandbox::terminal::DEFAULT_LEVEL.to_string()
    }
    /// One command line run in the open terminal whatever the level: the person said yes to this
    /// one command in «ask». A workspace without levels runs it as any other.
    fn run_shell_open<'a>(&'a self, line: Value, cancel: Value, timeout: Value, stdin: Value) -> Fut<'a, JR<Value>> {
        self.run_shell(line, cancel, timeout, stdin)
    }
    /// The project files that are no sources (a picture a program drew, a database): rows like
    /// `list_files`. The journal follows them beside the sources.
    fn list_other_files(&self) -> JR<Value> {
        Ok(Value::Array(Vec::new()))
    }
    /// The project's listed files copied into `copy_root`, a new folder under the project's host
    /// folder (a builder's copy), the way the volume allows: clones on APFS, which cost no time and
    /// no disk. `{"files": n, "how": "cloned"|"copied"}`; None when this workspace cannot, and the
    /// caller writes the files into the copy itself.
    fn clone_into(&self, _copy_root: &std::path::Path) -> JR<Option<Value>> {
        Ok(None)
    }
    /// Every file the journal follows (sources and other files) as path → sha256, from one walk;
    /// None when this workspace has no faster way than `list_files` and `list_other_files`.
    fn manifest(&self) -> JR<Option<std::collections::BTreeMap<String, String>>> {
        Ok(None)
    }
    /// Only Open can opt into a live input pipe. Never fall back to a normal start.
    fn start_interactive_shell(&self, _line: &str, _timeout: f64) -> JR<Option<std::sync::Arc<dyn Background>>> {
        Ok(None)
    }
    /// A shell line started in the background (docs/design/tool-parity.md G4): it runs in the
    /// same sandbox as `run_shell` while the job keeps working. None: this workspace cannot.
    fn start_shell(&self, _line: &str, _timeout: f64, _stdin: Option<Vec<u8>>) -> JR<Option<std::sync::Arc<dyn Background>>> {
        Ok(None)
    }
    /// [`Self::start_shell`] for a foreground command the job waits for and may move to the
    /// background (`developer_tools::HANDOVER`): the run is stopped once it printed nothing and used
    /// no CPU for `idle_s` seconds. A background command started by the model has no such stop.
    fn start_shell_idle(&self, line: &str, timeout: f64, stdin: Option<Vec<u8>>, _idle_s: f64) -> JR<Option<std::sync::Arc<dyn Background>>> {
        self.start_shell(line, timeout, stdin)
    }
    /// What a background `line` needs before it starts (the project's venv), made off the job's
    /// event loop: `start_shell` then starts the command alone (audit 2026-11-29).
    fn prepare_background<'a>(&'a self, _line: &'a str) -> Fut<'a, JR<()>> {
        Box::pin(async { Ok(()) })
    }
    fn observe_app<'a>(&'a self, seconds: Value, keys: Value, cancel: Value, screen: Value, screen_after: Value) -> Fut<'a, JR<Value>>;
    /// `check_web(path, steps, cancel)`: open the project's page in the host's browser and run
    /// the steps (Rust workspace only; `has("check_web")` is false elsewhere).
    fn check_web<'a>(&'a self, _path: Value, _steps: Value, _cancel: Value, _print: bool) -> Fut<'a, JR<Value>> {
        Box::pin(async { Ok(serde_json::json!({"ok": false, "reason": "web_check_unavailable", "steps": [], "console": [], "text": ""})) })
    }
    fn remove_output(&self, path: &str) -> JR<()>;
    fn write_output(&self, path: &str, data: &Value) -> JR<()>;
    fn remove_stray_outputs(&self) -> JR<Value>;
    /// Before a delivery: a page's `earendel:three/…` address becomes the relative path of the
    /// project's own copy, placed beside it (sandbox `bring_libraries`). The paths written.
    fn bring_libraries(&self) -> JR<Value> {
        Ok(json!([]))
    }
    fn install_package(&self, name: &Value, ecosystem: &Value) -> JR<Value>;
    fn package_app(&self) -> JR<()>;
    fn package_swift_app(&self, _files: Vec<(String, String)>) -> Fut<'_, JR<Value>> {
        Box::pin(async { Ok(Value::Bool(false)) })
    }
    fn export_zip(&self) -> JR<Value>;
    fn export_declared_archive(&self, _name: &str, _digest: &str) -> JR<(Value, bool)> {
        self.export_zip().map(|bytes| (bytes, false))
    }
    fn read_memory(&self) -> JR<Value>;
    fn write_memory(&self, text: &str) -> JR<()>;
    /// The imported project's recipe (`.earendel/recipe.json`), None when it has none.
    fn read_recipe(&self) -> JR<Option<Value>> {
        Ok(None)
    }
    /// The project's AGENTS.md / CLAUDE.md (name, text); none by default.
    fn agent_instructions(&self) -> Vec<(&'static str, String)> {
        Vec::new()
    }
    /// `workspace.run_recipe(step, cancel, timeout)`: one recipe step in the sandbox.
    fn run_recipe<'a>(&'a self, _step: Value, _cancel: Value, _timeout: Value) -> Fut<'a, JR<Value>> {
        Box::pin(async { Ok(serde_json::json!({"ok": false, "reason": "recipe_missing"})) })
    }
    /// `workspace.data_store().inspect(data_id)`.
    fn data_inspect(&self, data_id: &Value) -> JR<Value>;
    fn discard_migration(&self, stage: &Value) -> JR<()>;
    fn promote_migration(&self, stage: &Value, cancel: Value) -> JR<Value>;
    fn recover_migration_promotion(&self, stage: &Value) -> JR<Value>;
    fn stage_migration<'a>(&'a self, data_id: Value, version: Value, path: Value, cancel: Value, timeout: Value) -> Fut<'a, JR<Value>>;
    /// A fresh `Workspace(root)` for the acceptance oracle.
    fn open_fresh<'a>(&'a self, root: &'a std::path::Path) -> Fut<'a, JR<Box<dyn Workspace + 'a>>>;
}

/// The job's `asyncio.Event`.
pub trait Cancel {
    fn is_set(&self) -> bool;
    fn set(&self);
    /// The event as the workspace receives it (`cancel_event=`).
    fn as_value(&self) -> Value;
}

/// `time.monotonic()`: the same clock as CPython on macOS (mach_absolute_time, which is
/// CLOCK_UPTIME_RAW), so deadlines set from Python compare correctly.
pub fn monotonic() -> f64 {
    #[cfg(target_os = "macos")]
    {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: clock_gettime writes into the timespec we own.
        unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: clock_gettime writes into the timespec we own.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    }
}
