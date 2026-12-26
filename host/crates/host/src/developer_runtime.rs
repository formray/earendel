//! Port of `scripts/developer_runtime.py`: authenticated host integration for developer.project
//! jobs and real artifacts.
//!
//! One developer turn, from the chat request to its terminal message: the saved branch read from
//! Open WebUI (continuations), admission (owner directory, job records, the workspace, the engine
//! choice and the job), the job run with its progress events and live view, the authenticated
//! upload and read-back of the result, the result card, the Desktop copy, the receipts, and the
//! release of the WebUI activity. Every failure path ends the turn with its receipt and a
//! terminal message.
//!
//! The Python module is asyncio code that shares the task loop's turn dicts, tasks and events.
//! Here it is synchronous code over one host interface, [`Env`]: the task loop (`loop`), the
//! objects it hands over (turn dicts, the writer, tasks, events, the job, the workspace), the
//! module globals a test may replace (`patch.object(runtime, 'upload', ...)`: a replaced name is
//! called instead of the Rust function), Open WebUI's HTTP API ([`Env::exchange`], with the Rust
//! client in [`webui`]), and the neighbours being ported in parallel (sessions, REA job). In the
//! bridge every host object is the Python object of the unchanged tests; [`Rt`] keeps asyncio's
//! two rules that decide behaviour here:
//!
//! - **cancellation** reaches the coroutine at its next await, once (the host delivers it at the
//!   next awaited call: [`RtErr::Cancelled`]); the `except CancelledError` branches then await
//!   their cleanup normally;
//! - **`asyncio.timeout` scopes** ([`Rt::with_timeout`]) bound every await inside them; an
//!   expired scope surfaces as [`RtErr::Expired`] until its own scope turns it into TimeoutError,
//!   so an inner `except TimeoutError` never catches an outer deadline, as in Python.

use earendel_core::developer_contract::Field;
pub mod answer;
pub mod jobs;
pub mod learn;
pub mod live;
pub mod missing_tools;
pub mod py;
pub mod queue;

/// At most this long, at a Stop, for the host's checks on the files written so far (final2,
/// 2026-11-25: a stopped job was neither built nor checked).
pub const STOP_FACTS_S: f64 = 30.0;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod media_tests;
#[cfg(test)]
mod answer_tests;

pub use jobs::JobChoice;

use crate::language::{tr, trf};
use crate::chat_agent::support::monotonic;
use earendel_core::developer_context::pyobj;
use earendel_core::developer_intent as di;
use earendel_job::jobs_py as jp;
use earendel_sandbox::check_profile::CheckProfile;
use pycompat::json::Dumps;
use pycompat::pyre;
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};

/// `SOURCE_FINALIZATION_SECONDS` (module constant; the bridge reads the module's current value).
pub const SOURCE_FINALIZATION_SECONDS: i64 = 10;
/// `developer_memory.PREFERENCES_FILE`.
pub use earendel_core::developer_memory::PREFERENCES_FILE;

const CANCELLED_HOLD: &str = "Il progetto è conservato. Se la chat mostra ancora il lavoro in corso, riaprila dall’elenco delle chat.";

// ---------------------------------------------------------------------------------------------
// Exceptions

/// A Python exception: its classes (most derived first), `str(error)`, and in the bridge the id
/// of the original object (re-raised unchanged when it leaves the port).
#[derive(Debug, Clone, PartialEq)]
pub struct Exc {
    pub kinds: Vec<String>,
    pub message: String,
    pub id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RtErr {
    Exc(Exc),
    /// `asyncio.CancelledError`.
    Cancelled,
    /// The cancellation an expired `asyncio.timeout` scope (by id) delivered; it becomes a
    /// TimeoutError only at that scope's exit. `0` while no scope has claimed it yet.
    Expired(u64),
}

pub type R<T> = Result<T, RtErr>;

fn kinds_of(kind: &str) -> Vec<&'static str> {
    match kind {
        "TypeError" => vec!["TypeError"],
        "AttributeError" => vec!["AttributeError"],
        "KeyError" => vec!["KeyError", "LookupError"],
        "IndexError" => vec!["IndexError", "LookupError"],
        "RuntimeError" => vec!["RuntimeError"],
        "AssertionError" => vec!["AssertionError"],
        "NotImplementedError" => vec!["NotImplementedError", "RuntimeError"],
        _ => vec![],
    }
}

impl RtErr {
    pub fn new(kinds: &[&str], message: impl Into<String>) -> RtErr {
        RtErr::Exc(Exc { kinds: kinds.iter().map(|k| k.to_string()).collect(), message: message.into(), id: None })
    }

    pub fn value(message: impl Into<String>) -> RtErr {
        RtErr::new(&["ValueError", "Exception", "BaseException"], message)
    }

    pub fn timeout(message: impl Into<String>) -> RtErr {
        RtErr::new(&["TimeoutError", "OSError", "Exception", "BaseException"], message)
    }

    /// An exception no `except (OSError, ValueError)` catches.
    pub fn raise(kind: &str, message: impl Into<String>) -> RtErr {
        let mut kinds = vec![kind.to_string()];
        kinds.extend(kinds_of(kind).into_iter().skip(1).map(str::to_string));
        kinds.extend(["Exception".to_string(), "BaseException".to_string()]);
        RtErr::Exc(Exc { kinds, message: message.into(), id: None })
    }

    /// `KeyError(key)`: `str()` is the key's repr.
    pub fn key(key: &str) -> RtErr {
        RtErr::raise("KeyError", pyobj::repr(&Value::String(key.to_string())))
    }

    pub fn is(&self, kind: &str) -> bool {
        matches!(self, RtErr::Exc(e) if e.kinds.iter().any(|k| k == kind))
    }

    /// `except (OSError, ValueError, TimeoutError)` (TimeoutError is an OSError).
    pub fn caught(&self) -> bool {
        self.is("OSError") || self.is("ValueError")
    }

    /// `except Exception`.
    pub fn exception(&self) -> bool {
        matches!(self, RtErr::Exc(_))
    }

    pub fn type_name(&self) -> String {
        match self {
            RtErr::Exc(e) => e.kinds.first().cloned().unwrap_or_else(|| "Exception".into()),
            _ => "CancelledError".into(),
        }
    }

    pub fn message(&self) -> String {
        match self {
            RtErr::Exc(e) => e.message.clone(),
            _ => String::new(),
        }
    }
}

/// `try: body finally: cleanup` (an exception in the cleanup replaces the body's outcome).
fn finally<T>(body: R<T>, cleanup: R<()>) -> R<T> {
    match cleanup {
        Err(e) => Err(e),
        Ok(()) => body,
    }
}

// ---------------------------------------------------------------------------------------------
// The host

/// How a host callable is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// `f(...)`.
    Sync,
    /// `await f(...)`.
    Await,
    /// `await asyncio.to_thread(f, ...)`.
    Thread,
}

/// A module global as the code reads it at call time: `native` while it is still this module's
/// own function (or constant), else the replacement to call.
#[derive(Debug, Clone, PartialEq)]
pub struct Global {
    pub value: Value,
    pub native: bool,
}

/// Everything `developer_runtime` reaches outside itself. Host objects are `Value`s: plain JSON
/// for data, tagged references (`{"\0py": "object", ...}`) for objects the host keeps.
pub trait Env {
    fn attach_cloud_hold(&self, _turn: &Value, _hold: crate::cloud_projects::CloudHold) -> R<()> {
        Err(RtErr::value("cloud job requires a native turn"))
    }

    fn release_cloud_hold(&self, _turn: &Value) {}

    fn cloud_project_hold(&self, request: &Value) -> Result<Value, String> { crate::cloud_projects::engine_hold(request) }
    /// `target.method(*args, **kwargs)` (`target(...)` without a method) in `mode`; an awaited
    /// call is bounded by `timeout` seconds when given (expiry: [`RtErr::Expired`]).
    fn call(&self, target: &Value, method: Option<&str>, args: Vec<Value>, kwargs: Map<String, Value>, mode: Mode, timeout: Option<f64>) -> R<Value>;
    /// An awaited call whose result is also kept as a reference (`result.pop(...)` mutates it).
    fn call_keep(&self, target: &Value, method: Option<&str>, timeout: Option<f64>) -> R<(Value, Value)>;
    /// A plain call whose result keeps dicts as references (`owned, turn = loop.begin_turn(...)`).
    fn call_refs(&self, target: &Value, method: &str, args: Vec<Value>) -> R<Value>;
    /// `obj.get(key)`, `obj[key]`; `refs` returns dicts as references (turns).
    fn get(&self, obj: &Value, key: &Value, refs: bool) -> R<Value>;
    /// Look up a Rust field name. Environments that only implement the value-based protocol
    /// receive the same string key and reference request.
    fn get_named(&self, obj: &Value, key: &str, refs: bool) -> R<Value> {
        self.get(obj, &Value::String(key.to_owned()), refs)
    }
    fn item(&self, obj: &Value, key: &str, refs: bool) -> R<Value>;
    fn set_item(&self, obj: &Value, key: &str, value: Value) -> R<()>;
    fn update(&self, obj: &Value, fields: Map<String, Value>) -> R<()>;
    fn pop(&self, obj: &Value, key: &str) -> R<Value>;
    /// `list(obj.values())`, dicts as references.
    fn values(&self, obj: &Value) -> R<Vec<Value>>;
    /// `getattr(obj, name)` or with a default.
    fn attr(&self, obj: &Value, name: &str, default: Option<Value>, refs: bool) -> R<Value>;
    fn set_attr(&self, obj: &Value, name: &str, value: Value) -> R<()>;
    fn has_attr(&self, obj: &Value, name: &str) -> R<bool>;
    fn callable(&self, obj: &Value) -> R<bool>;
    /// `str(obj)`.
    fn str(&self, obj: &Value) -> R<String>;
    /// `a is b`.
    fn same(&self, a: &Value, b: &Value) -> bool;

    fn global(&self, name: &str) -> Global;
    /// `asyncio.current_task()` of the calling coroutine.
    fn current_task(&self) -> Value;
    /// `asyncio.create_task(function(*args, **kwargs))`.
    fn create_task(&self, function: &Value, args: Vec<Value>, kwargs: Map<String, Value>) -> R<Value>;
    /// A host callable running this module's internal function `name` with `bound` arguments
    /// (`notify`, `observe_progress`, the cleanup of `finish_owned`).
    fn closure(&self, name: &str, bound: Map<String, Value>, is_async: bool) -> R<Value>;
    /// `task.add_done_callback(lambda done: finish_owned(*args, done))`.
    /// A new empty dict the host keeps (a closure's mutable cell).
    fn new_dict(&self) -> R<Value>;
    fn on_done_finish_owned(&self, task: &Value, args: Vec<Value>) -> R<()>;
    /// `await asyncio.wait_for(asyncio.shield(task), timeout)`.
    fn wait_task(&self, task: &Value, timeout: f64) -> R<()>;
    /// `await asyncio.sleep(seconds)`.
    fn sleep(&self, seconds: &Value) -> R<()>;
    /// `async with lock` entry and exit.
    fn acquire(&self, lock: &Value) -> R<()>;
    fn release(&self, lock: &Value) -> R<()>;

    fn environ(&self, key: &str) -> R<Option<String>>;
    /// `Path.home()`.
    fn home(&self) -> R<String>;
    /// `developer_intent`'s route memo.
    fn routes(&self) -> R<di::Routes>;
    /// `developer_settings.engine()`.
    fn engine(&self) -> R<Value>;
    /// `heavy_model.MODEL`, `heavy_model.inventory()`.
    fn heavy_model(&self) -> R<Value>;
    fn heavy_inventory(&self) -> R<Value>;
    /// The job class Python builds for `choice` (`DeveloperJob`, or the tool loop with review v2).
    fn job_class(&self, choice: &JobChoice) -> R<Value>;
    /// `developer_workspace.Workspace(root)`.
    fn workspace(&self, root: &str) -> R<Value>;
    /// `developer_sessions.sessions()` and the three controller calls the runtime makes.
    fn sessions_stop_project(&self, root: &str) -> R<()>;
    fn sessions_migration_binding(&self, user: &Value, slug: &Value) -> R<Value>;
    fn sessions_project(&self, user: &Value, slug: &Value) -> R<Value>;
    /// `rea_job.run_owned`, `rea_job.AGGREGATE_EXPLANATION_MODE`.
    fn rea_runner(&self) -> R<Value>;
    fn rea_aggregate_mode(&self) -> R<Value>;

    /// `await loop.exchange(method, path, headers, body[, timeout=...])`: Open WebUI's API, inside
    /// a timeout scope with `scope` seconds left. Answers `(status, raw body)`.
    #[allow(clippy::too_many_arguments)]
    fn exchange(&self, lp: &Value, method: &str, path: &str, headers: &Value, body: Option<Vec<u8>>, timeout: Option<f64>, scope: Option<f64>)
        -> R<(Value, Value)>;

    /// `developer_skill_learning.after_job(job_id, result, history, request, runtime, model,
    /// brief=brief)` (M1.24; [`learn`]). A host without skill learning does nothing.
    fn learning_after_job(&self, args: Vec<Value>, brief: Value) -> R<()> {
        let _ = (args, brief);
        Ok(())
    }
    /// The rest of `learn_after_job`: unless `loop` is None or a drain still runs, start
    /// `drain(idle, lease=ADMISSION)` and keep it in `_LEARNING`.
    fn learning_drain(&self, lp: &Value) -> R<()> {
        let _ = lp;
        Ok(())
    }
    /// `yield_learning()`: cancel every running drain; how many.
    fn learning_yield(&self) -> R<i64> {
        Ok(0)
    }
}

// ---------------------------------------------------------------------------------------------
// One coroutine: the env and its timeout scopes

pub struct Rt<'e> {
    pub env: &'e dyn Env,
    scopes: RefCell<Vec<(u64, f64)>>,
    next: Cell<u64>,
    /// The function the host called: it runs its own body whatever its global now names.
    entry: RefCell<Option<String>>,
}

static NEXT_SCOPE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl<'e> Rt<'e> {
    pub fn new(env: &'e dyn Env) -> Rt<'e> {
        Rt { env, scopes: RefCell::new(Vec::new()), next: Cell::new(0), entry: RefCell::new(None) }
    }

    /// The host called `function` itself (its proxy): its first dispatch runs the Rust body.
    pub fn enter(&self, function: &str) {
        *self.entry.borrow_mut() = Some(function.to_string());
    }

    /// `async with asyncio.timeout(seconds): body`.
    pub fn with_timeout<T>(&self, seconds: f64, body: impl FnOnce() -> R<T>) -> R<T> {
        let id = NEXT_SCOPE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.next.set(id);
        self.scopes.borrow_mut().push((id, monotonic() + seconds));
        let result = body();
        self.scopes.borrow_mut().retain(|(scope, _)| *scope != id);
        match result {
            Err(RtErr::Expired(scope)) if scope == id => Err(RtErr::timeout("")),
            other => other,
        }
    }

    /// The scope whose deadline bounds the next await, with its remaining seconds.
    fn window(&self) -> Option<(u64, f64)> {
        let scopes = self.scopes.borrow();
        let (id, deadline) = scopes.iter().copied().min_by(|a, b| a.1.total_cmp(&b.1))?;
        Some((id, deadline - monotonic()))
    }

    fn claim(&self, error: RtErr, window: Option<(u64, f64)>) -> RtErr {
        match (error, window) {
            (RtErr::Expired(0), Some((id, _))) => RtErr::Expired(id),
            (RtErr::Expired(0), None) => RtErr::timeout(""),
            (other, _) => other,
        }
    }

    pub fn awaited(&self, target: &Value, method: Option<&str>, args: Vec<Value>, kwargs: Map<String, Value>) -> R<Value> {
        let window = self.window();
        self.env.call(target, method, args, kwargs, Mode::Await, window.map(|w| w.1)).map_err(|e| self.claim(e, window))
    }

    pub fn awaited_keep(&self, target: &Value, method: Option<&str>) -> R<(Value, Value)> {
        let window = self.window();
        self.env.call_keep(target, method, window.map(|w| w.1)).map_err(|e| self.claim(e, window))
    }

    pub fn in_thread(&self, target: &Value, method: Option<&str>, args: Vec<Value>) -> R<Value> {
        let window = self.window();
        self.env.call(target, method, args, Map::new(), Mode::Thread, window.map(|w| w.1)).map_err(|e| self.claim(e, window))
    }

    pub fn sync(&self, target: &Value, method: Option<&str>, args: Vec<Value>) -> R<Value> {
        self.env.call(target, method, args, Map::new(), Mode::Sync, None)
    }

    pub fn sync_kw(&self, target: &Value, method: Option<&str>, args: Vec<Value>, kwargs: Map<String, Value>) -> R<Value> {
        self.env.call(target, method, args, kwargs, Mode::Sync, None)
    }

    pub fn sleep(&self, seconds: &Value) -> R<()> {
        self.env.sleep(seconds)
    }

    /// `await loop.exchange(...)` inside the current scopes.
    pub fn exchange(&self, lp: &Value, method: &str, path: &str, headers: &Value, body: Option<Vec<u8>>, timeout: Option<f64>) -> R<(Value, Value)> {
        let window = self.window();
        self.env.exchange(lp, method, path, headers, body, timeout, window.map(|w| w.1)).map_err(|e| self.claim(e, window))
    }

    // -- objects -------------------------------------------------------------------------------

    /// `obj.get(key)`.
    pub fn get(&self, obj: &Value, key: &str) -> R<Value> {
        if py::is_ref(obj) {
            return self.env.get_named(obj, key, false);
        }
        py::dget(obj, key)
    }

    /// `obj.get(key)` returning a dict as a reference.
    pub fn get_ref(&self, obj: &Value, key: &str) -> R<Value> {
        if py::is_ref(obj) {
            return self.env.get_named(obj, key, true);
        }
        py::dget(obj, key)
    }

    /// `obj[key]`.
    pub fn item(&self, obj: &Value, key: &str) -> R<Value> {
        if py::is_ref(obj) {
            return self.env.item(obj, key, false);
        }
        py::ditem(obj, key)
    }

    pub fn set(&self, obj: &Value, key: &str, value: Value) -> R<()> {
        self.env.set_item(obj, key, value)
    }

    pub fn update(&self, obj: &Value, pairs: Vec<(&str, Value)>) -> R<()> {
        self.env.update(obj, pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    pub fn attr(&self, obj: &Value, name: &str) -> R<Value> {
        self.env.attr(obj, name, None, false)
    }

    pub fn attr_ref(&self, obj: &Value, name: &str) -> R<Value> {
        self.env.attr(obj, name, None, true)
    }

    /// `getattr(obj, name, None)`.
    pub fn attr_or_none(&self, obj: &Value, name: &str) -> R<Value> {
        if obj.is_null() {
            return Ok(Value::Null);
        }
        self.env.attr(obj, name, Some(Value::Null), false)
    }

    pub fn set_attr(&self, obj: &Value, name: &str, value: Value) -> R<()> {
        self.env.set_attr(obj, name, value)
    }

    pub fn has_attr(&self, obj: &Value, name: &str) -> R<bool> {
        if !py::is_ref(obj) {
            return Ok(false);
        }
        self.env.has_attr(obj, name)
    }

    /// `str(value)`.
    pub fn str(&self, v: &Value) -> R<String> {
        if py::is_ref(v) {
            return self.env.str(v);
        }
        Ok(py::str_of(v))
    }

    /// `obj[a][b]` on values or references.
    fn item_any(&self, obj: &Value, key: &str) -> R<Value> {
        self.item(obj, key)
    }

    /// The replacement to call for the module function `name`, or `None` when its Rust body
    /// runs (counted: [`native_counts`]).
    pub(crate) fn global(&self, name: &str) -> Option<Value> {
        let entered = self.entry.borrow().as_deref() == Some(name);
        if entered {
            *self.entry.borrow_mut() = None;
        }
        let g = self.env.global(name);
        if entered || g.native {
            count_native(name);
            return None;
        }
        Some(g.value)
    }

    /// A module global's current value (a class, the admission lock, the runner).
    pub(crate) fn module_value(&self, name: &str) -> Value {
        self.env.global(name).value
    }

    fn call_global(&self, value: &Value, args: Vec<Value>, kwargs: Map<String, Value>, mode: Mode) -> R<Value> {
        match mode {
            Mode::Await => self.awaited(value, None, args, kwargs),
            Mode::Thread => self.in_thread(value, None, args),
            Mode::Sync => self.sync_kw(value, None, args, kwargs),
        }
    }

    fn cancelled_text(&self, lp: &Value) -> R<Value> {
        self.attr(lp, "CANCELLED")
    }

    fn projects_base(&self) -> R<String> {
        let base = match self.env.environ("EARENDEL_PROJECTS_DIR")? {
            Some(dir) => dir,
            None => match self.env.environ("EARENDEL_SUPPORT_DIR")? {
                Some(support) if !support.is_empty() => py::join(&support, "Projects"),
                _ => py::join(&self.env.home()?, "Library/Application Support/Earendel/Projects"),
            },
        };
        if crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(std::path::Path::new(&base)) {
            return Err(RtErr::raise("PermissionError", format!("test isolation: refusing the real Earendel support folder ({base})")));
        }
        Ok(py::normalize(&base))
    }

    fn auth_from(&self, lp: &Value, headers: &Value) -> R<Value> {
        self.sync(lp, Some("auth_from"), vec![headers.clone()])
    }

    /// `writer.write(loop.reply(status, json.dumps(body))); await writer.drain(); return True`.
    fn respond(&self, lp: &Value, writer: &Value, status: i64, body: &Value) -> R<bool> {
        let text = py::dumps(body, &Dumps::default())?;
        let reply = self.sync(lp, Some("reply"), vec![json!(status), json!(text)])?;
        self.sync(writer, Some("write"), vec![reply])?;
        self.awaited(writer, Some("drain"), vec![], Map::new())?;
        Ok(true)
    }

    /// `await loop.declare_message(chat_id, message_id, auth, text, **kwargs)`.
    fn declare(&self, lp: &Value, args: Vec<Value>, kwargs: Vec<(&str, Value)>) -> R<Value> {
        self.awaited(lp, Some("declare_message"), args, kwargs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    fn active(&self, lp: &Value) -> R<Value> {
        self.attr_ref(lp, "ACTIVE")
    }

    fn active_get(&self, lp: &Value, key: &Value) -> R<Value> {
        let active = self.active(lp)?;
        self.env.get(&active, key, true)
    }

    fn active_pop(&self, lp: &Value, key: &Value) -> R<()> {
        let active = self.active(lp)?;
        self.env.call(&active, Some("pop"), vec![key.clone(), Value::Null], Map::new(), Mode::Sync, None).map(|_| ())
    }

    fn turn_busy(&self, lp: &Value, turn: &Value) -> R<bool> {
        Ok(py::truthy(&self.sync(lp, Some("turn_busy"), vec![turn.clone()])?))
    }

    fn remember(&self, lp: &Value, turn: &Value) -> R<()> {
        self.sync(lp, Some("remember"), vec![turn.clone()]).map(|_| ())
    }

    /// `turn.get('diagnostics')` when truthy.
    fn trace(&self, turn: &Value) -> R<Option<Value>> {
        let trace = self.get(turn, "diagnostics")?;
        Ok(if py::truthy(&trace) { Some(trace) } else { None })
    }

    fn emit(&self, trace: &Value, kind: &str, fields: Vec<(&str, Value)>) -> R<()> {
        let kwargs = fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        self.sync_kw(trace, Some("emit"), vec![json!(kind)], kwargs).map(|_| ())
    }

    fn event_set(&self, event: &Value) -> R<()> {
        self.sync(event, Some("set"), vec![]).map(|_| ())
    }

    fn headers_with(&self, auth: &Value, extra: &[(&str, &str)]) -> R<Value> {
        let Some(map) = jp::plain_dict(auth) else {
            return Err(RtErr::raise("TypeError", format!("'{}' object is not a mapping", py::type_name(auth))));
        };
        let mut map = map.clone();
        for (k, v) in extra {
            map.insert((*k).into(), json!(v));
        }
        Ok(Value::Object(map))
    }
}

static NATIVE_COUNTS: std::sync::Mutex<std::collections::BTreeMap<String, u64>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

fn count_native(name: &str) {
    let mut counts = NATIVE_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    *counts.entry(name.to_string()).or_insert(0) += 1;
}

/// How often each module function's Rust body ran in this process (test tooling).
pub fn native_counts() -> Value {
    let counts = NATIVE_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    Value::Object(counts.iter().map(|(k, v)| (k.clone(), json!(v))).collect())
}

fn kw(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

fn s(text: &str) -> Value {
    Value::String(text.to_string())
}

/// `uuid.uuid4().hex`.
pub fn uuid4_hex() -> String {
    earendel_sandbox::exec::uuid4_hex()
}

/// `str(uuid.uuid4())`.
pub fn uuid4() -> String {
    let h = uuid4_hex();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// `re.fullmatch(r'[0-9a-fA-F-]{36}', window)`.
fn window_ok(v: &Value) -> bool {
    v.as_str().is_some_and(|s| s.chars().count() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
}

// ---------------------------------------------------------------------------------------------
// Pure functions

/// `project_request(body)`: pure capability selection; a REA request never grants developer
/// actions.
pub fn project_request(body: &Value, routes: &di::Routes) -> Value {
    if let Some(rea) = earendel_core::rea_intent::rea_request(body) {
        if py::truthy(&rea) {
            return rea;
        }
    }
    let mut contract = di::developer_request(body, true, routes).unwrap_or(Value::Null);
    // The level the person picked in the chat for this job (completion.rs; earendel_core::thinking).
    if let (Some(level), Value::Object(c)) = (body.get(crate::chat_agent::JOB_THINKING_KEY).and_then(Value::as_str), &mut contract) {
        c.insert("thinking".into(), json!(level));
    }
    contract
}

/// `is_rea(contract)`.
pub fn is_rea(contract: &Value) -> bool {
    py::is_dict(contract) && py::dget(contract, Field::SkillId.name()).is_ok_and(|v| v == json!("rea.static.feature"))
}

/// `support_receipt(value)`: persist host tool identities only, never model instructions or
/// caller roots.
pub fn support_receipt(value: &Value) -> Value {
    let Some(dict) = py::DictRef::from_value(value) else { return Value::Null };
    let field = |key| dict.get(key).unwrap_or(&Value::Null);
    let path = field("path");
    let source = field("source_sha256");
    let workspace = field("workspace_sha256");
    if path != "earendel_macos.rs" || !py::hex64(source) || !py::hex64(workspace) {
        return Value::Null;
    }
    json!({"path": path, "source_sha256": source, "workspace_sha256": workspace})
}

/// `review_receipt(job)` over `getattr(job, 'review_report', None)`: current job evidence only;
/// never inherited from a caller/ancestor receipt.
pub fn review_receipt_of(value: &Value) -> Value {
    const HASHES: [&str; 4] = ["review_fingerprint", "source_fingerprint", "request_sha256", "summary_sha256"];
    let Some(dict) = py::DictRef::from_value(value) else { return Value::Null };
    let field = |key| dict.get(key).unwrap_or(&Value::Null);
    if field("state") != "model_review_completed"
        || !field("finish").is_boolean()
        || HASHES.iter().any(|key| !py::hex64(field(key)))
        || field("acceptance_verified").as_bool() != Some(false)
        || field("execution_observed").as_bool() != Some(false)
        || field("model").as_str().is_none_or(|model| model.chars().count() > 128)
    {
        return Value::Null;
    }
    let mut out = Map::new();
    for key in ["state", "finish", "model"].into_iter().chain(HASHES).chain(["acceptance_verified", "execution_observed"]) {
        out.insert(key.into(), field(key).clone());
    }
    Value::Object(out)
}

/// `project_continuation(text)`.
pub fn project_continuation(text: &Value) -> bool {
    let intent = di::normalize_developer_intent(text);
    let continuation = pyre!(
        r"(?:puoi\s+|per favore\s+)?(?:ok|s[iì]|vai|procedi|continua|metti|salva|compila|avvia|esegui|lancia|modific\w*|aggiorn\w*|corregg\w*|ripar\w*|aggiung\w*)\b",
        pycompat::re::I
    )
    .is_match(&intent);
    let creation = pyre!(
        r"(?:(?:ok|s[iì]|bene)[,!. ]*)?(?:puoi\s+|per favore\s+)?(?:crea\w*|costruisc\w*|genera\w*|realizz\w*|svilupp\w*|implement\w*|create|make|develop)\b",
        pycompat::re::I
    )
    .is_match(&intent);
    continuation && !creation
}

/// `delivery_headline(verification, concerns, acceptance)`: the first sentence of a delivery,
/// written by the host (`developer_checker::headline`). "Progetto verificato" only when the
/// independent checker observed the acceptance contract passing on the delivered source and no
/// review concern is open (2026-10-28: "verificato" had meant only "no review concern").
pub fn delivery_headline(verification: &Value, concerns: &Value, acceptance: &Value) -> R<String> {
    let verification = py::str_of(verification);
    if py::truthy(concerns) && !concerns.is_string() {
        return Err(RtErr::raise("AttributeError", format!("'{}' object has no attribute 'replace'", py::type_name(concerns))));
    }
    earendel_job::developer_checker::headline(&verification, concerns, acceptance).map_err(|e| RtErr::raise("ValueError", e.message().to_string()))
}

/// `acceptance_receipt(result)`: the checker's verdict as the receipt keeps it.
pub fn acceptance_receipt(result: &Value) -> Vec<(&'static str, Value)> {
    let acceptance = result.get("acceptance").filter(|v| v.is_object()).cloned().unwrap_or(json!({}));
    let g = |k: &str| acceptance.get(k).cloned().unwrap_or(Value::Null);
    let state = if py::truthy(&g("state")) { g("state") } else { json!("absent") };
    vec![
        ("labelled_verified", json!(earendel_job::developer_checker::labelled_verified(result))),
        ("acceptance", json!({"state": state, "reason": g("reason"),
                              "checks": acceptance.get("checks").cloned().unwrap_or(json!(0)),
                              "ran": acceptance.get("ran").cloned().unwrap_or(json!(0))})),
    ]
}

/// `shell_path(path, home)`: a folder as a person types it in the Terminal, `~` for the home folder
/// and special characters escaped (`~/Library/Application\ Support/…`). Shown only to the person,
/// in their own chat.
pub fn shell_path(path: &str, home: &str) -> String {
    let base = pycompat::text::rstrip_chars(home, "/");
    let mut text = path.to_string();
    if !home.is_empty() && (path == home || path.starts_with(&format!("{base}/"))) {
        text = format!("~{}", &path[base.len()..]);
    }
    pycompat::pyre!(r"([^\w@%+=:,./~-])").sub(r"\\\1", &text, 0)
}

/// Arc's own account of the change, labelled as such, before the download line (rc1 row 34: a
/// question about an attached script got the corrected file and no word on what was wrong).
/// Arc's account keeps its lines (paragraphs, headings, lists: prova guidata 2026-11-27, «pong»),
/// spaces at line ends and runs of blank lines dropped; a long one is cut at a line, with «…».
const SUMMARY_CHARS: usize = 2400;

/// A job chat's title: a real one stays; Open WebUI's placeholder («New Chat», «Nuova chat») or none
/// becomes the request's opening words, like a chat the host creates (prova guidata 2026-11-28).
pub fn job_chat_title(current: &str, request: &str) -> String {
    let current = current.trim();
    if current.is_empty() || current.eq_ignore_ascii_case("new chat") || current.eq_ignore_ascii_case("nuova chat") {
        return crate::chat_commands::titled(request, tr("Progetto locale"));
    }
    current.to_string()
}

pub fn with_summary(text: &str, summary: &Value) -> String {
    let raw = summary.as_str().unwrap_or("");
    let mut lines: Vec<String> = Vec::new();
    for line in raw.lines().map(|l| l.trim_end().to_string()) {
        if line.trim().is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(if line.trim().is_empty() { String::new() } else { line });
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        return text.to_string();
    }
    let one_line = lines.len() == 1;
    let mut kept = String::new();
    let mut cut = false;
    for line in &lines {
        if kept.chars().count() + line.chars().count() + 1 > SUMMARY_CHARS {
            cut = true;
            break;
        }
        if !kept.is_empty() {
            kept.push('\n');
        }
        kept.push_str(line);
    }
    if kept.is_empty() {
        kept = lines[0].chars().take(SUMMARY_CHARS).collect();
        cut = true;
    }
    if cut {
        kept = format!("{}\n…", kept.trim_end());
        if one_line {
            kept = kept.replace("\n…", "…");
        }
    }
    let tail = tr("\n\nSe vuoi una copia, usa Scarica.");
    match (text.strip_suffix(tail), one_line) {
        (Some(head), true) => trf!("{}\n\nCosa ho fatto: {}{}", head, kept, tail),
        (None, true) => trf!("{}\n\nCosa ho fatto: {}", text, kept),
        (Some(head), false) => trf!("{}\n\nCosa ho fatto:\n\n{}{}", head, kept, tail),
        (None, false) => trf!("{}\n\nCosa ho fatto:\n\n{}", text, kept),
    }
}

/// [`with_summary`] for a delivery with its checker verdict: when nobody saw the program run, Arc's
/// sentences that call it verified or working are left out (live test 2026-10-30, b2).
pub fn with_summary_checked(text: &str, summary: &Value, acceptance: &Value) -> String {
    if !earendel_job::developer_checker::never_ran(acceptance) {
        return with_summary(text, summary);
    }
    let kept = earendel_job::developer_checker::without_verified_claims(summary.as_str().unwrap_or(""));
    with_summary(text, &Value::String(kept))
}

/// Words with which a request asks for helpers (subagents), in Italian and English.
const HELPER_WORDS: [&str; 9] = ["aiutant", "sotto-agent", "sottoagent", "sotto agent", "subagent", "sub-agent", "helper", "più agenti", "piu agenti"];

/// The helpers that really worked, from the job's own rows (`phase: delegate`, the same calls the
/// journal records), before the download line; "nessuno" when the request asked for helpers and
/// none ran. Arc's summary is its own account; this line is the host's (final6 live test: a
/// delivery read as if helpers had worked in parallel, with 0 delegate calls).
pub fn with_helpers(text: &str, request: &str, rows: &[Value]) -> String {
    let ran: Vec<&Value> = rows.iter().filter(|r| r.get("phase") == Some(&json!("delegate"))).collect();
    let lowered = request.to_lowercase();
    let line = if ran.is_empty() {
        if !HELPER_WORDS.iter().any(|w| lowered.contains(w)) {
            return text.to_string();
        }
        tr("Sotto-agenti: nessuno. Ho scritto e verificato io ogni parte, una dopo l\u{2019}altra; in Earendel i sotto-agenti \
         cercano, controllano e provano, ma il codice lo scrivo io.")
            .to_string()
    } else {
        let parts: Vec<String> = ran
            .iter()
            .map(|r| {
                if r.get("kind") == Some(&json!("build")) {
                    return built(r);
                }
                let (name, feminine) = match r.get("kind").and_then(Value::as_str) {
                    Some("diagnose") => (tr("controllo"), false),
                    Some("experiment") => (tr("esperimento"), false),
                    _ => (tr("esplorazione"), true),
                };
                let outcome = if r.get("ok") == Some(&json!(true)) {
                    if feminine { tr("riuscita") } else { tr("riuscito") }
                } else if r.get("reason") == Some(&json!(earendel_job::agent_board::STOPPED_REASON)) {
                    if feminine { tr("fermata da te") } else { tr("fermato da te") }
                } else if feminine {
                    tr("non riuscita")
                } else {
                    tr("non riuscito")
                };
                format!("{name} ({outcome})")
            })
            .collect();
        let how = if overlapped(&ran) { tr("in parallelo") } else { tr("uno alla volta") };
        trf!("Sotto-agenti: {}, {}: {}.", ran.len(), how, parts.join(", "))
    };
    let tail = tr("\n\nSe vuoi una copia, usa Scarica.");
    match text.strip_suffix(tail) {
        Some(head) => format!("{head}\n\n{line}{tail}"),
        None => format!("{text}\n\n{line}"),
    }
}

/// A builder part as the person reads it: what it built and what became of it.
fn built(row: &Value) -> String {
    let names = |key: &str| row.get(key).and_then(Value::as_array).map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "));
    // `kept`: files of a part that was not merged, left in the project as its builder wrote them.
    let kept = names("kept").filter(|n| !n.is_empty());
    let what = names("merged").filter(|n| !n.is_empty()).or_else(|| kept.clone()).or_else(|| names("files")).unwrap_or_default();
    let outcome = match (row.get("ok") == Some(&json!(true)), row.get("reason").and_then(Value::as_str)) {
        (true, _) => tr("verifica superata, unita al progetto"),
        (false, Some("part_check_failed")) if kept.is_some() => tr("verifica non superata, file lasciati nel progetto"),
        (false, Some("part_check_failed")) => tr("verifica non superata, non unita"),
        (false, Some("merge_conflict")) if kept.is_some() => tr("file lasciati nel progetto; altri in conflitto con il progetto, non uniti"),
        (false, Some("merge_conflict")) => tr("in conflitto con il progetto, non unita"),
        (false, Some("outside_part")) if kept.is_some() => tr("ha scritto anche fuori dalla sua parte, file della parte lasciati nel progetto"),
        (false, Some("outside_part")) => tr("ha scritto anche fuori dalla sua parte, non unita"),
        (false, Some(earendel_job::agent_board::STOPPED_REASON)) => tr("fermata da te"),
        (false, _) if kept.is_some() => tr("non finita, file lasciati nel progetto"),
        (false, Some(earendel_job::developer_builder::BUDGET_REASON)) => tr("ragionamento troppo lungo, non unita"),
        _ => tr("non riuscita"),
    };
    trf!("costruzione di {} ({})", what, outcome)
}

/// Whether two parts worked at the same time (their recorded start and end overlap).
fn overlapped(rows: &[&Value]) -> bool {
    let spans: Vec<(f64, f64)> = rows.iter().filter_map(|r| Some((r.get("started_at")?.as_f64()?, r.get("ended_at")?.as_f64()?))).collect();
    spans.iter().enumerate().any(|(i, a)| spans.iter().skip(i + 1).any(|b| a.0 < b.1 && b.0 < a.1))
}

/// The brief's notes on targets no code can guarantee, before the download line.
pub fn with_target_notes(text: &str, notes: &[String]) -> String {
    if notes.is_empty() {
        return text.to_string();
    }
    let tail = tr("\n\nSe vuoi una copia, usa Scarica.");
    let block = notes.join("\n");
    match text.strip_suffix(tail) {
        Some(head) => format!("{head}\n\n{block}{tail}"),
        None => format!("{text}\n\n{block}"),
    }
}

/// Directions for the artifact checked at finish and included in the published archive.
pub fn checked_file_directions(rows: &[Value], files: &Value, project_folder: bool) -> Option<String> {
    // Only the mandatory finish check chooses the deliverable. An actor may also inspect
    // an HTML file in a CLI project, and imported projects finish with their own recipe.
    let check = rows.iter().rev().find(|row| row["phase"] == "check" && row["origin"] == "finish")?;
    let name = check["path"].as_str()?;
    if check["ok"] != true || !files.as_array()?.iter().any(|file| file == name) {
        return None;
    }
    let path = std::path::Path::new(name);
    if name.chars().any(char::is_control) || !path.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let ticks = "`".repeat(1 + name.split(|c| c != '`').map(str::len).max().unwrap_or(0));
    let name = format!("{ticks} {name} {ticks}");
    let open = match (CheckProfile::from_name(check["profile"].as_str()?)?, ext.as_str()) {
        (CheckProfile::CheckWeb, "html" | "htm") => trf!("Apri il file {} nel browser.", name),
        (CheckProfile::CheckStaticFile, "csv") => trf!("Apri il file {} con un foglio di calcolo.", name),
        (CheckProfile::CheckStaticFile, "json" | "txt" | "md" | "markdown") => trf!("Apri il file {} con un editor di testo.", name),
        _ => return None,
    };
    Some(if project_folder { open } else { trf!("Usa Scarica ed estrai il progetto. {}", open) })
}

/// How the brief tells the person to run each runtime's program (`brief_environment_*.txt`).
pub fn entry_command(runtime: &str) -> Option<&'static str> {
    match runtime {
        "rust" => Some("./build/app"),
        "python" => Some("python3 main.py"),
        "node" => Some("node main.js"),
        "shell" => Some("bash main.sh"),
        _ => None,
    }
}

/// The job's last clean run of the project's own programs when no single run qualifies as the
/// delivery's example (collaudo-f72833bb e2, 2026-11-26: «mkdir -p build/run && cd build/run &&
/// python3 ../../data_generator.py && python3 ../../analyzer.py» was the only one, and the delivery
/// showed no command). Only `mkdir`, `cd` into the project and runs of a script the project still has
/// (`exists`, a project-relative path) joined by `&&`; never a test file, an inline `-c`, a pipe or a
/// redirection. `folder` is where the chain ends up working, when not the project folder itself.
pub fn chained_example(rows: &[Value], exists: &dyn Fn(&str) -> bool) -> Option<Value> {
    const INTERPRETERS: [&str; 8] = ["python3", "python", "node", "bash", "sh", "zsh", "build/venv/bin/python3", "build/venv/bin/python"];
    let script = pycompat::pyre!(r"^[\w./-]+\.(?:py|js|mjs|cjs|sh|bash|zsh)$");
    // `base` joined with the relative `path`, inside the project; None when it leaves it.
    let inside = |base: &[String], path: &str| -> Option<Vec<String>> {
        let mut parts = base.to_vec();
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    parts.pop()?;
                }
                p => parts.push(p.to_string()),
            }
        }
        Some(parts)
    };
    let is_test = |name: &str| {
        let file = name.rsplit('/').next().unwrap_or(name);
        file.starts_with("test") || file.contains("_test.") || file.contains(".test.") || file.contains(".spec.")
    };
    // A word that names a file (`data.csv`, `build/run/x`), never an option or a number; it must still
    // be in the project, read from where the chain is (collaudo-unica 2026-11-25: sample.txt deleted).
    let file_word = pycompat::pyre!(r"^[\w./-]*[\w-]\.[A-Za-z][A-Za-z0-9]{0,4}$|^[\w.-]+/[\w./-]+$");
    let names_file = |w: &str| !w.starts_with('-') && file_word.is_match(w);
    let found = |cwd: &[String], w: &str| !w.starts_with('/') && inside(cwd, w).is_some_and(|p| exists(&p.join("/")));
    // A part that only writes a file the run then reads (`echo "…" > build/test.txt`, `touch x`), and one
    // that only looks at what the run wrote (`ls -R .`, `cat out.csv`): collaudo-finale g3, i5 and h4,
    // 2026-11-26, whose every real run was chained so, and whose delivery showed the program without
    // its argument. Taken only when no plain chain qualifies; the run is shown without them.
    let writes_file = pycompat::pyre!(concat!(
        r#"^(?:(?:echo|printf)\s+(?:-[ne]+\s+)?(?:"[^"$`\\]*"|'[^']*'|[\w.,:!?=+-]+(?:\s+[\w.,:!?=+-]+)*)\s*>>?\s*(?!/)(?![\w./-]*\.\.)[\w./-]+"#,
        r"|touch(?:\s+(?!/)(?![\w./-]*\.\.)[\w./-]+)+)$"));
    let looks = pycompat::pyre!(r"^(?:ls|cat|head|tail|wc)(?:\s+[\w./-]+)*$");
    // An inline snippet that calls the program's own functions after its run (`node -e "…require('./main.js')…"`,
    // `python3 -c "…"`): a check of the program, not a use of it (rc.5 walk at Protected, 2026-12-06: the
    // only run was `node main.js && node -e "…"`, and the delivery showed no command at all).
    let snippet = pycompat::pyre!(r"^(?:node|python3?|build/venv/bin/python3?)\s+(?:-e|-c|--eval|-p|--print)\s");
    // A part that only prints the time or the folder after the run (`… && date`): S2's copy, same walk.
    let stamp = pycompat::pyre!(r"^(?:date|pwd)\b");
    let assignment = pycompat::pyre!(r"^[A-Za-z_]\w*=");
    for lenient in [false, true] {
        'rows: for row in rows.iter().rev() {
            let line = match (row.get("phase").and_then(Value::as_str), row.get("command").and_then(Value::as_str)) {
                (Some("command"), Some(line)) => line,
                _ => continue,
            };
            if row.get("ok") != Some(&json!(true)) || row.get("exit_code") != Some(&json!(0)) || row.get("with_stdin") == Some(&json!(true)) {
                continue;
            }
            // The model's comments are not part of the run (collaudo-finale i1, 2026-11-26).
            let line = earendel_job::developer_tools::without_comments(line);
            let mut parts: Vec<&str> = line.split("&&").map(str::trim).collect();
            let mut looked = false;
            // What the shown run printed itself, when the row's output is also other runs'.
            let mut own: Option<String> = None;
            // Cut at `;` and `&&` outside quotes (`node -e "a; b"` is one part: the rc.5 walk's check snippet).
            let sequence: Vec<&str> = split_outside_quotes(&line, ";").into_iter().flat_map(|p| split_outside_quotes(p, "&&")).map(str::trim).filter(|p| !p.is_empty()).collect();
            if lenient && (split_outside_quotes(&line, ";").len() > 1 || sequence.iter().any(|p| printed_literal(p).is_some())) {
                // Runs apart from each other by `;`, or by a part that only prints a literal (rc.18 walk,
                // 2026-12-10, Orione chat 2: «python3 orione.py; echo ---; python3 orione.py --en», and the
                // card showed no command). The first run is shown, after the `mkdir` and `cd` before it, with
                // what it printed before the separator. After `;` the row's exit is the last part's, so the run
                // must have printed something of its own; with no separator after it, nothing tells its output
                // from the next run's, and the row is not shown.
                let Some(at) = sequence.iter().position(|p| !matches!(p.split_whitespace().next(), Some("mkdir" | "cd"))) else { continue };
                let printed = row.get("stdout_long").or(row.get("stdout_head")).and_then(Value::as_str).unwrap_or("");
                let segment = match sequence.get(at + 1) {
                    None => Some(printed.to_string()),
                    Some(next) => printed_literal(next).and_then(|mark| before_separator(printed, &mark)),
                };
                let Some(segment) = segment.map(|s| s.trim_start_matches(['\n', '\r']).trim_end().to_string()).filter(|s| !s.is_empty()) else { continue };
                own = Some(segment);
                parts = sequence[..=at].to_vec();
            } else if lenient {
                while parts.len() > 1 && parts.last().is_some_and(|p| looks.is_match(p) || snippet.is_search(p) || stamp.is_search(p)) {
                    parts.pop();
                    looked = true;
                }
                while parts.len() > 1 && writes_file.is_match(parts[0]) {
                    parts.remove(0);
                }
            }
            let line = parts.join(" && ");
            let line = line.as_str();
            // A help or a version is not a use of the program (collaudo-finale 2026-11-26).
            if earendel_job::developer_tools::asks_help(line) {
                continue;
            }
            if line.chars().count() > 200 || pycompat::pyre!(r#"[|;<>()$`*?\[\]{}~#\n'"\\]"#).is_search(line) || line.replace("&&", "").contains('&') {
                continue;
            }
            let mut cwd: Vec<String> = Vec::new();
            let mut ran = false;
            for part in line.split("&&") {
                let words: Vec<&str> = part.split_whitespace().collect();
                // Leading assignments stay in the run shown (`NODE_PATH=build/node_modules node main.js`: the
                // fenced level's package copy); a path one names must still be in the project.
                let assigned = words.iter().take_while(|w| assignment.is_search(w)).count();
                if words[..assigned].iter().map(|w| w.split_once('=').map_or("", |(_, v)| v)).any(|v| (v.contains('/') || names_file(v)) && !found(&cwd, v)) {
                    continue 'rows;
                }
                match &words[assigned..] {
                    ["mkdir", rest @ ..] if !rest.is_empty() && rest.iter().all(|w| *w == "-p" || (!w.starts_with('/') && inside(&cwd, w).is_some())) => {}
                    ["cd", dir] if !dir.starts_with('/') => match inside(&cwd, dir) {
                        Some(next) => cwd = next,
                        None => continue 'rows,
                    },
                    [program, file, rest @ ..] if ((INTERPRETERS.contains(program) && script.is_match(file)) || open_script(program, file, row["backend"] == "open")) && !file.starts_with('/') && !is_test(file) => {
                        if !std::iter::once(file).chain(rest.iter()).filter(|w| *w == file || names_file(w)).all(|w| found(&cwd, w)) {
                            continue 'rows;
                        }
                        ran = true;
                    }
                    [program, rest @ ..] if cwd.is_empty() && matches!(*program, "build/app" | "./build/app") => {
                        if !rest.iter().filter(|w| names_file(w)).all(|w| found(&cwd, w)) {
                            continue 'rows;
                        }
                        ran = true;
                    }
                    _ => continue 'rows,
                }
            }
            if !ran {
                continue;
            }
            // After a look the first line out may be the look's: no «printed» then.
            let printed = own.as_deref().or(row.get("stdout_head").and_then(Value::as_str)).unwrap_or("");
            let output = if looked { "" } else { printed.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("") };
            let command = pycompat::text::split_ws(line).join(" ");
            let mut found = json!({"command": command, "output": pycompat::text::head(output, 80).replace('`', "'"), "chain": true, "folder": cwd.join("/")});
            if let Some(own) = own {
                found["output_whole"] = json!(own);
            }
            return Some(found);
        }
    }
    None
}

/// `line` cut at each `separator` that is outside quotes.
fn split_outside_quotes<'a>(line: &'a str, separator: &str) -> Vec<&'a str> {
    let (mut parts, mut start, mut quote) = (Vec::new(), 0, None::<char>);
    let mut at = 0;
    while at < line.len() {
        let c = line[at..].chars().next().unwrap_or(' ');
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '\'' || c == '"' => quote = Some(c),
            None if line[at..].starts_with(separator) => {
                parts.push(&line[start..at]);
                at += separator.len();
                start = at;
                continue;
            }
            None => {}
        }
        at += c.len_utf8();
    }
    parts.push(&line[start..]);
    parts
}

/// The text a part prints when it only prints a literal: `echo ---`, `echo 'IT'`, a bare `echo`, `printf '\n'`
/// (a separator between two runs). None for any other part, an `echo -n` or a `printf` with a format.
fn printed_literal(part: &str) -> Option<String> {
    let (program, rest) = part.split_once(char::is_whitespace).unwrap_or((part, ""));
    // Its words, quotes taken off; None for anything a shell would expand or redirect.
    let mut words: Vec<String> = Vec::new();
    let mut chars = rest.trim().chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut word = String::new();
        while let Some(&c) = chars.peek() {
            match c {
                c if c.is_whitespace() => break,
                '\'' => {
                    chars.next();
                    loop {
                        match chars.next()? {
                            '\'' => break,
                            c => word.push(c),
                        }
                    }
                }
                '"' => {
                    chars.next();
                    loop {
                        match chars.next()? {
                            '"' => break,
                            '\\' if chars.peek() == Some(&'n') => word.push('\\'),
                            '$' | '`' | '\\' => return None,
                            c => word.push(c),
                        }
                    }
                }
                c if c.is_alphanumeric() || "_.,:!?=+/-".contains(c) => {
                    chars.next();
                    word.push(c);
                }
                _ => return None,
            }
        }
        words.push(word);
    }
    match (program, words.as_slice()) {
        ("echo", [flag, ..]) if flag.len() > 1 && flag.starts_with('-') && flag[1..].chars().all(|c| "neE".contains(c)) => None,
        ("echo", _) => Some(words.join(" ")),
        ("printf", [format]) if format.ends_with("\\n") && !format.contains('%') && !format.replace("\\n", "").contains('\\') => {
            Some(format.replace("\\n", "\n").trim_end_matches('\n').to_string())
        }
        _ => None,
    }
}

/// What `printed` holds before the first line a separator printed (`mark`, its first line), after some
/// output of the run's own; None when no such line is there.
fn before_separator(printed: &str, mark: &str) -> Option<String> {
    let mark = mark.lines().next().unwrap_or("").trim();
    let lines: Vec<&str> = printed.lines().collect();
    let mut seen = false;
    for (at, line) in lines.iter().enumerate() {
        if seen && line.trim() == mark {
            return Some(lines[..at].join("\n"));
        }
        seen |= !line.trim().is_empty();
    }
    None
}

/// The files under the project's `build/` that a person may look for after a run (results the job's
/// commands wrote there, since they cannot write in the project folder: job e2, 2026-11-26), sorted;
/// never the libraries, caches or hidden files, and not `build/app`, the program itself. Nor what a build
/// leaves (collaudo-finale g3 and i5, 2026-11-26: `build/*.rcgu.o` listed as delivered): compiler objects
/// and dependency files, the host's own copy of the cargo sources in `build/cargo`, and other compiled
/// programs.
pub fn build_outputs(root: &std::path::Path) -> Vec<String> {
    const SKIP: [&str; 8] = ["venv", "node_modules", "__pycache__", ".pytest_cache", "cache", "target", "site-packages", "dist-info"];
    const BY_PRODUCTS: [&str; 10] = ["o", "d", "rlib", "rmeta", "a", "pyc", "pyo", "class", "obj", "dylib"];
    fn compiled(path: &std::path::Path) -> bool {
        let mut head = [0u8; 4];
        std::fs::File::open(path).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok()
            && matches!(head, [0xcf, 0xfa, 0xed, 0xfe] | [0xce, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe] | [0x7f, b'E', b'L', b'F'])
    }
    fn walk(dir: &std::path::Path, rel: &str, depth: usize, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || SKIP.iter().any(|s| name == *s || name.ends_with(s)) || out.len() > 200 || (rel == "build" && name == "cargo") {
                continue;
            }
            let path = format!("{rel}/{name}");
            let by_product = name.rsplit_once('.').is_some_and(|(_, ext)| BY_PRODUCTS.contains(&ext));
            match entry.file_type() {
                Ok(t) if t.is_dir() && depth < 3 => walk(&entry.path(), &path, depth + 1, out),
                Ok(t) if t.is_file() && path != "build/app" && !by_product && !compiled(&entry.path()) => out.push(path),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("build"), "build", 0, &mut out);
    out.sort();
    out
}

/// The engine uses its working model when available, falling back to Medium or Light during setup.
pub(crate) fn download_stand_in<'a>(downloads: &Value, models: &'a [Value], asked: &Value) -> Option<&'a Value> {
    let usable = |m: &&Value| m["usable"] == true && m["name"] != asked["name"];
    downloads["working"].as_str().and_then(|name| models.iter().filter(usable).find(|m| m["name"] == name))
        .or_else(|| ["medium", "light"].iter().find_map(|r| models.iter().filter(usable).find(|m| m["role"] == *r)))
}

/// The line a project card adds when its model (`model`) was still downloading in the embedded
/// engine while the job ran, so a stand-in answered for it.
/// `downloads` is the engine's `GET /earendel/downloads`; `job_started` is seconds since the epoch.
pub fn stand_in_notice(model: &str, downloads: &Value, job_started: f64) -> String {
    let Some(models) = downloads.get("models").and_then(Value::as_array) else { return String::new() };
    let Some(row) = models.iter().find(|m| m["name"] == model) else { return String::new() };
    let stand_in = download_stand_in(downloads, models, row);
    let (Some(stand_in), Some(label)) = (stand_in, row["label"].as_str()) else { return String::new() };
    let other = stand_in["label"].as_str().unwrap_or("");
    if row["usable"] != json!(true) {
        return trf!("\n\n_{} si stava ancora scaricando: questo progetto l'ha fatto {}._", label, other);
    }
    match row["ready_at"].as_f64() {
        Some(at) if at > job_started => trf!("\n\n_{} ha finito di scaricarsi durante il lavoro: la prima parte l'ha fatta {}._", label, other),
        _ => String::new(),
    }
}

/// A project job whose model cannot fit in memory uses the engine’s admission decision.
/// A project job whose `model` is still downloading in the embedded engine runs on the chat's
/// stand-in, as a chat answer does (first start, 2026-12-01: the
/// engine answered with Light under Light's name, the job's stream refused the other name and the
/// job failed `local_model_invalid` in 4.8 s). Light's 32K window holds a job's opening (11 KB) and
/// the job sizes its view to it (`MODEL_NUM_CTX`). `(stand-in's name, the sentence the job shows from
/// its start, the delivery's line)`; `None` when the model is there or nothing can stand in.
pub fn job_stand_in(model: &str, downloads: &Value) -> Option<(String, String, String)> {
    let models = downloads.get("models").and_then(Value::as_array)?;
    let row = models.iter().find(|m| m["name"] == model)?;
    if row["usable"] == true {
        let advice = &downloads["job_stand_in"];
        let name = advice["model"].as_str()?;
        if advice["asked"] != model || name == model {
            return None;
        }
        let other = models.iter().find(|m| m["name"] == name && m["usable"] == true)?;
        let reason = advice["reason"].as_str()?;
        let label = other["label"].as_str()?;
        let note = trf!("{}. Per questo progetto lavoro con {}.", reason, label);
        let delivery = trf!("\n\n_{}. Questo progetto è stato eseguito da {}._", reason, label);
        return Some((name.to_owned(), note, delivery));
    }
    let stand_in = download_stand_in(downloads, models, row)?;
    let (name, other, label) = (stand_in["name"].as_str()?, stand_in["label"].as_str()?, row["label"].as_str()?);
    let sentence = match (row["state"].as_str(), row["percent"].as_f64()) {
        (Some("downloading"), Some(p)) => trf!("{} si sta ancora scaricando ({} %): per ora lavoro con {}.", label, p.floor() as i64, other),
        (Some("downloading"), None) => trf!("{} si sta ancora scaricando: per ora lavoro con {}.", label, other),
        _ => trf!("{} è in coda per il download: per ora lavoro con {}.", label, other),
    };
    // It did the whole project, whenever the model itself arrives: the job keeps the model it started on.
    let delivered = trf!("\n\n_{} si stava ancora scaricando: questo progetto l'ha fatto {}._", label, other);
    Some((name.to_string(), sentence, delivered))
}

/// A job that stopped on a model error while its model is not on this Mac yet (its file missing or
/// still downloading in the embedded engine, `downloads`): the real cause and what to do, never «try
/// another model» (first start 2026-12-01, before the stand-in ran such jobs). `None` when the model
/// is there, or the engine does not list it.
pub fn model_missing_text(reason: &str, model: &str, downloads: &Value) -> Option<String> {
    let model_error = matches!(reason, "local_model_failed" | "local_model_unreachable" | "local_model_incomplete" | "local_model_truncated" | "local_model_invalid" | "model_output_too_large");
    let row = downloads.get("models")?.as_array()?.iter().find(|m| m["name"] == model && m["usable"] != json!(true))?;
    let label = row["label"].as_str().filter(|_| model_error)?;
    let state = match (row["state"].as_str(), row["percent"].as_f64()) {
        (Some("downloading"), Some(p)) => trf!("si sta scaricando, {} %", p.floor() as i64),
        (Some("downloading"), None) => tr("si sta scaricando").to_string(),
        (Some("paused"), _) => tr("il download è in pausa").to_string(),
        (Some("failed"), _) => tr("il download non è riuscito e riprova da solo").to_string(),
        _ => tr("è in coda per il download").to_string(),
    };
    Some(trf!("Il lavoro si è fermato prima della consegna: {} non è ancora su questo Mac ({}). Quando il download è finito, mandami di nuovo la richiesta.", label, state))
}

/// The media type of a picture, video or sound a job's program may make, by its extension.
pub fn media_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase())?;
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "ico" => "image/x-icon",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "aiff" | "aif" => "audio/aiff",
        // A database, an archive or a binary data file a job made (live test 2026-11-30, item 19).
        "db" | "sqlite" | "sqlite3" => "application/vnd.sqlite3",
        "zip" => "application/zip",
        "tar" => "application/x-tar",
        "gz" | "tgz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        "parquet" => "application/vnd.apache.parquet",
        "npy" | "bin" => "application/octet-stream",
        _ => return None,
    })
}

/// The most files of this kind, and the largest, a delivery hands to the chat.
pub const MEDIA_FILES: usize = 8;
pub const MEDIA_BYTES: u64 = 32 * 1024 * 1024;

/// The pictures, videos and sounds the job's run made in the project `root` (`since`: the job's
/// start), sorted by path: regular files only (no link is followed), at most three folders deep, never
/// in hidden, dependency or host folders (`build/web-check`, `build/checker-*`). Live test 2026-11-30,
/// item 8 follow-up: a chart the job made was not handed to the chat, only the ZIP of the sources.
pub fn produced_media(root: &std::path::Path, since: std::time::SystemTime) -> Vec<(String, std::path::PathBuf, &'static str)> {
    fn walk(dir: &std::path::Path, rel: &str, depth: usize, since: std::time::SystemTime, out: &mut Vec<(String, std::path::PathBuf, &'static str)>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            let relative = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
            if meta.is_dir() {
                let skipped = name.starts_with('.') || ["node_modules", "target", "__pycache__", "venv", "site-packages"].contains(&name.as_str())
                    || relative == "build/web-check" || relative.starts_with("build/checker");
                if depth < 3 && !skipped {
                    walk(&path, &relative, depth + 1, since, out);
                }
                continue;
            }
            let (Some(kind), true) = (media_type(&name), meta.file_type().is_file()) else { continue };
            if meta.len() == 0 || meta.len() > MEDIA_BYTES || meta.modified().map_or(true, |at| at < since) {
                continue;
            }
            out.push((relative, path, kind));
        }
    }
    let mut out = Vec::new();
    walk(root, "", 0, since, &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// A stored media file supplies both an inline source and a downloadable chip. Open WebUI
/// renders image MIME types directly, so its image chip must omit the picture's content type.
pub fn media_entries(card: &Value) -> Vec<Value> {
    let kind = card["content_type"].as_str().and_then(|mime| mime.split_once('/')).map(|(kind, _)| kind);
    let Some(kind @ ("image" | "audio" | "video")) = kind else { return vec![card.clone()] };
    let mut source = card.clone();
    source["type"] = json!(kind);
    source["url"] = json!(format!("/api/v1/files/{}/content", card["id"].as_str().unwrap_or_default()));
    let mut chip = card.clone();
    if kind == "image" {
        if let Some(map) = chip.as_object_mut() {
            map.remove("content_type");
        }
    }
    vec![source, chip]
}

/// What a produced file's bytes are, for «Files created»: the format its first bytes show (not its
/// extension), a picture's size in pixels when the header gives it, and its size. Facts only: the host
/// does not judge the picture (founder decision 2026-11-25). A file whose bytes are not the type its
/// name says is said so.
pub fn media_fact(name: &str, kind: &str, data: &[u8]) -> String {
    let at = |range: std::ops::Range<usize>| data.get(range).unwrap_or_default();
    let label = match kind {
        "image/jpeg" => "JPEG", "image/png" => "PNG", "image/gif" => "GIF", "image/webp" => "WebP", "image/svg+xml" => "SVG",
        "image/bmp" => "BMP", "image/tiff" => "TIFF", "image/x-icon" => "ICO", "video/mp4" => "MP4", "video/quicktime" => "MOV", "video/webm" => "WebM",
        "audio/wav" => "WAV", "audio/mpeg" => "MP3", "audio/ogg" => "Ogg", "audio/flac" => "FLAC", "audio/mp4" => "M4A",
        "audio/aiff" => "AIFF", "application/vnd.sqlite3" => "SQLite", "application/zip" => "ZIP", "application/x-tar" => "tar",
        "application/gzip" => "gzip", "application/x-7z-compressed" => "7z", "application/vnd.apache.parquet" => "Parquet",
        "application/octet-stream" => "binary", other => other,
    };
    let matches = match kind {
        "image/jpeg" => data.starts_with(&[0xff, 0xd8, 0xff]),
        "image/png" => data.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/gif" => data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a"),
        "image/webp" => at(0..4) == b"RIFF" && at(8..12) == b"WEBP",
        "image/svg+xml" => String::from_utf8_lossy(at(0..data.len().min(4096))).contains("<svg"),
        "image/bmp" => data.starts_with(b"BM"),
        "image/tiff" => data.starts_with(b"II*\0") || data.starts_with(b"MM\0*"),
        "image/x-icon" => data.starts_with(&[0, 0, 1, 0]),
        "video/mp4" | "video/quicktime" | "audio/mp4" => at(4..8) == b"ftyp" || at(4..8) == b"moov" || at(4..8) == b"wide",
        "video/webm" => data.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
        "audio/wav" => at(0..4) == b"RIFF" && (data.len() < 12 || at(8..12) == b"WAVE"),
        "audio/mpeg" => data.starts_with(b"ID3") || (data.len() > 1 && data[0] == 0xff && data[1] & 0xe0 == 0xe0),
        "audio/ogg" => data.starts_with(b"OggS"),
        "audio/flac" => data.starts_with(b"fLaC"),
        "audio/aiff" => data.starts_with(b"FORM"),
        "application/vnd.sqlite3" => data.starts_with(b"SQLite format 3\0"),
        "application/zip" => data.starts_with(b"PK\x03\x04") || data.starts_with(b"PK\x05\x06"),
        "application/x-tar" => at(257..262) == b"ustar",
        "application/gzip" => data.starts_with(&[0x1f, 0x8b]),
        "application/x-7z-compressed" => data.starts_with(b"7z\xbc\xaf\x27\x1c"),
        "application/vnd.apache.parquet" => data.starts_with(b"PAR1"),
        _ => true,
    };
    let be16 = |i: usize| at(i..i + 2).try_into().map(u16::from_be_bytes).ok().map(u32::from);
    let le16 = |i: usize| at(i..i + 2).try_into().map(u16::from_le_bytes).ok().map(u32::from);
    let be32 = |i: usize| at(i..i + 4).try_into().map(u32::from_be_bytes).ok();
    let pixels = if !matches {
        None
    } else {
        match kind {
            "image/png" if at(12..16) == b"IHDR" => be32(16).zip(be32(20)),
            "image/gif" => le16(6).zip(le16(8)),
            "image/bmp" => at(18..22).try_into().map(i32::from_le_bytes).ok().zip(at(22..26).try_into().map(i32::from_le_bytes).ok())
                .map(|(w, h)| (w.unsigned_abs(), h.unsigned_abs())),
            "image/jpeg" => {
                // The first start-of-frame marker (C0–CF but C4, C8, CC) holds height then width.
                let mut i = 2;
                let mut found = None;
                while i + 9 < data.len() && data[i] == 0xff {
                    let marker = data[i + 1];
                    if (0xc0..=0xcf).contains(&marker) && ![0xc4, 0xc8, 0xcc].contains(&marker) {
                        found = be16(i + 7).zip(be16(i + 5));
                        break;
                    }
                    i += 2 + be16(i + 2).unwrap_or(0) as usize;
                }
                found
            }
            _ => None,
        }
    };
    let size = size_text(data.len());
    let what = if matches { label.to_string() } else { trf!("i suoi byte non sono un {}", label) };
    match pixels {
        Some((w, h)) => format!("{name} ({what}, {w} × {h}, {size})"),
        None => format!("{name} ({what}, {size})"),
    }
}

/// The delivery's line about the produced files ([`media_fact`] each), or, when the request asked for a
/// picture, a sound or a video, a database, an archive or a binary file and none was made, that none was.
pub fn media_notice(facts: &[String], request: &str) -> Option<String> {
    if !facts.is_empty() {
        return Some(trf!("File creati: {}. Usa Scarica per salvarli sul Mac.", facts.join(", ")));
    }
    use earendel_core::developer_intent as di;
    if di::asks_for_media_file(request) {
        return Some(tr("Nessuna immagine, suono o video è stato creato nella cartella del progetto.").to_string());
    }
    di::asks_for_data_file(request).then(|| tr("Nessun file del tipo chiesto è stato creato nella cartella del progetto.").to_string())
}

/// Whether a produced file of `kind` goes to the chat: a picture, a sound or a video when the request asked
/// for one, a database, an archive or a binary file when it asked for one. A project's working database (a
/// web app's `app.db`) or the sample pictures a script was tried on (acceptance 2026-11-30, case 7) are
/// not attached to the delivery; they stay in the project.
pub fn hands_over(kind: &str, request: &str) -> bool {
    use earendel_core::developer_intent as di;
    if kind.starts_with("application/") {
        di::asks_for_data_file(request)
    } else {
        di::asks_for_media_file(request)
    }
}

/// Keep the explicitly requested project first, beside any separately produced media.
pub fn project_files(archive: &Value, extras: &[Value]) -> Value {
    Value::Array(std::iter::once(archive.clone()).chain(extras.iter().filter(|item| *item != archive).cloned()).collect())
}

/// The answer's `files`: the files made when there are some (a picture, a sound, a document asked for),
/// else the project's one source file, else the ZIP of the sources (a project of several files); none on a
/// run-only answer that made nothing. The ZIP beside a file made is not one of them: the answer's
/// details link it (founder, 2026-11-30).
pub fn message_files(made: &[Value], file_asked: bool, single: &[Value], archive: &Value, run_only: bool) -> Value {
    let files = if !made.is_empty() && (file_asked || run_only) {
        made.to_vec()
    } else if !made.is_empty() {
        // A project that also made a picture (a chart, an icon): the picture and the project.
        made.iter().cloned().chain(std::iter::once(archive.clone())).collect()
    } else if !single.is_empty() {
        single.to_vec()
    } else if !run_only {
        vec![archive.clone()]
    } else {
        Vec::new()
    };
    Value::Array(files)
}

/// A file's size as the answer writes it.
pub fn size_text(bytes: usize) -> String {
    match bytes {
        n if n < 1024 => format!("{n} B"),
        n if n < 1024 * 1024 => format!("{:.1} KB", n as f64 / 1024.0),
        n => format!("{:.1} MB", n as f64 / (1024.0 * 1024.0)),
    }
}

/// The folder a [`shell_path`] names (`~` expanded, backslash escapes removed).
pub fn local_dir(dir: &str, home: &str) -> std::path::PathBuf {
    let expanded = match dir.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{}{rest}", pycompat::text::rstrip_chars(home, "/")),
        _ => dir.to_string(),
    };
    std::path::PathBuf::from(pycompat::pyre!(r"\\(.)").sub(r"\1", &expanded, 0))
}

/// The job's command as the person types it in a plain Terminal in the project folder `root`
/// (collaudo-unica, 2026-11-25): a run in the sandbox has `build/venv/bin` and
/// `build/node_modules/.bin` first on its PATH and `NODE_PATH` at `build/node_modules`, a Terminal
/// has none of them, so `python3 main.py` found no pandas. Each program the project holds there is
/// named by its path, and `node` gets `NODE_PATH`; each change adds one line saying where the
/// libraries are.
pub fn person_command(command: &str, root: &std::path::Path) -> (String, Vec<&'static str>) {
    let (mut venv, mut node) = (false, false);
    let mut words: Vec<String> = Vec::new();
    let mut at_start = true;
    // After `cd build/run` the project's folders are `../../build/…` (collaudo-f72833bb e2).
    let (mut up, mut after_cd) = (String::new(), false);
    for word in command.split(' ') {
        let mut shown = word.to_string();
        if after_cd && !word.is_empty() {
            for part in word.split('/') {
                match part {
                    "" | "." => {}
                    ".." => {
                        up = up.strip_suffix("../").unwrap_or(&up).to_string();
                    }
                    _ => up.push_str("../"),
                }
            }
            after_cd = false;
        } else if at_start && word == "cd" {
            after_cd = true;
        } else if at_start && !word.is_empty() && !word.contains('/') && !word.contains('=') {
            if word != "activate" && root.join("build/venv/bin").join(word).is_file() {
                shown = format!("{up}build/venv/bin/{word}");
                venv = true;
            } else if root.join("build/node_modules/.bin").join(word).exists() {
                shown = format!("{up}build/node_modules/.bin/{word}");
                node = true;
            } else if word == "node" && root.join("build/node_modules").is_dir() {
                // The run may name it already (`NODE_PATH=build/node_modules node main.js`): once.
                if !words.last().is_some_and(|w: &String| w.starts_with("NODE_PATH=")) {
                    shown = format!("NODE_PATH={up}build/node_modules node");
                }
                node = true;
            }
        }
        if !word.is_empty() {
            at_start = matches!(word, "&&" | "||" | ";" | "|") || (at_start && word.contains('=') && !word.starts_with('-'));
        }
        words.push(shown);
    }
    let mut notes = Vec::new();
    if venv {
        notes.push(tr("Le librerie Python sono in build/venv, nella cartella del progetto: il comando usa il Python di quella cartella."));
    }
    if node {
        notes.push(tr("I pacchetti Node sono in build/node_modules, nella cartella del progetto: il comando li usa da lì."));
    }
    (words.join(" "), notes)
}

/// Whether the job's history shows a passing cargo_build at the open level (the Mac's own cargo, in
/// the project folder): then the person runs the program with `cargo run`. A fenced level's cargo
/// build uses the job's own copy and crates, so its delivery keeps `./build/app`.
pub fn cargo_run(rows: &[Value]) -> bool {
    rows.iter().any(|row| row["phase"] == "check" && row["profile"] == CheckProfile::CargoBuild.as_str() && row["ok"] == json!(true) && row["backend"] == "open")
}

/// The run the delivery quotes ([`earendel_job::developer_tools::example_from_where`], else
/// [`chained_example`]), or null. A `cargo run` qualifies only where the delivery says `cargo run`
/// ([`cargo_run`]): a fenced level's delivery keeps the runs it quoted before.
pub fn delivery_example(rows: &[Value], exists: &dyn Fn(&str) -> bool) -> Value {
    let cargo = cargo_run(rows);
    let runs: Vec<Value> = rows.iter().filter(|r| cargo || !r["command"].as_str().is_some_and(|c| c.trim_start().starts_with("cargo "))).cloned().collect();
    earendel_job::developer_tools::example_from_where(&Value::Array(runs), exists).or_else(|| chained_example(rows, exists)).unwrap_or(Value::Null)
}

/// The run the delivery quotes, from the job's own rows (live 2026-11-30: «python3 main.py» shown for a
/// program that needs a folder): [`delivery_example`], else a clean `&&` run of a project script with its
/// arguments, else the script's own usage line, else `{"no_run": true}`, so the delivery shows no command
/// rather than the bare file the job never ran bare successfully.
pub fn delivery_run(rows: &[Value], exists: &dyn Fn(&str) -> bool) -> Value {
    if let Some(service) = service_run(rows, exists) {
        return service;
    }
    let found = delivery_example(rows, exists);
    if !found.is_null() {
        return found;
    }
    script_run(rows, exists).or_else(|| usage_run(rows, exists)).or_else(|| launched_run(rows, exists)).unwrap_or_else(|| {
        // No run to quote, but a project script ran with its arguments in a clean row that printed (rc.18
        // gate 2: `…; echo "exit=$?"`): a program used from the Terminal, its command not shown.
        if script_printed(rows, exists) { json!({"no_run": true, "printed": true}) } else { json!({"no_run": true}) }
    })
}

/// A project script the job started and left running to look at it (`python3 app.py & PID=$!; sleep 4;
/// kill $PID`), in a clean row: how the person starts it, its output not quoted (what that line printed
/// is the job's own check, not the program's). rc.18 walk 2026-12-10: a window app launched so was the
/// only run of it, and the card said no command.
fn launched_run(rows: &[Value], exists: &dyn Fn(&str) -> bool) -> Option<Value> {
    rows.iter().rev().find_map(|row| {
        let phase = row.get("phase").and_then(Value::as_str);
        let line = row.get("command").and_then(Value::as_str).filter(|_| matches!(phase, Some("command" | "background")))?;
        // A run the job started with background="true", or one the host moved there, is the program left
        // running to look at it: its whole line is the start (rc.18 final walk, 2026-12-10: the dice window).
        let first = if phase == Some("background") {
            line
        } else {
            if row.get("ok") != Some(&json!(true)) || row.get("exit_code") != Some(&json!(0)) || row.get("with_stdin") == Some(&json!(true)) {
                return None;
            }
            line.split_once(" & ")?.0
        };
        let words: Vec<&str> = first.split_whitespace().collect();
        if words.iter().any(|w| w == &"&&" || w == &"||" || w.contains(|c: char| "|;<>()$`*?[]{}~#'\"\\&".contains(c))) {
            return None;
        }
        let (program, script) = script_of(&words, &[], exists, row["backend"] == "open")?;
        let shown = std::iter::once(program).chain(std::iter::once(script)).chain(words[2..].iter().map(|w| w.to_string())).collect::<Vec<_>>().join(" ");
        Some(json!({"command": shown, "chain": true}))
    })
}

/// A clean row that printed and ran a project script with arguments in one of its commands: `;`, `&&`,
/// `||`, a pipe or a line apart, also in a `for` loop's body (rc.18 gate 2, row 5: `for n in …; do
/// python3 roman.py $cmd; echo "exit=$?"; done`). Its exit 0 may be another command's (`echo`), so no
/// part of it is quoted: it only says what kind of program it is. A command sent to the background
/// (`&`) is a program left running, not one that printed and ended.
fn script_printed(rows: &[Value], exists: &dyn Fn(&str) -> bool) -> bool {
    rows.iter().any(|row| {
        let Some(line) = row.get("command").and_then(Value::as_str).filter(|_| row.get("phase").and_then(Value::as_str) == Some("command")) else {
            return false;
        };
        if row.get("ok") != Some(&json!(true)) || row.get("exit_code") != Some(&json!(0)) || row.get("with_stdin") == Some(&json!(true))
            || !row.get("stdout_head").and_then(Value::as_str).is_some_and(|o| !o.trim().is_empty())
        {
            return false;
        }
        shell_commands(line).iter().filter(|(_, background)| !background).any(|(command, _)| {
            let words: Vec<&str> = command.split_whitespace().collect();
            let skip = words.iter().take_while(|w| matches!(**w, "do" | "then" | "else" | "time" | "!" | "{" | "(")).count();
            let words = &words[skip..];
            words.len() > 2 && !earendel_job::developer_tools::asks_help(command) && script_of(words, &[], exists, row["backend"] == "open").is_some()
        })
    })
}

/// `line` cut into its simple commands at `;`, `&&`, `||`, `|`, `&` and line ends outside quotes, each
/// with whether a lone `&` sent it to the background.
fn shell_commands(line: &str) -> Vec<(String, bool)> {
    let (mut commands, mut part, mut quote) = (Vec::new(), String::new(), None::<char>);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                part.push(c);
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                part.push(c);
            }
            None if (c == '&' || c == '|') && chars.peek() == Some(&c) => {
                chars.next();
                commands.push((std::mem::take(&mut part), false));
            }
            // `2>&1` keeps its `&`.
            None if c == '&' && part.ends_with('>') => part.push(c),
            None if c == '&' => commands.push((std::mem::take(&mut part), true)),
            None if matches!(c, ';' | '|' | '\n') => commands.push((std::mem::take(&mut part), false)),
            None => part.push(c),
        }
    }
    commands.push((part, false));
    commands
}

/// All that the run the delivery quotes printed: [`delivery_run`] keeps its first line (at most 80
/// characters), which says a table is there but not the table (rc.18 gate, «mostrami l'output»). The
/// row is the latest clean run whose first printed line is that line, as the finders read it (its
/// `stdout_long` when it printed more than 200 characters, else its `stdout_head`), so a
/// chain whose last part only looked at a file has none. Blank lines around it dropped, the rest as it
/// printed (a table keeps its columns); None when the run printed nothing.
pub fn printed_whole(rows: &[Value], example: &Value) -> Option<String> {
    let first = example.get("output").and_then(Value::as_str).map(|o| o.replace('`', "'")).filter(|o| !o.is_empty())?;
    // A run shown out of a row that holds other runs' output too ([`chained_example`]): only its own.
    if let Some(own) = example.get("output_whole").and_then(Value::as_str) {
        return Some(own.to_string());
    }
    let printed = |r: &Value| -> Option<String> {
        let line = r["stdout_head"].as_str()?.lines().map(str::trim).find(|l| !l.is_empty())?;
        // The row's longer head when the run printed more than its first 200 characters.
        let out = r["stdout_long"].as_str().or(r["stdout_head"].as_str())?;
        (pycompat::text::head(line, 80).replace('`', "'") == first).then(|| out.trim_start_matches(['\n', '\r']).trim_end().to_string())
    };
    let clean: Vec<&Value> = rows.iter().rev().filter(|r| r["phase"] == "command" && r["ok"] == json!(true) && r["exit_code"] == json!(0)).collect();
    // The run of that very command first: two runs on two files may print the same header line.
    let command = example.get("command").and_then(Value::as_str).unwrap_or_default();
    let same = |r: &&Value| pycompat::text::split_ws(&earendel_job::developer_tools::without_comments(r["command"].as_str().unwrap_or_default())).join(" ") == command;
    clean.iter().copied().filter(same).find_map(printed).or_else(|| clean.iter().copied().find_map(printed))
}

/// A service the job started in the background and then reached (live 2026-11-30, J7: «Done. It is a
/// service in Node.», with no word on how to start it or where it answers): the background run of a
/// project script (or `npm start`), and, when a later clean run at the open level named
/// `localhost:PORT` or `127.0.0.1:PORT`, that address. A fenced level serves it on a leased port, so
/// its address is not the one the person gets. `{"command", "chain", "service", "address"?}`.
pub fn service_run(rows: &[Value], exists: &dyn Fn(&str) -> bool) -> Option<Value> {
    let address = pycompat::pyre!(r"(?:https?://)?(localhost|127\.0\.0\.1):(\d{2,5})\b");
    for (at, row) in rows.iter().enumerate().rev() {
        let (Some("background"), Some(line)) = (row.get("phase").and_then(Value::as_str), row.get("command").and_then(Value::as_str)) else { continue };
        // A long run the host moved to the background is a program's run, not a service started.
        if row.get("moved") == Some(&json!(true)) {
            continue;
        }
        // One plain command (`node main.js`, `npm start`, `uvicorn main:app`); a script it names is still there.
        let words: Vec<&str> = line.split_whitespace().collect();
        let skip = words.iter().take_while(|w| pycompat::pyre!(r"^[A-Za-z_]\w*=").is_search(w)).count();
        let names_script = words.get(skip + 1).is_some_and(|w| pycompat::pyre!(r"\.(?:py|js|mjs|cjs|sh|bash|zsh)$").is_search(w));
        if !and_parts(line).is_some_and(|p| p.len() == 1) || words.len() <= skip || (names_script && script_of(&words[skip..], &[], exists, row["backend"] == "open").is_none()) {
            continue;
        }
        // Reached by a later clean run while it ran: then it is a service. The address is the person's
        // only at the open level.
        let Some((open, port)) = rows[at + 1..].iter().filter(|r| {
            r["phase"] == "command" && r["ok"] == json!(true) && r["exit_code"] == json!(0) && r["stdout_head"].as_str().is_some_and(|o| !o.trim().is_empty())
        }).find_map(|r| address.search(r["command"].as_str().unwrap_or("")).map(|m| (r["backend"] == "open", format!("http://{}:{}", m.group(1).unwrap_or(""), m.group(2).unwrap_or(""))))) else { continue };
        let mut found = json!({"command": words.join(" "), "chain": true, "service": true});
        if open {
            found["address"] = json!(port);
        }
        return Some(found);
    }
    None
}

/// A command's top-level parts joined by `&&`, or None when it has anything else outside quotes (`;`, a
/// pipe, `||`, a background `&`, a redirection, a here-document): only then did every part succeed.
fn and_parts(command: &str) -> Option<Vec<String>> {
    let (mut parts, mut part, mut quote) = (Vec::new(), String::new(), None::<char>);
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                part.push(c);
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                part.push(c);
            }
            None if c == '&' && chars.peek() == Some(&'&') => {
                chars.next();
                parts.push(std::mem::take(&mut part).trim().to_string());
            }
            // A line broken right after `&&` is the same chain (rows hold the run as typed).
            None if c == '\n' && part.trim().is_empty() => part.push(' '),
            None if matches!(c, ';' | '|' | '&' | '<' | '>' | '\n' | '`') => return None,
            None => part.push(c),
        }
    }
    parts.push(part.trim().to_string());
    (quote.is_none() && parts.iter().all(|p| !p.is_empty())).then_some(parts)
}

fn open_script(program: &str, file: &str, open: bool) -> bool {
    open && match program {
        ".venv/bin/python" | ".venv/bin/python3" | "venv/bin/python" | "venv/bin/python3" => file.ends_with(".py"),
        "swift" => file.ends_with(".swift"),
        _ => false,
    }
}

/// The words that run a project script: its interpreter and the script's project path.
fn script_of(words: &[&str], cwd: &[String], exists: &dyn Fn(&str) -> bool, open: bool) -> Option<(String, String)> {
    const INTERPRETERS: [&str; 7] = ["python3", "python", "node", "bash", "sh", "zsh", "build/venv/bin/python3"];
    let (program, file) = (words.first()?, words.get(1)?);
    let known = INTERPRETERS.contains(program) && pycompat::pyre!(r"^[\w./-]+\.(?:py|js|mjs|cjs|sh|bash|zsh)$").is_match(file);
    let project_interpreter = open_script(program, file, open) && pycompat::pyre!(r"^[\w./-]+$").is_match(file);
    if file.starts_with('/') || !(known || project_interpreter) {
        return None;
    }
    let path = joined(cwd, file)?;
    let name = path.rsplit('/').next().unwrap_or(&path);
    let test = name.starts_with("test") || name.contains("_test.") || name.contains(".test.") || name.contains(".spec.");
    (exists(&path) && !test).then(|| (program.to_string(), path))
}

/// `path` read from `cwd`, both inside the project; None when it leaves it.
fn joined(cwd: &[String], path: &str) -> Option<String> {
    let mut parts = cwd.to_vec();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p.to_string()),
        }
    }
    Some(parts.join("/"))
}

/// The last clean run of a project script with arguments, every part of it joined by `&&`: a path it
/// names that the project no longer has (a sample the job made and removed) becomes FOLDER or FILE.
fn script_run(rows: &[Value], exists: &dyn Fn(&str) -> bool) -> Option<Value> {
    let path_word = pycompat::pyre!(r"^[\w./-]*[\w-]\.[A-Za-z][A-Za-z0-9]{0,4}$|^[\w.-]+/[\w./-]*$");
    for row in rows.iter().rev() {
        let line = match (row.get("phase").and_then(Value::as_str), row.get("command").and_then(Value::as_str)) {
            (Some("command"), Some(line)) => line,
            _ => continue,
        };
        // Rows hold the run whole (live 2026-11-30): a long chain is as good as a short one.
        if row.get("ok") != Some(&json!(true)) || row.get("exit_code") != Some(&json!(0)) || row.get("with_stdin") == Some(&json!(true)) {
            continue;
        }
        let Some(parts) = and_parts(line) else { continue };
        let mut cwd: Vec<String> = Vec::new();
        let mut found = None;
        for part in &parts {
            let words: Vec<&str> = part.split_whitespace().collect();
            if let ["cd", dir] = words.as_slice() {
                match (!dir.starts_with('/')).then(|| joined(&cwd, dir)).flatten() {
                    Some(next) => cwd = next.split('/').filter(|p| !p.is_empty()).map(str::to_string).collect(),
                    None => break,
                }
                continue;
            }
            // Leading assignments (`HOME=build/sample bash main.sh`): kept unless they name a removed sample.
            let skip = words.iter().take_while(|w| pycompat::pyre!(r"^[A-Za-z_]\w*=").is_search(w)).count();
            let Some((program, script)) = script_of(&words[skip..], &cwd, exists, row["backend"] == "open") else { continue };
            let arguments = &words[skip + 2..];
            if arguments.is_empty() || earendel_job::developer_tools::asks_help(part) {
                continue;
            }
            // A sample: a path the project no longer has, or one under build/ (the job's own scratch).
            let gone = |w: &str| !w.starts_with('-') && !w.starts_with('/') && path_word.is_match(w)
                && joined(&cwd, w).is_none_or(|p| !exists(&p) || p == "build" || p.starts_with("build/"));
            let placeholder = |w: &str| {
                let file = w.rsplit('/').next().unwrap_or(w).contains('.');
                if file { crate::language::pick("FILE", "FILE").to_string() } else { crate::language::pick("CARTELLA", "FOLDER").to_string() }
            };
            let mut shown: Vec<String> = words[..skip].iter().filter(|w| !gone(w.split_once('=').map_or("", |(_, v)| v))).map(|w| w.to_string()).collect();
            shown.push(program);
            shown.push(script);
            shown.extend(arguments.iter().map(|w| if gone(w) { placeholder(w) } else { w.to_string() }));
            found = Some(shown.join(" "));
        }
        if let Some(command) = found {
            // It ran once and printed: a program used from the Terminal, whatever the routing guessed.
            let printed = row.get("stdout_head").and_then(Value::as_str).is_some_and(|o| !o.trim().is_empty());
            return Some(json!({"command": command, "chain": true, "printed": printed}));
        }
    }
    None
}

/// The script's own usage line (`usage: main.py [-h] folder`, from a help run that exited 0): the run
/// with its required arguments, named as the program names them.
fn usage_run(rows: &[Value], exists: &dyn Fn(&str) -> bool) -> Option<Value> {
    for row in rows.iter().rev() {
        let (Some(line), Some(out)) = (row.get("command").and_then(Value::as_str), row.get("stdout_head").and_then(Value::as_str)) else { continue };
        if row.get("phase").and_then(Value::as_str) != Some("command") || row.get("exit_code") != Some(&json!(0)) {
            continue;
        }
        // The usage up to its first blank line: a long one wraps its arguments onto the next lines.
        let usage = out.trim_start().lines().map(str::trim).take_while(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
        let Some(rest) = usage.strip_prefix("usage:").or_else(|| usage.strip_prefix("Usage:")) else { continue };
        let mut words = rest.split_whitespace();
        let Some(name) = words.next() else { continue };
        let Some(parts) = and_parts(line) else { continue };
        let Some((program, script)) = parts.iter().find_map(|part| {
            let words: Vec<&str> = part.split_whitespace().collect();
            (earendel_job::developer_tools::asks_help(part)).then(|| script_of(&words, &[], exists, row["backend"] == "open")).flatten()
        }) else { continue };
        if script.rsplit('/').next() != name.rsplit('/').next() {
            continue;
        }
        let tail = pycompat::pyre!(r"\[[^\]]*\]").sub("", &words.collect::<Vec<_>>().join(" "), 0);
        let mut shown = vec![program, script];
        shown.extend(tail.split_whitespace().filter(|w| !w.starts_with('-') && !w.contains("...") && !w.contains('|'))
            .map(|w| w.trim_matches(|c| c == '<' || c == '>').to_uppercase()));
        return Some(json!({"command": shown.join(" "), "chain": true}));
    }
    None
}

/// A unique app bundle in the project or its build folder, as a shell argument.
fn window_bundle(root: &std::path::Path) -> Option<String> {
    let mut matches = [root.to_path_buf(), root.join("build")].into_iter()
        .filter(|folder| std::fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir()))
        .filter_map(|folder| std::fs::read_dir(folder).ok()).flatten().flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()) && entry.path().extension().is_some_and(|e| e == "app"))
        .filter(|entry| entry.path().join("Contents/Info.plist").is_file())
        .filter_map(|entry| entry.path().strip_prefix(root).ok()?.to_str().map(str::to_string));
    let name = matches.next()?;
    if matches.next().is_some() || name.chars().any(char::is_control) {
        return None;
    }
    let escaped = shell_path(&name, "");
    Some(if name.contains('/') { escaped } else { format!("./{escaped}") })
}

/// `delivery_parts(contract, desktop_name, example, project_dir)`: what a delivered project is, in a
/// sentence for the person (S4, 2026-10-28), and how to use it where it already is, in Earendel's project
/// folder: the Terminal command, with the output of a run the job really made, never an invented one.
/// The first part goes in the answer, after the headline: what it is and, for a program the person runs,
/// the one command; the second goes in the answer's details («What Arc did»), the `cd` into the project
/// folder included (founder, 2026-11-30: «a me interessa sempre il risultato in chat»). No remark that
/// does not apply to this kind of project, no internal terms.
/// The key of a delivery's contract ([`delivery_parts`]) that lists the files the job made or changed, when
/// known: only a page among them makes the delivery a web page.
pub const MADE_FILES: &str = "made_files";

pub fn delivery_parts(contract: &Value, desktop_name: Option<&str>, example: &Value, project_dir: Option<&str>) -> R<(String, Vec<String>)> {
    delivery_parts_quoting(contract, desktop_name, example, project_dir, &mut None)
}

/// [`delivery_parts`], and the run its details quote («During the checks `…` printed …»): the command as
/// the person runs it and what the job's run printed, for the job card's face (rc.18 gate: «mostrami
/// l'output», the table only inside «What Arc did»). None when the details quote no run.
pub fn delivery_parts_run(contract: &Value, desktop_name: Option<&str>, example: &Value, project_dir: Option<&str>) -> R<(String, Vec<String>, Option<(String, String)>)> {
    let mut quoted = None;
    let (text, how) = delivery_parts_quoting(contract, desktop_name, example, project_dir, &mut quoted)?;
    Ok((text, how, quoted))
}

fn delivery_parts_quoting(contract: &Value, desktop_name: Option<&str>, example: &Value, project_dir: Option<&str>, quoted: &mut Option<(String, String)>) -> R<(String, Vec<String>)> {
    let runtime = py::dget(contract, Field::Runtime.name())?;
    let packaged_window = py::truthy(&py::dget(contract, Field::NeedsLaunch.name())?) && runtime.as_str() == Some("rust");
    let open = contract[Field::OpenTerminal.name()] == true;
    let window = packaged_window || (open && contract[Field::WindowApp.name()] == true);
    // A web page at the project's top (prova guidata 2026-11-27, «pong»: an index.html and a
    // small server.py read as a Python command-line program): the page opens by itself beside the
    // chat (ChatBrowser.swift), so the delivery says that, and no Terminal command.
    let root = project_dir.filter(|d| !d.is_empty()).map(|d| local_dir(d, &std::env::var("HOME").unwrap_or_default()));
    // The files this job made or changed, when the caller knows them ([`MADE_FILES`]): a page an earlier
    // job left in the project is not this delivery (rc.18 walk 2026-12-10: a window app added beside the
    // clock page of the job before was told «È una pagina web»).
    let made: Option<Vec<&str>> = contract.get(MADE_FILES).and_then(Value::as_array).map(|m| m.iter().filter_map(Value::as_str).collect());
    let made_here = |path: &str| made.as_ref().is_none_or(|m| m.contains(&path));
    // Also a page in public/ or static/ beside a small server (rc.5 walk: Node's public/index.html).
    let has_page = root.as_ref().is_some_and(|r| {
        std::iter::once((r.clone(), "")).chain(answer::PAGE_FOLDERS.iter().map(|f| (r.join(f), *f))).filter_map(|(d, f)| std::fs::read_dir(d).ok().map(|e| (e, f))).any(|(entries, folder)| {
            entries.flatten().any(|e| e.file_name().to_str().is_some_and(|n| {
                n.to_ascii_lowercase().ends_with(".html") && made_here(&if folder.is_empty() { n.to_string() } else { format!("{folder}/{n}") })
            }) && e.path().is_file())
        })
    });
    // Or a server whose own source holds the page it serves (rc.5 walk: a counter's page in main.js, no
    // .html, read as «un servizio»): a page only at the open level, where «Apri» starts that server; at
    // Protected and Ask the host starts none, so it is a program the person starts from the Terminal.
    let served = !has_page && root.as_deref().and_then(crate::task_loop::project_server::served_page).is_some_and(|source| made_here(&source));
    let has_page = has_page || (served && open);
    let served_fenced = served && !open;
    // What was delivered decides, not the routing guess (rc.5 walk: a Vite page with window_app from the
    // router's «graphical» read as «un'app con finestra»): a page and no window bundle is a web page.
    let bundled = root.as_deref().and_then(window_bundle).is_some();
    let delivered_page = has_page && !packaged_window && !bundled;
    // Keep an old page out of a command-line delivery even if the request
    // mentioned the frontend. A run and a known change set outweigh a route.
    let ran_and_printed = example.get("service") != Some(&json!(true))
        && (example.get("printed") == Some(&json!(true)) || example.get("output").and_then(Value::as_str).is_some_and(|o| !o.is_empty()));
    let printed_program = made.as_ref().is_some_and(|files| !files.is_empty()) && ran_and_printed;
    let inferred_page = !printed_program && py::dget(contract, Field::Role.name())?.as_str() == Some("frontend");
    if delivered_page || (!window && !served_fenced && (has_page || inferred_page)) {
        return Ok((tr("È una pagina web: si apre da sola nel browser accanto alla chat; «Apri» la riapre, e la trovi anche in Artifacts.").to_string(), Vec::new()));
    }
    let swift_sources = open && window && root.as_ref().and_then(|r| std::fs::read_dir(r).ok()).is_some_and(|entries|
        entries.flatten().any(|e| e.path().extension().is_some_and(|ext| ext == "swift") && e.file_type().is_ok_and(|t| t.is_file())));
    let kind = if window {
        tr("un’app con finestra")
    } else {
        match py::dget(contract, Field::Role.name())?.as_str() {
            // A project the job started and kept running as a service is one, whatever the request said.
            _ if example.get("service") == Some(&json!(true)) => tr("un servizio"),
            // A run that ended after printing is a command-line program, even when the router guessed a
            // backend (rc.18 walk 2026-12-09: the folder «Registri server» made a log counter «un servizio»).
            Some("backend") if !ran_and_printed => tr("un servizio"),
            Some("backend") => tr("un programma da riga di comando"),
            Some("frontend") if !printed_program => tr("un sito"),
            // Whatever role the router gave it (rc.18 gate 2: «a little terminal tool» read as «un progetto»).
            _ if ran_and_printed || contract[Field::Request.name()].as_str().is_some_and(earendel_core::developer_intent::requests_cli) => tr("un programma da riga di comando"),
            _ => tr("un progetto"),
        }
    };
    let language = match runtime.as_str() {
        _ if swift_sources => Some("Swift"),
        Some("shell") if window => None,
        Some("rust") => Some("Rust"),
        Some("python") => Some("Python"),
        Some("node") => Some("Node"),
        Some("shell") => Some("shell"),
        other => other.and_then(earendel_core::developer_intent::interpreted_cli).map(|cli| cli.title),
    };
    let mut text = trf!("È {}", kind);
    text.push_str(&match language {
        Some(language) => format!(" in {language}."),
        None => ".".into(),
    });
    let project_dir = project_dir.filter(|d| !d.is_empty());
    if open && window && !packaged_window {
        if let (Some(dir), Some(bundle)) = (project_dir, root.as_deref().and_then(window_bundle)) {
            let how = trf!(" Per usarlo, apri il Terminale e scrivi:\n\n```\n{}\n```", format!("cd {dir}\nopen {bundle}"));
            return Ok((text, vec![how.trim_start().to_string()]));
        }
    }
    if packaged_window {
        if let Some(name) = desktop_name.filter(|n| !n.is_empty()) {
            return Ok((trf!("{} L’app è sulla Scrivania: {}. Aprila con doppio clic; i sorgenti sono anche in Scarica.", text, name), Vec::new()));
        }
        if let Some(dir) = project_dir {
            return Ok((
                trf!("{} Non l’ho ancora vista aprirsi sul tuo Mac e non è sulla Scrivania: è nella cartella build del progetto.", text),
                vec![trf!("Per aprirla dal Terminale:\n\n```\nopen {}/build\n```", dir)],
            ));
        }
        return Ok((
            trf!(
                "{} Non l’ho ancora vista aprirsi sul tuo Mac e non è sulla Scrivania: scarica il progetto con Scarica, l’app è nella cartella build, e aprila con doppio clic.",
                text
            ),
            Vec::new(),
        ));
    }
    // A Cargo package the open level built with cargo (`cargo_run`, from the job's checks): the person
    // runs it with `cargo run`, as anyone does a Rust project; build/app is the same program.
    let cargo = runtime.as_str() == Some("rust") && contract.get(Field::CargoRun.name()) == Some(&json!(true));
    let field = |key: &str| if example.is_object() { py::dget(example, key) } else { Ok(Value::Null) };
    let (recorded, printed) = (field("command")?, field("output")?);
    let (mut command, mut output) = (None, None);
    let chain = example.is_object() && example.get("chain") == Some(&json!(true));
    let folder = example.get("folder").and_then(Value::as_str).filter(|f| chain && !f.is_empty());
    if chain && py::truthy(&recorded) {
        // A chain the job really ran (chained_example): shown as it ran, its output when it printed.
        command = Some(py::str_of(&recorded));
        // A run with no output recorded prints nothing here: `str_of` of a missing value is Python's
        // «None» (rc.18 walk 2026-12-09: «printed `None`»).
        output = printed.as_str().map(str::to_string).filter(|o| !o.is_empty());
    } else if py::truthy(&recorded) && py::truthy(&printed) {
        let joined = pycompat::text::split_ws(&py::str_of(&recorded)).join(" ");
        command = Some(pycompat::pyre!(r"^build/app\b").sub("./build/app", &joined, 1).replace('`', "'"));
        output = Some(pycompat::text::split_ws(&py::str_of(&printed)).join(" ").replace('`', "'"));
    } else if cargo {
        command = Some("cargo run".to_string());
    } else if let Some(entry) = runtime.as_str().and_then(entry_command).filter(|_| example.get("no_run") != Some(&json!(true))) {
        // Without a recorded run the person still gets the command the brief fixes (rc1 row 36:
        // only `cd` was shown after a correction), but only when the project has that file
        // (collaudo-f72833bb 2026-11-26: «python3 main.py» shown for a project made of
        // data_generator.py and analyzer.py).
        let file = entry.rsplit(' ').next().unwrap_or(entry).trim_start_matches("./");
        let root = project_dir.filter(|d| !d.is_empty()).map(|d| local_dir(d, &std::env::var("HOME").unwrap_or_default())).filter(|r| r.is_dir());
        if root.is_none_or(|r| r.join(file).exists()) {
            command = Some(entry.to_string());
        }
    }
    // A service starts with the project's own start script (package.json), unless the job started it
    // with another run, the one that answered at the address (live 2026-11-30, J7).
    let role = py::dget(contract, Field::Role.name())?;
    let service = example.get("service") == Some(&json!(true));
    let starts = service || role.as_str() == Some("backend") || served_fenced;
    let address = example.get("address").and_then(Value::as_str).filter(|_| service);
    if starts {
        let root = project_dir.map(|d| local_dir(d, &std::env::var("HOME").unwrap_or_default()));
        if let Some(start) = root.and_then(|r| package_script(&r, "start")) {
            if !service || command.as_deref() == Some(start.as_str()) {
                // What another run printed is not what `npm start` prints.
                if command.as_deref() != Some(start.as_str()) {
                    output = None;
                }
                command = Some("npm start".to_string());
            }
        }
    }
    // Its server's own command when nothing else gave one (a Python server.py, not main.py).
    if command.is_none() && served_fenced {
        command = root.as_deref().and_then(crate::task_loop::project_server::served_command);
    }
    let Some(dir) = project_dir else {
        return Ok((trf!("{} Scarica il progetto con Scarica: il programma e i sorgenti sono nella cartella.", text), Vec::new()));
    };
    // Without a command the host saw run, it does not say what kind of program it is (a library, a
    // program that needs a file): only that it is a project in its language.
    if command.is_none() && !window && !starts && role.as_str() != Some("frontend") && !ran_and_printed {
        text = trf!("È {}", tr("un progetto"));
        text.push_str(&language.map_or(".".to_string(), |l| format!(" in {l}.")));
    }
    let root = local_dir(dir, &std::env::var("HOME").unwrap_or_default());
    let (ran, notes) = match &command {
        Some(c) if open => (c.clone(), Vec::new()),
        Some(c) => person_command(c, &root),
        None => (String::new(), Vec::new()),
    };
    let setup = setup_command(&root, cargo).filter(|_| notes.is_empty());
    let python_setup = open && setup == Some("pip install -r requirements.txt");
    let project_venv = [".venv", "venv"].into_iter().find(|d| python_setup && root.join(d).join("bin/python").is_file());
    let venv = project_venv.unwrap_or(".venv");
    // What the person types; the run quoted below stays the one the job made.
    let shown = match ran.strip_prefix("./build/app").filter(|rest| cargo && (rest.is_empty() || rest.starts_with(' '))) {
        Some("") => "cargo run".to_string(),
        Some(args) => format!("cargo run --{args}"),
        None if python_setup && (ran.starts_with("python3 ") || ran.starts_with("python ")) => format!("{venv}/bin/{ran}"),
        None => ran.clone(),
    };
    // The answer says the one command; the details say where to type it (the `cd` into Application
    // Support is never the headline: founder, 2026-11-30).
    if command.is_some() {
        let ticks = "`".repeat(1 + shown.split(|c| c != '`').map(str::len).max().unwrap_or(0));
        let quoted = format!("{ticks}{shown}{ticks}");
        text.push(' ');
        text.push_str(&match (starts, address) {
            (true, Some(address)) => trf!("Per avviarlo: {} nella cartella del progetto; risponde su {}.", quoted, address),
            (true, None) => trf!("Per avviarlo: {} nella cartella del progetto.", quoted),
            _ => trf!("Per usarlo: {} nella cartella del progetto.", quoted),
        });
    }
    let mut how = Vec::new();
    // The one setup command first, when the project declares dependencies and the person's Terminal does
    // not already find them where the job put them (a fenced level's build/venv, build/node_modules).
    let setup = setup.map(|cmd| {
        if python_setup {
            let create = if project_venv.is_some() { "" } else { "python3 -m venv .venv\n" };
            format!("{create}. {venv}/bin/activate\npython -m pip install -r requirements.txt")
        } else {
            cmd.to_string()
        }
    });
    // The `cd` only before the command the answer shows; without one, nothing to type (live 2026-11-30:
    // «Per usarlo, apri il Terminale e scrivi: cd …» over a lone `cd`).
    if command.is_some() {
        let typed = setup.as_deref().into_iter().chain([shown.as_str()]).collect::<Vec<_>>().join("\n");
        how.push(trf!(" Per usarlo, apri il Terminale e scrivi:\n\n```\n{}\n```", format!("cd {dir}\n{typed}")).trim_start().to_string());
    } else if let Some(setup) = setup {
        how.push(trf!("Per prepararlo, apri il Terminale e scrivi:\n\n```\n{}\n```", format!("cd {dir}\n{setup}")));
    }
    if let Some(folder) = folder {
        how.push(trf!("Il comando lavora nella cartella {} del progetto: lì trovi i file che scrive.", folder));
    }
    let outputs = build_outputs(&local_dir(dir, &std::env::var("HOME").unwrap_or_default()));
    if !outputs.is_empty() {
        let mut names: Vec<String> = outputs.iter().take(8).cloned().collect();
        if outputs.len() > 8 {
            names.push(trf!("e altri {}", outputs.len() - 8));
        }
        how.push(trf!("I file in build/: {}.", names.join(", ")));
    }
    how.extend(notes.into_iter().map(str::to_string));
    // The command as the person runs it (live test 2026-11-29, J4: «`python3 main.py` printed …» beside
    // `build/venv/bin/python3 main.py`; outside the job's environment the first finds no numpy).
    if let (Some(_), Some(output)) = (command, output) {
        how.push(trf!("\n\nDurante le prove `{}` ha stampato `{}`.", ran, output).trim_start().to_string());
        *quoted = Some((ran, output));
    }
    Ok((text, how))
}

/// The one command that installs what the project in `root` declares it needs: `npm install` for a
/// package.json with dependencies, `pip install -r requirements.txt` for a requirement, `cargo build`
/// for a Cargo dependency when the person runs it with cargo (`cargo`); none without any.
pub fn setup_command(root: &std::path::Path, cargo: bool) -> Option<&'static str> {
    let read = |name: &str| std::fs::read_to_string(root.join(name)).ok();
    if let Some(package) = read("package.json").and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        let declared = |key: &str| package[key].as_object().is_some_and(|m| !m.is_empty());
        return (declared("dependencies") || declared("devDependencies")).then_some("npm install");
    }
    if read("requirements.txt").is_some_and(|t| t.lines().map(str::trim).any(|l| !l.is_empty() && !l.starts_with('#'))) {
        return Some("pip install -r requirements.txt");
    }
    let manifest = read("Cargo.toml").filter(|_| cargo)?;
    let mut section = "";
    let declared = manifest.lines().map(str::trim).any(|line| {
        if line.starts_with('[') {
            section = line;
            return false;
        }
        matches!(section, "[dependencies]" | "[dev-dependencies]") && line.contains('=') && !line.starts_with('#')
    });
    declared.then_some("cargo build")
}

/// The command of a package.json script (`start`) in the project folder `root`, when it has one.
pub fn package_script(root: &std::path::Path, name: &str) -> Option<String> {
    let package: Value = serde_json::from_str(&std::fs::read_to_string(root.join("package.json")).ok()?).ok()?;
    package["scripts"][name].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// A run-only job's answer in the chat: the host's headline and Arc's report, no archive and no
/// command to run (live final27t, 2026-11-03: a question about the code ended with an archive).
pub fn run_only_text(acceptance: &Value, summary: &Value) -> String {
    let headline = earendel_job::developer_checker::headline("", &Value::Null, acceptance).unwrap_or_default();
    // The answer keeps its lines (files and line numbers); finish already caps its length.
    match summary.as_str().map(str::trim).filter(|t| !t.is_empty()) {
        Some(answer) => format!("{headline}\n\n{answer}"),
        None => headline,
    }
}

/// Whether a model error means the model was not ready (still loading, or the engine not answering)
/// rather than broken: the engine answers 503 while it loads a model (`waits_for_model`).
fn model_not_ready(reason: &str, result: &Value) -> bool {
    let status = result.get("metrics").and_then(|m| m.get("upstream_status"));
    reason == "local_model_unreachable" || (reason == "local_model_failed" && status == Some(&json!(503)))
}

/// Why a run-only job gave no answer, in the chat: never an archive, never "build e test"; what
/// happened in plain words and what to do next (collaudo 2026-11-26 e5: «the job stopped on an error»).
pub fn run_only_failure_text(reason: &str) -> String {
    let (why, next) = match reason {
        "local_model_failed" | "local_model_unreachable" | "local_model_incomplete" | "local_model_truncated" | "local_model_invalid" | "model_output_too_large" => (
            tr("il modello locale non ha risposto (può essere ancora in caricamento: riprova tra qualche minuto)"),
            tr("Se si ripete, prova un altro modello per questa chat."),
        ),
        "local_model_timeout" | "developer_deadline" => (tr("è finito il tempo a disposizione"), tr("Prova con una domanda più precisa, su una parte del progetto.")),
        "turn_limit" | "no_tool_calls" => (tr("ho usato tutti i passi a disposizione senza arrivare a una risposta"), tr("Prova con una domanda più precisa, su una parte del progetto.")),
        "project_context_too_large" => (tr("il progetto è troppo grande da leggere in una volta"), tr("Chiedimi di una parte alla volta, nominando i file che contano.")),
        _ => (tr("il lavoro si è fermato per un errore interno di Earendel"), tr("Riprova la domanda; se si ripete, scrivila con altre parole.")),
    };
    earendel_i18n::trf!("Non ho potuto rispondere: {}. Non ho cambiato nessun file del progetto. {}", why, next)
}

/// The text of a job that ended on an error raised in the host (owned.rs's `Err(Exc)` branch), by the
/// error's message: what happened and what to do next. It said «Non dichiaro un eseguibile
/// disponibile» for every cause, a missing tool on a fresh Mac included.
pub fn broken_job_text(reason: &str, notice: &str) -> String {
    let status = earendel_sandbox::toolchains::mirror_status(&earendel_sandbox::toolchains::mirror_dir());
    broken_job_text_with(reason, notice, &status)
}

/// [`broken_job_text`] with the engine's download status (`offline-packages/status.json`): on a Mac
/// without Node or Rust the engine fetches the pinned official build (`node-toolchain`,
/// `rust-toolchain`, engine/src/mirror.rs).
pub fn broken_job_text_with(reason: &str, notice: &str, status: &Value) -> String {
    // The person said no to downloading a missing tool, or its install failed (missing_tools.rs).
    if let Some(text) = missing_tools::stop_text(reason) {
        return if notice.is_empty() { text } else { format!("{text}\n\n{notice}") };
    }
    // A tool the Mac lacks, named with the way to get it (first install, 2026-11-26: a new user's Mac
    // has no Node, no Rust and no Apple command line tools; the reason carries them after «: »).
    if let Some(tools) = reason.strip_prefix("project_prerequisite_missing: ") {
        // While Earendel downloads the toolchain it says how far; failed, it also names the way by hand.
        let fetched = |key: &str, name: &str, site: &str| -> Option<String> {
            let percent = status[key]["percent"].as_u64().unwrap_or(0);
            match status[key]["state"].as_str() {
                Some("queued" | "downloading") => Some(trf!("Earendel sta ancora scaricando {} ({}%): chiedimelo di nuovo tra qualche minuto.", name, percent)),
                Some("paused") => Some(trf!("Il download di {} per Earendel è in pausa ({}%): quando riprende e finisce, chiedimelo di nuovo.", name, percent)),
                Some("failed") => Some(trf!("Il download di {} per Earendel non è riuscito e riprova da solo: chiedimelo di nuovo tra qualche minuto, oppure installalo da {}.", name, site)),
                _ => None,
            }
        };
        let mut lines: Vec<String> = Vec::new();
        for tool in tools.split(", ") {
            let line = match tool {
                "node" => fetched("node-toolchain", "Node.js", "nodejs.org").unwrap_or_else(|| tr("Node.js non è installato su questo Mac: installalo da nodejs.org, poi chiedimelo di nuovo.").to_string()),
                "rustc" | "cargo" => fetched("rust-toolchain", "Rust", "rustup.rs").unwrap_or_else(|| tr("Rust non è installato su questo Mac: installalo da rustup.rs, poi chiedimelo di nuovo.").to_string()),
                // Only the person can install them (xcode-select asks them to accept Apple's licence).
                "clang" => tr("Per compilare servono gli strumenti da riga di comando di Apple: in Terminale scrivi xcode-select --install, poi chiedimelo di nuovo.").to_string(),
                _ => continue,
            };
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        if !lines.is_empty() {
            let mut text = format!("{} {}", tr("Il lavoro non è partito."), lines.join(" "));
            if !notice.is_empty() {
                text.push_str("\n\n");
                text.push_str(notice);
            }
            return text;
        }
    }
    let reason = reason.split(": ").next().unwrap_or(reason);
    let (what, next) = match reason {
        "project_prerequisite_missing" => (
            tr("Il lavoro non è partito: su questo Mac manca lo strumento che serve a questo tipo di progetto (rustc e clang per Rust, python3 per Python, node per Node)."),
            tr("Installalo e riprova, oppure chiedi lo stesso programma in un altro linguaggio."),
        ),
        "workspace_busy" => (
            tr("Il lavoro non è partito perché un altro comando sta usando il progetto."),
            tr("Attendi che finisca oppure interrompilo prima di riprovare."),
        ),
        "sandbox_probe_failed" => (
            tr("Il lavoro non è partito perché la verifica dell’isolamento del progetto non è riuscita."),
            tr("Riavvia Earendel e riprova la richiesta."),
        ),
        "sandbox_unavailable" => (
            tr("Il lavoro non è partito perché Earendel non trova sandbox-exec su questo Mac."),
            tr("Controlla che /usr/bin/sandbox-exec sia disponibile e riprova."),
        ),
        "project_confinement_unavailable" => (
            tr("Il lavoro non è partito: lo spazio protetto in cui Earendel esegue i comandi non è disponibile."),
            tr("Riavvia Earendel e riprova la richiesta."),
        ),
        "attachment_unreadable" => (tr("Il lavoro non è partito: non riesco a leggere un allegato del messaggio."), tr("Allegalo di nuovo, o in un altro formato, e riprova.")),
        "copied_data_selection_required" => (
            tr("Il lavoro non è partito: per questa richiesta serve una copia del database scelta in Progetti locali."),
            tr("Scegli la copia in Progetti locali e riprova."),
        ),
        "artifact_publication_failed" | "artifact_storage_failed" | "artifact_verification_failed" | "source_publication_failed" | "invalid_source_export"
        | "source_finalization_timeout" | "developer_deadline" => (
            tr("Il lavoro è finito, ma non sono riuscito a mettere il progetto nella chat."),
            tr("I file sono nella cartella del progetto: scrivimi cosa fare e continuo da lì, oppure riprova la richiesta."),
        ),
        _ => (
            tr("Il lavoro si è fermato per un errore interno di Earendel prima della consegna: non c’è un programma pronto da usare."),
            tr("Riprova la richiesta; se si ripete, scrivila con altre parole."),
        ),
    };
    format!("{what} {next}{notice}")
}

/// A failed job's text when nothing of the project could be kept for the person: what to do next.
pub fn nothing_kept_text(text: &str, reason: &str, result: &Value) -> String {
    // A model error already says its own next step (failure_text).
    if model_not_ready(reason, result) || reason.starts_with("local_model_") && reason != "local_model_timeout" || reason == "model_output_too_large" {
        return text.to_string();
    }
    format!("{text}{}", tr(NOTHING_KEPT_NEXT))
}

/// What the person can do next when nothing of a failed job could be kept ([`nothing_kept_text`]).
const NOTHING_KEPT_NEXT: &str = "\n\nScrivimi qui cosa cambiare, o chiedi una parte più piccola, e riprovo.";
/// What the person can do next with a failed job's project ([`incomplete_text`]).
const KEPT_NEXT: &str = "\n\nIl progetto è conservato così com’è: usa Scarica per salvarlo, oppure scrivimi qui cosa cambiare e continuo dallo stesso progetto.";

/// The text that closes a project job after Stop or an error, split for the answer: why it ended (its
/// first paragraph, unless that is the bare «Request cancelled.» the opening already says, or only opens a
/// list) and what the person can do next go above the closed line; the runs, the notes and the rest stay
/// inside (live 2026-11-30: «use Download…» and the model's error were only inside the line).
pub fn closing_in_sight(detail: &str) -> (Option<String>, Vec<String>, String) {
    // Either language: the notice comes from the host's language, the rest from the request's.
    let both = |italian: &'static str| [Some(italian), earendel_i18n::english_of(italian)].into_iter().flatten();
    // stop_facts_text's last paragraph after the runs.
    let stop = "Sui file scritti finora ho eseguito:\n\n{}\n\nScrivimi cosa fare e continuo dallo stesso progetto.";
    let next: Vec<&str> = both(KEPT_NEXT).chain(both(NOTHING_KEPT_NEXT)).map(str::trim)
        .chain(both(stop).filter_map(|t| t.rsplit("\n\n").next()).map(str::trim)).collect();
    let notice: Vec<&str> = both(earendel_core::reasoning::CANCELLED).collect();
    let (mut why, mut then, mut rest) = (None, Vec::new(), Vec::new());
    let mut first = true;
    for paragraph in detail.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        if notice.contains(&paragraph) {
            rest.push(paragraph);
            continue;
        }
        if next.contains(&paragraph) {
            then.push(paragraph.to_string());
        } else if first && !paragraph.ends_with(':') && !paragraph.starts_with("- ") {
            why = Some(paragraph.to_string());
        } else {
            rest.push(paragraph);
        }
        first = false;
    }
    (why, then, rest.join("\n\n"))
}

/// `incomplete_text(text)`.
pub fn incomplete_text(text: &str) -> String {
    // Facts only (coordinator, 2026-11-25): the project as it is, the full package, no «incompleto».
    format!("{text}{}", tr(KEPT_NEXT))
}

/// The terminal text of a failed job (`run_owned`'s `if not result.get('ok')` branch).
/// [`failure_text`] with the helpers that really worked: a job stopped by the time limit or an error
/// still says what its helpers did (final22 gym: four builders passed their checks, one at a time, and
/// the failed delivery did not say so).
pub fn failure_with_helpers(reason: &str, result: &Value, history: &[Value], request: &str) -> R<String> {
    Ok(with_helpers(&failure_text(reason, result, history)?, request, history))
}

pub fn failure_text(reason: &str, result: &Value, history: &[Value]) -> R<String> {
    // Facts only (founder decision 2026-11-25): why the job stopped and what ran, never a verdict.
    py::dget(result, "review_status")?; // a result that is not a dict still raises, as before
    let checks: Vec<&Value> = history.iter().filter(|r| r.get("phase") == Some(&json!("check"))).collect();
    let no_source = history.iter().any(|r| r.get("phase") == Some(&json!("source")) && r.get("reason") == Some(&json!("source_creation_required")));
    // Plain words and, where the person's next step is not «tell me what to change» (said by
    // incomplete_text or nothing_kept_text), that step (collaudo 2026-11-26: «(turn_limit)»).
    let (why, next) = match reason {
        "missing_static_file" => (
            format!("{} {}", earendel_i18n::pick("il file richiesto non è stato creato:", "the requested file was not created:"),
                    result["declared_output"].as_str().unwrap_or_default()), None),
        "cloud_project_failed" => (
            history.iter().rev().filter(|r| r["reason"] == reason)
                .find_map(|r| r["metrics"]["upstream_error"].as_str()).filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| crate::language::pick("il modello cloud non ha completato la richiesta", "the cloud model could not complete the request")).to_string(),
            None,
        ),
        "local_model_timeout" => (tr("la generazione locale non è finita nel tempo disponibile").to_string(), None),
        "developer_deadline" => (tr("è finito il tempo totale del lavoro").to_string(), None),
        "turn_limit" => (tr("ha usato tutti i passi che un lavoro può fare").to_string(), None),
        "no_tool_calls" => (
            tr("il modello ha risposto più volte senza lavorare sul progetto").to_string(),
            Some(tr("Riprova la domanda; se si ripete, scrivila con altre parole.")),
        ),
        "project_context_too_large" => (
            tr("il progetto è troppo grande da leggere in una volta").to_string(),
            Some(tr("Chiedimi una parte alla volta, nominando i file che contano.")),
        ),
        "source_preservation_required" => (
            tr("la richiesta chiedeva di lasciare invariati tutti i sorgenti, e un comando eseguito durante il lavoro ne ha cambiato qualcuno").to_string(),
            Some(tr("Guarda quali in Rivedi o annulla e ripristinali; poi chiedimi di nuovo il controllo.")),
        ),
        "migration_not_verified" => (
            tr("la migrazione non è andata a buon fine sulla copia del database, quindi non l\u{2019}ho applicata").to_string(),
            Some(tr("La copia attuale è rimasta com\u{2019}era. Qui sotto c\u{2019}è quello che è stato eseguito: dimmi cosa cambiare in migration.sql.")),
        ),
        "source_limit" => (
            tr("durante il lavoro il progetto è diventato più grande di quanto questo tipo di lavoro legga in una volta").to_string(),
            Some(tr("Rimanda la richiesta: un progetto di queste dimensioni passa al motore che lo legge a parti.")),
        ),
        "correction_limit" if checks.is_empty() && no_source => (tr("non è stato scritto nessun sorgente, quindi build e test non sono partiti").to_string(), None),
        "correction_limit" => (tr("sono finiti i tentativi a disposizione").to_string(), None),
        _ if model_not_ready(reason, result) => (
            tr("il modello non era pronto (si stava caricando, o il motore non rispondeva)").to_string(),
            Some(tr("Riprova tra qualche minuto, quando il modello è caricato.")),
        ),
        "local_model_failed" | "local_model_incomplete" | "local_model_truncated" | "local_model_invalid" | "model_output_too_large" => (
            tr("il modello si è interrotto per un errore del motore").to_string(),
            Some(tr("Riprova; se si ripete, prova un altro modello per questa chat.")),
        ),
        _ => (tr("si è fermato per un errore interno di Earendel").to_string(), Some(tr("Riprova la richiesta; se si ripete, scrivila con altre parole."))),
    };
    let mut text = trf!("Il lavoro si è fermato prima della consegna: {}.", why);
    if let Some(next) = next {
        text.push(' ');
        text.push_str(next);
    }
    // The model's own last words when nothing was written (tool_loop.rs `last_words`): the only answer
    // the person can get from the job (audit 2026-11-29).
    if let Some(words) = result.get("last_words").and_then(Value::as_str).map(str::trim).filter(|w| !w.is_empty()) {
        text.push_str("\n\n");
        text.push_str(&trf!("Le ultime parole del modello: «{}»", words));
    }
    // The last run of each check, as the delivery lists them.
    let mut last: Vec<Value> = Vec::new();
    for row in &checks {
        let what = format!("{} {}", py::str_of(&row["profile"]), py::str_of(&row["path"])).trim().to_string();
        let entry = earendel_job::tool_loop::ran_entry(&what, row, "host");
        last.retain(|e| e["what"] != entry["what"]);
        last.push(entry);
    }
    if !last.is_empty() {
        text.push_str("\n\n");
        text.push_str(&earendel_job::developer_checker::facts_lines(&last).join("\n"));
    }
    Ok(text)
}

// ---------------------------------------------------------------------------------------------
// The module, function by function

impl<'e> Rt<'e> {
    /// `pending_clarification(loop, body, headers)`: the open-questions receipt the current user
    /// message answers, or None.
    ///
    /// Host state decides: the user message's parent is an assistant message whose job stopped
    /// with state needs_clarification in this account's records, in the same chat. No model and
    /// no keywords are involved; a client cannot forge a receipt.
    pub fn pending_clarification(&self, lp: &Value, body: &Value, headers: &Value) -> R<Value> {
        if let Some(f) = self.global("pending_clarification") {
            return self.call_global(&f, vec![lp.clone(), body.clone(), headers.clone()], Map::new(), Mode::Await);
        }
        let direct = if py::is_dict(body) { py::dget(body, "user_message")? } else { Value::Null };
        let parent = if py::is_dict(&direct) { py::dget(&direct, "parentId")? } else { Value::Null };
        let auth = self.auth_from(lp, headers)?;
        if !py::is_str(&parent) || !py::truthy(&parent) || !py::truthy(&auth) || !py::truthy(&py::dget(body, "chat_id")?) {
            return Ok(Value::Null);
        }
        let lookup = (|| -> R<Value> {
            let (status, raw) = self.exchange(lp, "GET", "/api/v1/auths/", &auth, None, Some(3.0))?;
            if py::eq(&status, &json!(200)) {
                let parsed = py::loads(&raw)?;
                py::dget(&parsed, "id")
            } else {
                Ok(Value::Null)
            }
        })();
        let user_id = match lookup {
            Ok(v) => v,
            Err(e) if e.caught() => return Ok(Value::Null),
            Err(e) => return Err(e),
        };
        if !py::is_str(&user_id) {
            return Ok(Value::Null);
        }
        let base = self.projects_base()?;
        let owner = py::join(&base, &py::sha_text(&user_id)?[..24]);
        let path = py::join(&py::join(&owner, ".earendel-jobs"), &format!("{}.json", py::sha_text(&parent)?));
        let read = (|| -> R<Option<Value>> {
            if py::is_symlink(&path) || !py::is_file(&path) || py::size(&path)? > 1024 * 1024 {
                return Ok(None);
            }
            Ok(Some(py::loads_file(&py::read_bytes(&path)?)?))
        })();
        let receipt = match read {
            Ok(Some(v)) => v,
            Ok(None) => return Ok(Value::Null),
            Err(e) if e.caught() => return Ok(Value::Null),
            Err(e) => return Err(e),
        };
        let g = |k: &str| py::dget(&receipt, k).unwrap_or(Value::Null);
        if !py::is_dict(&receipt)
            || g("state") != json!("needs_clarification")
            || !py::eq(&g("chat_id"), &py::dget(body, "chat_id")?)
            || !py::is_str(&g("request"))
            || !g("runtime").as_str().is_some_and(earendel_core::developer_intent::known_runtime)
        {
            return Ok(Value::Null);
        }
        Ok(receipt)
    }

    /// `project_request(body)` with the host's route memo (a replaced global is called).
    pub fn project_request(&self, body: &Value) -> R<Value> {
        if let Some(f) = self.global("project_request") {
            return self.call_global(&f, vec![body.clone()], Map::new(), Mode::Sync);
        }
        Ok(project_request(body, &self.env.routes()?))
    }

    fn is_rea(&self, contract: &Value) -> R<bool> {
        if let Some(f) = self.global("is_rea") {
            return Ok(py::truthy(&self.call_global(&f, vec![contract.clone()], Map::new(), Mode::Sync)?));
        }
        Ok(is_rea(contract))
    }

    fn project_continuation(&self, text: &Value) -> R<bool> {
        if let Some(f) = self.global("project_continuation") {
            return Ok(py::truthy(&self.call_global(&f, vec![text.clone()], Map::new(), Mode::Sync)?));
        }
        Ok(project_continuation(text))
    }

    fn support_receipt(&self, value: &Value) -> R<Value> {
        if let Some(f) = self.global("support_receipt") {
            return self.call_global(&f, vec![value.clone()], Map::new(), Mode::Sync);
        }
        Ok(support_receipt(value))
    }

    /// `review_receipt(job)`.
    pub fn review_receipt(&self, job: &Value) -> R<Value> {
        if let Some(f) = self.global("review_receipt") {
            return self.call_global(&f, vec![job.clone()], Map::new(), Mode::Sync);
        }
        let value = self.attr_or_none(job, "review_report")?;
        Ok(review_receipt_of(&value))
    }

    /// `stop_owned(turn)`.
    pub fn stop_owned(&self, turn: &Value) -> R<bool> {
        if let Some(f) = self.global("stop_owned") {
            return Ok(py::truthy(&self.call_global(&f, vec![turn.clone()], Map::new(), Mode::Await)?));
        }
        let job = self.get(turn, "developer_job")?;
        if py::truthy(&self.get(turn, "rea_cleanup_blocked")?) {
            if job.is_null() {
                return Ok(false);
            }
            let attempt = (|| -> R<bool> {
                self.with_timeout(10.0, || self.awaited(&job, Some("close"), vec![], Map::new()))?;
                if !py::truthy(&self.attr(&job, "cleanup_ok")?) {
                    return Ok(false);
                }
                self.set(turn, "rea_cleanup_blocked", json!(false))?;
                let path = self.get(turn, "rea_record_path")?;
                if py::truthy(&path) {
                    let text = py::str_of(&path);
                    let mut value = py::loads_file(&py::read_bytes(&text)?)?;
                    if jp::plain_dict(&value).is_none() {
                        return Err(RtErr::raise(
                            "TypeError",
                            format!("'{}' object does not support item assignment", py::type_name(&value)),
                        ));
                    }
                    value["cleanup_unconfirmed"] = Value::Bool(false);
                    self.private_write(&py::path_value(&text), &value)?;
                }
                let lp = self.get(turn, "rea_loop")?;
                if lp.is_null() {
                    return Ok(false);
                }
                self.set(turn, "task", self.env.current_task())?;
                self.finish_lifecycle(&lp, turn, true)?;
                let message_id = self.item(turn, "message_id")?;
                if self.env.same(&self.active_get(&lp, &message_id)?, turn) {
                    self.active_pop(&lp, &message_id)?;
                }
                Ok(py::truthy(&self.get(turn, "stop_ok")?))
            })();
            return match attempt {
                Ok(done) => Ok(done),
                Err(e) if e.caught() => {
                    self.set(turn, "rea_cleanup_blocked", json!(true))?;
                    Ok(false)
                }
                Err(e) => Err(e),
            };
        }

        if py::truthy(&job) {
            let cancel = self.attr(&job, "cancel")?;
            self.event_set(&cancel)?;
        }
        let mut task = self.get(turn, "task")?;
        let current = self.env.current_task();
        if py::truthy(&task)
            && !py::truthy(&self.get(turn, "developer_cleanup")?)
            && !py::truthy(&self.sync(&task, Some("done"), vec![])?)
            && !py::truthy(&self.sync(&task, Some("cancelling"), vec![])?)
            && !self.env.same(&task, &current)
        {
            self.sync(&task, Some("cancel"), vec![])?;
        }
        // The stopped job's final facts run before it ends (`run_owned`): the Stop waits for them too.
        let deadline = monotonic() + 10.0 + STOP_FACTS_S;
        while py::truthy(&task) && !self.env.same(&task, &current) {
            match self.env.wait_task(&task, (deadline - monotonic()).max(0.001)) {
                Ok(()) => {}
                Err(RtErr::Cancelled) | Err(RtErr::Expired(_)) => {
                    if !py::truthy(&self.sync(&task, Some("cancelled"), vec![])?) {
                        return Err(RtErr::Cancelled);
                    }
                }
                Err(e) if e.caught() => return Ok(false),
                Err(e) => return Err(e),
            }
            let following = self.get(turn, "task")?;
            if self.env.same(&following, &task) {
                break;
            }
            task = following;
        }
        if !py::truthy(&self.get(turn, "stop_ok")?) {
            return Ok(false);
        }
        let event = self.get(turn, "stopped_event")?;
        Ok(py::truthy(&self.sync(&event, Some("is_set"), vec![])?))
    }

    /// `private_write(path, value)`.
    pub fn private_write(&self, path: &Value, value: &Value) -> R<()> {
        if let Some(f) = self.global("private_write") {
            return self.call_global(&f, vec![path.clone(), value.clone()], Map::new(), Mode::Sync).map(|_| ());
        }
        private_write(path, value)
    }

    /// `record_failure(path, value)`: a full disk must not suppress the terminal UI declaration.
    pub fn record_failure(&self, path: &Value, value: &Value) -> R<bool> {
        if let Some(f) = self.global("record_failure") {
            return Ok(py::truthy(&self.call_global(&f, vec![path.clone(), value.clone()], Map::new(), Mode::Sync)?));
        }
        match self.private_write(path, value) {
            Ok(()) => Ok(true),
            Err(e) if e.caught() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// `desktop_copy(turn, workspace)`: copy the verified native app to the Desktop when the
    /// request asked for it.
    pub fn desktop_copy(&self, turn: &Value, workspace: &Value) -> R<Value> {
        self.desktop_copy_with(turn, workspace, &Value::Null)
    }

    /// `desktop_copy(turn, workspace, desktop)`.
    pub fn desktop_copy_with(&self, turn: &Value, workspace: &Value, desktop: &Value) -> R<Value> {
        if let Some(f) = self.global("desktop_copy") {
            let mut args = vec![turn.clone(), workspace.clone()];
            if !desktop.is_null() {
                args.push(desktop.clone());
            }
            return self.call_global(&f, args, Map::new(), Mode::Sync);
        }
        let contract = self.get(turn, "developer_contract")?;
        let contract = if py::truthy(&contract) { contract } else { json!({}) };
        if !(py::truthy(&self.get(&contract, Field::ExportDesktop.name())?)
            && py::truthy(&self.get(&contract, Field::NeedsLaunch.name())?)
            && self.get(&contract, Field::Runtime.name())? == json!("rust"))
        {
            return Ok(Value::Null);
        }
        let slug = self.get(&contract, Field::ProjectSlug.name())?;
        let name = if py::slug_ok(&slug) { slug } else { s("Progetto") };
        let desktop = if py::truthy(desktop) { desktop.clone() } else { py::path_value(&py::join(&self.env.home()?, "Desktop")) };
        // The verified ZIP remains the deliverable; never claim a Desktop copy.
        match self.sync(workspace, Some("copy_app_to"), vec![desktop, name]) {
            Ok(v) => Ok(v),
            Err(RtErr::Exc(_)) => Ok(Value::Null),
            Err(e) => Err(e),
        }
    }

    /// `job_receipt(turn, identity, state, **extra)`.
    pub fn job_receipt(&self, turn: &Value, identity: &Value, state: &str, extra: Vec<(&str, Value)>) -> R<Value> {
        if let Some(f) = self.global("job_receipt") {
            return self.call_global(&f, vec![turn.clone(), identity.clone(), s(state)], kw(extra), Mode::Sync);
        }
        let binding = self.get(turn, "developer_receipt")?;
        let binding = if py::truthy(&binding) { binding } else { json!({}) };
        let mut value = Map::new();
        value.insert("identity".into(), identity.clone());
        value.insert("chat_id".into(), self.item(turn, "chat_id")?);
        value.insert("state".into(), s(state));
        let live_sha = self.get(turn, "developer_last_live_sha256")?;
        if live_sha.is_string() { value.insert("last_live_sha256".into(), live_sha); }
        for key in ["workspace_slug", "user_message_id", "assistant_message_id", "user_message_sha256", "user_parent_id", "answer_model", "requested_model", "applied_model", "placeholder"] {
            if py::contains(&binding, &s(key))? {
                value.insert(key.into(), py::ditem(&binding, key)?);
            }
        }
        for (key, item) in extra {
            value.insert(key.into(), item);
        }
        let job = self.get(turn, "developer_job")?;
        let snapshot = self.attr_or_none(&job, "progress_snapshot")?;
        let progress = if py::is_ref(&snapshot) && self.env.callable(&snapshot)? {
            clean_progress(&self.sync(&snapshot, None, vec![])?)
        } else {
            json!({})
        };
        if progress.as_object().is_some_and(|fields| !fields.is_empty()) {
            value.insert("progress".into(), progress);
        }
        let mut support = self.support_receipt(&self.attr_or_none(&job, "support")?)?;
        if !py::truthy(&support) {
            support = self.support_receipt(&self.get(turn, "developer_host_support")?)?;
        }
        if py::truthy(&support) {
            value.insert("host_support".into(), support);
        }
        let review = self.review_receipt(&job)?;
        if py::truthy(&review) {
            value.insert("model_review".into(), review);
        }
        let mut migration = self.attr_or_none(&job, "migration_result")?;
        if !py::truthy(&migration) {
            migration = self.get(turn, "developer_migration_result")?;
        }
        if py::truthy(&migration) {
            value.insert("sqlite_migration".into(), migration);
        }
        Ok(Value::Object(value))
    }

    /// `migration_notice(turn)`.
    pub fn migration_notice(&self, turn: &Value) -> R<String> {
        if let Some(f) = self.global("migration_notice") {
            let v = self.call_global(&f, vec![turn.clone()], Map::new(), Mode::Sync)?;
            return self.str(&v);
        }
        let job = self.get(turn, "developer_job")?;
        let mut migration = self.attr_or_none(&job, "migration_result")?;
        if !py::truthy(&migration) {
            migration = self.get(turn, "developer_migration_result")?;
        }
        if !py::truthy(&migration) {
            return Ok(String::new());
        }
        let current = self.item_any(&migration, "current")?;
        let version = self.str(&self.item_any(&current, "user_version")?)?;
        if self.get(&migration, "publication_pending")? == json!(true) {
            return Ok(trf!(
                " È stata osservata la copia SQLite alla versione {}, ma la persistenza non è confermata. \
                 L’originale e la versione precedente sono conservati; verifica Stato dati in Progetti locali prima di riprovare.",
                version
            ));
        }
        Ok(trf!(
            " La copia SQLite è già aggiornata alla versione {}; \
             l’originale e la versione precedente sono conservati. Usa Stato dati o Ripristina versione precedente in Progetti locali.",
            version
        ))
    }

    /// `ancestor_project(records, chat_id, messages, user)`: read only host receipts addressed by
    /// the authenticated saved ancestor chain.
    pub fn ancestor_project(&self, records: &Value, chat_id: &Value, messages: &Value, user: &Value) -> R<Value> {
        if let Some(f) = self.global("ancestor_project") {
            return self.call_global(&f, vec![records.clone(), chat_id.clone(), messages.clone(), user.clone()], Map::new(), Mode::Sync);
        }
        let routes = self.env.routes()?;
        ancestor_project(records, chat_id, messages, user, &routes, &|v| self.support_receipt(v))
    }

    /// `active_context(loop, body, headers)`: resolve only ancestors of the native current user
    /// turn, not other chats. `None` keeps the body as it is (the very object).
    pub fn active_context(&self, lp: &Value, body: &Value, headers: &Value) -> R<Option<Value>> {
        // A preflight-approved project receives the current brief. Its authorized workspace
        // supplies continuation context during admission, after the folder has been checked.
        if headers.get("x-earendel-project-grant").is_some() {
            let mut out = body.clone();
            let current = body["messages"].as_array().and_then(|rows| rows.iter().rev().find(|row| row["role"] == "user"));
            out["messages"] = json!([current.unwrap_or(&body["user_message"])]);
            out["earendel_cloud_turn_had_inputs"] = json!(crate::cloud_projects::turn::has_inputs(&out));
            out["messages"] = json!([body["user_message"].clone()]);
            return Ok(Some(out));
        }
        if let Some(f) = self.global("active_context") {
            let value = self.call_global(&f, vec![lp.clone(), body.clone(), headers.clone()], Map::new(), Mode::Await)?;
            return Ok(Some(value));
        }
        let direct = py::dget(body, "user_message")?;
        let chat_id = py::dget(body, "chat_id")?;
        if !py::is_dict(&direct) || !py::truthy(&chat_id) || !py::truthy(&py::dget(&direct, "parentId")?) {
            return Ok(None);
        }
        let content = py::dget(&direct, "content")?;
        let text = json!(if py::truthy(&content) { self.str(&content)? } else { String::new() });
        // A message the router sent to a project may correct an earlier one in any words ("I
        // conti tornano, ma…"); its saved branch decides whether it continues (0.2.15 native round).
        let routed = di::route_of(body, None, &self.env.routes()?);
        let develops = routed.as_ref().is_some_and(|r| py::truthy(&r.value) && py::dget(&r.value, "route").is_ok_and(|v| v == json!("develop")));
        if !self.project_continuation(&text)? && !develops {
            return Ok(None);
        }
        let path = format!("/api/v1/chats/{}", py::quote(&chat_id)?);
        let mut lookup_headers = headers.clone();
        if let Some(fields) = lookup_headers.as_object_mut() {
            fields.remove("x-earendel-expected-cloud-model");
        }
        let (status, raw) = self.exchange(lp, "GET", &path, &lookup_headers, None, Some(3.0))?;
        if !py::eq(&status, &json!(200)) {
            return Err(RtErr::value("developer_parent_unavailable"));
        }
        let saved = match py::loads(&raw).and_then(|parsed| self.sync(lp, Some("messages_of"), vec![parsed])) {
            Ok(v) => v,
            Err(e) if e.is("ValueError") || e.is("TypeError") => return Err(RtErr::value("developer_parent_unavailable")),
            Err(e) => return Err(e),
        };
        let mut branch = Vec::new();
        let mut seen: Vec<Value> = Vec::new();
        let mut parent = py::ditem(&direct, "parentId")?;
        while py::truthy(&parent) && {
            py::hashable(&parent)?;
            !seen.iter().any(|x| py::eq(x, &parent))
        } {
            seen.push(parent.clone());
            let message = py::dget_any(&saved, &parent)?;
            if !py::is_dict(&message) {
                return Err(RtErr::value("developer_parent_unavailable"));
            }
            let mut row = Map::new();
            for key in ["id", "role", "content", "parentId"] {
                row.insert(key.into(), py::dget(&message, key)?);
            }
            branch.push(Value::Object(row));
            parent = py::dget(&message, "parentId")?;
        }
        branch.reverse();
        branch.push(direct);
        let mut out = jp::plain_dict(body).cloned().unwrap_or_default();
        out.insert("messages".into(), Value::Array(branch));
        Ok(Some(Value::Object(out)))
    }

    /// `post_live(loop, turn, content)`.
    pub fn post_live(&self, lp: &Value, turn: &Value, content: &Value) -> R<()> {
        if let Some(f) = self.global("post_live") {
            return self.call_global(&f, vec![lp.clone(), turn.clone(), content.clone()], Map::new(), Mode::Await).map(|_| ());
        }
        let route = format!(
            "/api/v1/chats/{}/messages/{}/event",
            py::quote(&self.item(turn, "chat_id")?)?,
            py::quote(&self.item(turn, "message_id")?)?
        );
        let headers = self.headers_with(&self.item(turn, "auth")?, &[("content-type", "application/json")])?;
        let note = self.get(turn, "developer_routing_note")?;
        let annotated;
        let content = match (note.as_str(), content.as_str()) {
            (Some(note), Some(text)) => { annotated = json!(format!("{text}\n\n{note}")); &annotated }
            _ => content,
        };
        // Stop can flag this exact progress text as done before our closing notice arrives.
        self.set(turn, "developer_last_live_sha256", py::sha_text(content)?.into())?;
        let body = py::dumps(&json!({"type": "chat:completion", "data": {"content": content, "done": false}}), &Dumps::default())?;
        self.exchange(lp, "POST", &route, &headers, Some(py::encode(&json!(body))?), Some(3.0))?;
        // The chat's title, told again once the page has taken its chat id from the job's response
        // (admission's own event reaches a new chat's page before it knows the chat).
        const TITLE_AGAIN_AFTER_S: f64 = 2.0;
        let pending = self.get(turn, "chat_title_pending")?;
        if let Some(title) = pending.as_str().filter(|t| !t.is_empty()) {
            let at = self.get(turn, "chat_title_at")?.as_f64().unwrap_or(0.0);
            if monotonic() - at >= TITLE_AGAIN_AFTER_S {
                let event = py::dumps(&json!({"type": "chat:title", "data": title}), &Dumps::default())?;
                self.set(turn, "chat_title_pending", Value::Null)?;
                if let Err(e) = self.exchange(lp, "POST", &route, &headers, Some(py::encode(&json!(event))?), Some(3.0)) {
                    eprintln!("earendel: chat title event not sent: {e:?}");
                }
            }
        }
        Ok(())
    }

    /// `event(loop, turn, text)`.
    pub fn event(&self, lp: &Value, turn: &Value, text: &Value) -> R<()> {
        if let Some(f) = self.global("event") {
            return self.call_global(&f, vec![lp.clone(), turn.clone(), text.clone()], Map::new(), Mode::Await).map(|_| ());
        }
        if py::truthy(&self.get(turn, "cancelled")?) {
            return Ok(());
        }
        self.set(turn, "phase", s("strumento"))?;
        self.set(turn, "notice", text.clone())?;
        if let Some(trace) = self.trace(turn)? {
            self.emit(&trace, "phase", vec![("phase", s("tool")), ("operation", s("developer"))])?;
        }
        let live = self.get(turn, "developer_live")?;
        let content = if live.is_null() { text.clone() } else { self.sync(&live, Some("render"), vec![])? };
        self.post_live(lp, turn, &content)
    }

    /// `upload(loop, turn, result)`: upload bytes through existing authenticated storage, then
    /// retrieve proof.
    pub fn upload(&self, lp: &Value, turn: &Value, result: &Value) -> R<Value> {
        if let Some(f) = self.global("upload") {
            return self.call_global(&f, vec![lp.clone(), turn.clone(), result.clone()], Map::new(), Mode::Await);
        }
        let name = self.item(result, "name")?;
        let payload = self.item(result, "payload")?;
        let Some(data) = py::bytes_like(&payload) else {
            return Err(RtErr::raise("TypeError", format!("can't concat {} to bytes", py::type_name(&payload))));
        };
        let name = self.str(&name)?;
        let declared = self.get(result, "declared_output")?;
        let mime = if py::truthy(&declared) { answer::document_type(&name) } else { "application/zip" };
        let card = self.upload_bytes(lp, turn, &name, mime, &data)?;
        self.set(turn, "developer_upload_id", card["id"].clone())?;
        Ok(card)
    }

    /// The pictures, videos and sounds the job's run made in `root` since `since`, each stored in the
    /// chat and read back: the entries for the answer's `files` ([`media_entries`]). A file whose upload
    /// fails is left out; the others and the archive still go.
    /// Also the facts of each file handed over ([`media_fact`]), for «Files created».
    /// Each goes only when the `request` asked for a file of its kind ([`hands_over`]).
    pub fn hand_over_media(&self, lp: &Value, turn: &Value, root: &std::path::Path, since: std::time::SystemTime, request: &str, project_archive: Option<&str>) -> R<(Vec<Value>, Vec<String>)> {
        let mut made = Vec::new();
        let mut facts = Vec::new();
        let mut produced = produced_media(root, since);
        produced.retain(|(relative, _, _)| Some(relative.as_str()) != project_archive);
        // Prefer requested filenames over same-format intermediate clips, even when intermediates
        // sort before the final file and would otherwise consume every attachment slot.
        let preferred = earendel_media::preferred_outputs(request, produced.iter().map(|(relative, _, kind)| (relative.as_str(), *kind)));
        let mut allowed_kinds = std::collections::BTreeMap::new();
        let wanted = produced.iter().filter(|(relative, _, kind)| {
            let allowed = allowed_kinds.entry(*kind).or_insert_with(|| hands_over(kind, request));
            *allowed && preferred.contains(relative.as_str())
        });
        for (relative, path, kind) in wanted.take(MEDIA_FILES) {
            let Ok(data) = std::fs::read(&path) else { continue };
            let name = relative.rsplit('/').next().unwrap_or(&relative).to_string();
            let remaining = self.publication_remaining(turn)?;
            if let Ok(card) = self.with_timeout(remaining, || self.upload_bytes(lp, turn, &name, kind, &data)) {
                made.extend(media_entries(&card));
                facts.push(media_fact(&name, kind, &data));
            }
        }
        Ok((made, facts))
    }

    /// The project files at `paths` (relative to `root`), each stored in the chat and read back: their
    /// cards for the answer's `files` and their facts ([`answer::document_fact`]). A file missing, too
    /// large or whose upload fails is left out.
    pub fn hand_over_named(&self, lp: &Value, turn: &Value, root: &std::path::Path, paths: &[String]) -> R<(Vec<Value>, Vec<String>)> {
        let mut made = Vec::new();
        let mut facts = Vec::new();
        for relative in paths {
            let Some(data) = crate::task_loop::artifacts::project_attachment(root, relative, MEDIA_BYTES) else { continue };
            let name = relative.rsplit('/').next().unwrap_or(relative).to_string();
            let remaining = self.publication_remaining(turn)?;
            if let Ok(card) = self.with_timeout(remaining, || self.upload_bytes(lp, turn, &name, answer::document_type(&name), &data)) {
                made.extend(media_entries(&card));
                facts.push(answer::document_fact(&name, &data));
            }
        }
        Ok((made, facts))
    }

    /// One file stored in the chat, read back and compared: its card (`{"type": "file", …}`).
    pub fn upload_bytes(&self, lp: &Value, turn: &Value, name: &str, content_type: &str, data: &[u8]) -> R<Value> {
        let boundary = format!("earendel-{}", uuid4_hex());
        let name = s(name);
        let mut raw = py::encode(&json!(format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: {content_type}\r\n\r\n",
            self.str(&name)?
        )))?;
        raw.extend_from_slice(data);
        raw.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let headers = self.headers_with(&self.item(turn, "auth")?, &[("content-type", &format!("multipart/form-data; boundary={boundary}"))])?;
        let (status, value) = self.exchange(lp, "POST", "/api/v1/files/?process=false", &headers, Some(raw), Some(20.0))?;
        if !py::eq(&status, &json!(200)) {
            return Err(RtErr::value("artifact_storage_failed"));
        }
        let stored = py::loads(&value)?;
        let identity = py::dget(&stored, "id")?;
        if !py::is_str(&identity) || !py::truthy(&identity) {
            return Err(RtErr::value("artifact_storage_failed"));
        }
        let route = format!("/api/v1/files/{}/content", py::quote(&identity)?);
        let (status, actual) = self.exchange(lp, "GET", &route, &self.item(turn, "auth")?, None, Some(20.0))?;
        let same = py::bytes_like(&actual).is_some_and(|a| a == *data);
        if !py::eq(&status, &json!(200)) || !same {
            return Err(RtErr::value("artifact_verification_failed"));
        }
        let size = py::bytes_like(&actual).map(|a| a.len()).unwrap_or(0);
        Ok(json!({"type": "file", "id": identity, "name": name, "size": size, "content_type": content_type}))
    }

    /// `publication_remaining(turn)`: publication uses the original turn ceiling, never a fresh
    /// time budget.
    pub fn publication_remaining(&self, turn: &Value) -> R<f64> {
        if let Some(f) = self.global("publication_remaining") {
            return py::number(&self.call_global(&f, vec![turn.clone()], Map::new(), Mode::Sync)?);
        }
        let deadline = self.item(turn, "deadline")?;
        let remaining = py::number(&deadline)? - monotonic();
        if remaining <= 0.0 {
            return Err(RtErr::timeout("developer_deadline"));
        }
        Ok(remaining)
    }

    /// `project_folder(workspace)`: the delivered project's own folder (the workspace root: account
    /// folder, then project folder) as typed in the Terminal, or None when it has no folder.
    pub fn project_folder(&self, workspace: &Value) -> R<Option<String>> {
        let root = self.attr_or_none(workspace, "root")?;
        if !py::truthy(&root) {
            return Ok(None);
        }
        Ok(Some(shell_path(&self.str(&root)?, &std::env::var("HOME").unwrap_or_default())))
    }

    /// [`delivery_parts`] on the turn's contract (a live dict or its JSON).
    /// `cargo_run`: the job built a Cargo package with cargo at the open level.
    pub fn delivery_parts(&self, contract: &Value, desktop_name: Option<&str>, example: &Value, project_dir: Option<&str>, cargo_run: bool, open: bool) -> R<(String, Vec<String>)> {
        let mut plain = Map::new();
        for field in [Field::Runtime, Field::NeedsLaunch, Field::Role, Field::WindowApp, Field::Request] {
            let key = field.name();
            plain.insert(key.into(), self.get(contract, key)?);
        }
        plain.insert("cargo_run".into(), json!(cargo_run));
        plain.insert(Field::OpenTerminal.name().into(), json!(open));
        delivery_parts(&Value::Object(plain), desktop_name, example, project_dir)
    }

    /// `live_line(turn, now)`: the turn's status line (`reasoning.status_line`), in the answer itself:
    /// what the floating box over the sidebar used to show (S4, 2026-10-28: the founder could not
    /// reduce or hide it).
    pub fn live_line(&self, turn: &Value, now: f64) -> R<String> {
        if let Some(f) = self.global("live_line") {
            let v = self.call_global(&f, vec![turn.clone(), pycompat::json::float(now)], Map::new(), Mode::Sync)?;
            return self.str(&v);
        }
        let job = self.get(turn, "developer_job")?;
        let snapshot = self.attr_or_none(&job, "progress_snapshot")?;
        let progress = if py::is_ref(&snapshot) && self.env.callable(&snapshot)? {
            let mut kwargs = Map::new();
            kwargs.insert("now".into(), pycompat::json::float(now));
            clean_progress(&self.sync_kw(&snapshot, None, vec![], kwargs)?)
        } else {
            json!({})
        };
        let mut values = Map::new();
        for key in ["started_at", "phase", "notice", "file_contract", "limit_s", "kind", "outcome", "route", "route_source", "english"] {
            let value = self.get(turn, key)?;
            // progress_of reads only whether a file contract exists, never its content.
            values.insert(key.into(), if key == "file_contract" { json!(py::truthy(&value)) } else { value });
        }
        let mut live = crate::task_loop::handle::progress_of(&Value::Object(values), now, Some(progress));
        // The tool call running now: the line says what runs and for how long.
        let tool = self.attr_or_none(&job, "tool_in_flight")?;
        if tool.is_object() {
            live["tool"] = tool;
        }
        Ok(crate::task_loop::handle::status_line(&live))
    }

    /// `with_steps(turn, text)`: a job's answer whose text is all result (a question it asked, why it
    /// stopped): [`Rt::with_details`] with no facts and no details of its own.
    pub fn with_steps(&self, turn: &Value, text: &str) -> R<String> {
        if let Some(f) = self.global("with_steps") {
            let v = self.call_global(&f, vec![turn.clone(), s(text)], Map::new(), Mode::Sync)?;
            return self.str(&v);
        }
        self.with_details(turn, &[text.to_string()], &[], &[])
    }

    /// A finished job's answer ([`answer::compose`]): the result, the facts to know, then one closed line
    /// «What Arc did · N steps · time» holding the host's `details`, the job's story (plan, reasoning,
    /// steps) and the card of the files it changed.
    pub fn with_details(&self, turn: &Value, result: &[String], facts: &[String], details: &[String]) -> R<String> {
        let live = self.get(turn, "developer_live")?;
        let part = |method: &str| -> R<String> { if live.is_null() { Ok(String::new()) } else { self.str(&self.sync(&live, Some(method), vec![])?) } };
        let (blocks, diffs, undo) = (part("answer_blocks")?, part("files_block")?, part("undo_card")?);
        // The line's time runs from the request to this delivery (the turn's `started_at`, monotonic).
        let started = self.get(turn, "started_at")?.as_f64();
        let title = if live.is_null() {
            answer::job_line(0, started.map(|s| monotonic() - s))
        } else {
            self.str(&self.sync(&live, Some("job_line"), started.map(pycompat::json::float).into_iter().collect())?)?
        };
        // «Review or undo» stays in sight for a change to a project that was there before: in the app the
        // closed line's contents are only read by the panel, where a link is text (founder, 2026-11-30).
        let contract = self.get(turn, "developer_contract")?;
        let change = py::is_dict(&contract) && py::dget(&contract, Field::Continues.name())? == json!(true);
        let (diffs, undo) = if change { (diffs, undo) } else { ([diffs, undo].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n"), String::new()) };
        Ok(answer::message(result, facts, details, &title, &blocks, &diffs, &undo))
    }

    /// A project job's closing message after Stop or an error, in the answer's shape ([`answer::message`]):
    /// how and why it ended, what is in the project folder and what the person can do next first
    /// ([`closing_in_sight`]), then the rest of the host's `detail` inside the one closed line «What Arc
    /// did» with the job's steps. A turn with no project keeps `detail` as its result.
    fn project_closing_text(&self, turn: &Value, detail: &str) -> R<String> {
        let root = self.get(turn, "developer_project_root")?;
        let Some(root) = root.as_str() else { return self.with_steps(turn, detail) };
        let state = if py::truthy(&self.get(turn, "cancelled")?) { "cancelled" } else { "failed" };
        let reason = self.get(turn, "developer_failure_reason")?;
        let opening = crate::task_loop::recall::project_ending(state, reason.as_str().unwrap_or("")).unwrap();
        let files = crate::task_loop::recall::project_entries(std::path::Path::new(root));
        let (why, next, rest) = closing_in_sight(detail);
        let mut result = vec![why.map_or_else(|| opening.to_string(), |why| format!("{opening} {why}")), files];
        result.extend(next);
        self.with_details(turn, &result, &[], &[rest])
    }

    /// `terminal_message(loop, turn, text)`. Cleanup/error reporting needs a short independent
    /// allowance after expiry. It must not turn the failed publication into another unbounded task.
    pub fn terminal_message(&self, lp: &Value, turn: &Value, text: &Value) -> R<Value> {
        if let Some(f) = self.global("terminal_message") {
            return self.call_global(&f, vec![lp.clone(), turn.clone(), text.clone()], Map::new(), Mode::Await);
        }
        let detail = self.str(text)?;
        let attempt = self.with_timeout(3.0, || {
            let text = s(&self.project_closing_text(turn, &detail)?);
            let args = vec![self.item(turn, "chat_id")?, self.item(turn, "message_id")?, self.item(turn, "auth")?, text];
            let ack = self.declare(lp, args, vec![("files", json!([])), ("guard", turn.clone()), ("terminal", json!(true)), ("file_event", json!(true))])?;
            self.set(turn, "developer_terminal_ack", json!(py::truthy(&ack)))
        });
        match attempt {
            Ok(()) => {}
            Err(e) if e.caught() => self.set(turn, "developer_terminal_ack", json!(false))?,
            Err(e) => return Err(e),
        }
        self.item(turn, "developer_terminal_ack")
    }

    fn incomplete_text(&self, text: &str) -> R<String> {
        if let Some(f) = self.global("incomplete_text") {
            let v = self.call_global(&f, vec![s(text)], Map::new(), Mode::Sync)?;
            return self.str(&v);
        }
        Ok(incomplete_text(text))
    }

    fn source_finalization_seconds(&self) -> R<Value> {
        let g = self.env.global("SOURCE_FINALIZATION_SECONDS");
        Ok(if g.native { json!(SOURCE_FINALIZATION_SECONDS) } else { g.value })
    }

    /// `publish_incomplete_sources(loop, turn, workspace, record, identity, reason, text)`:
    /// bounded file finalization after a failed job; never another model budget.
    ///
    /// Cancellation remains active until ordinary owned-upload cleanup. A retained source
    /// snapshot is an export, not a successful build or behavioral result.
    #[allow(clippy::too_many_arguments)]
    pub fn publish_incomplete_sources(&self, lp: &Value, turn: &Value, workspace: &Value, record: &Value, identity: &Value, reason: &str, text: &str) -> R<bool> {
        if let Some(f) = self.global("publish_incomplete_sources") {
            let args = vec![lp.clone(), turn.clone(), workspace.clone(), record.clone(), identity.clone(), s(reason), s(text)];
            return Ok(py::truthy(&self.call_global(&f, args, Map::new(), Mode::Await)?));
        }
        let exporter = self.attr_or_none(workspace, "export_source_zip")?;
        if !py::is_ref(&exporter) || !self.env.callable(&exporter)? {
            return Ok(false);
        }
        let seconds = self.source_finalization_seconds()?;
        let limit = py::number(&seconds)?;
        let finalization_deadline = monotonic() + limit;
        let remaining = || -> R<()> {
            if monotonic() >= finalization_deadline {
                return Err(RtErr::timeout("source_finalization_timeout"));
            }
            Ok(())
        };
        let cancelled = || -> R<()> {
            if py::truthy(&self.get(turn, "cancelled")?) {
                return Err(RtErr::Cancelled);
            }
            Ok(())
        };
        let attempt = self.with_timeout(limit, || -> R<bool> {
            cancelled()?;
            let snapshot = self.in_thread(&exporter, None, vec![s(reason)])?;
            remaining()?;
            let payload = if py::is_dict(&snapshot) { py::dget(&snapshot, "payload")? } else { Value::Null };
            let invalid = || RtErr::value("invalid_source_export");
            let Some(data) = py::bytes_strict(&payload) else { return Err(invalid()) };
            let rows = py::dget(&snapshot, "sources")?;
            let Value::Array(rows) = rows else { return Err(invalid()) };
            if data.is_empty() || rows.is_empty() || !py::eq(&json!(pycompat::text::sha256_hex(&data)), &py::dget(&snapshot, "sha256")?) {
                return Err(invalid());
            }
            let mut sources = Vec::new();
            for row in &rows {
                let bytes = if py::is_dict(row) { py::dget(row, "bytes")? } else { Value::Null };
                if !py::is_dict(row)
                    || !py::is_str(&py::dget(row, "path")?)
                    || !py::is_int(&bytes)
                    || pyobj::int_i128(&bytes).is_some_and(|n| n < 0)
                    || !py::hex64(&py::dget(row, "sha256")?)
                {
                    return Err(invalid());
                }
                let mut kept = Map::new();
                for key in ["path", "bytes", "sha256"] {
                    kept.insert(key.into(), py::ditem(row, key)?);
                }
                sources.push(Value::Object(kept));
            }
            cancelled()?;
            let mut named = jp::plain_dict(&snapshot).cloned().unwrap_or_default();
            // The full package under the delivery's own name (coordinator, 2026-11-25: no «incompleti»).
            named.insert("name".into(), s(earendel_i18n::project_archive()));
            let card = self.upload(lp, turn, &Value::Object(named))?;
            remaining()?;
            cancelled()?;
            let partial = json!({"kind": "source_snapshot", "incomplete": true, "file": card,
                                 "sha256": py::dget(&snapshot, "sha256")?, "sources": sources});
            let closing = self.project_closing_text(turn, &self.incomplete_text(text)?)?;
            let args = vec![self.item(turn, "chat_id")?, self.item(turn, "message_id")?, self.item(turn, "auth")?, s(&closing)];
            let acknowledged = self.declare(lp, args, vec![("files", json!([card])), ("guard", turn.clone()), ("file_event", json!(true))])?;
            remaining()?;
            cancelled()?;
            if !py::truthy(&acknowledged) {
                return Err(RtErr::value("source_publication_failed"));
            }
            let receipt = self.job_receipt(turn, identity, "failed", vec![("reason", s(reason)), ("partial_export", partial.clone())])?;
            self.private_write(record, &receipt)?;
            remaining()?;
            self.set(turn, "developer_terminal_ack", json!(true))?;
            self.set(turn, "developer_published", json!(true))?; // Owned file lifecycle only; state stays failed.
            self.set(turn, "developer_partial_export", partial)?;
            Ok(true)
        });
        match attempt {
            Err(e) if e.caught() => {
                let receipt = self.job_receipt(turn, identity, "failed", vec![("reason", s(reason))])?;
                self.record_failure(record, &receipt)?;
                Ok(false)
            }
            other => other,
        }
    }

    /// `_activity_identity(turn)`.
    pub fn activity_identity(&self, turn: &Value) -> R<Value> {
        if let Some(f) = self.global("_activity_identity") {
            return self.call_global(&f, vec![turn.clone()], Map::new(), Mode::Sync);
        }
        let auth = self.get(turn, "auth")?;
        let pairs = jp::plain_dict(&auth);
        let window = self.get(turn, "window_id")?;
        if !py::truthy(&self.get(turn, "chat_id")?)
            || !py::truthy(&self.get(turn, "message_id")?)
            || pairs.is_none_or(|m| m.is_empty())
            || !pairs.unwrap().values().all(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            || !py::is_str(&window)
            || !window_ok(&self.item(turn, "window_id")?)
        {
            return Ok(Value::Null);
        }
        let mut items: Vec<(String, Value)> = pairs.unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.as_str().cmp(&b.1.as_str())));
        let auth_items = py::tuple(items.into_iter().map(|(k, v)| py::tuple(vec![s(&k), v])).collect());
        Ok(py::tuple(vec![self.item(turn, "chat_id")?, self.item(turn, "message_id")?, auth_items, self.item(turn, "window_id")?]))
    }

    /// `release_activity(loop, turn)`: close only this authenticated host turn's WebUI activity
    /// after cleanup.
    pub fn release_activity(&self, lp: &Value, turn: &Value) -> R<bool> {
        if let Some(f) = self.global("release_activity") {
            return Ok(py::truthy(&self.call_global(&f, vec![lp.clone(), turn.clone()], Map::new(), Mode::Await)?));
        }
        let owns = || -> R<bool> {
            let binding = self.get(turn, "developer_activity_binding")?;
            if binding.is_null() || !py::eq(&self.activity_identity(turn)?, &self.item(turn, "developer_activity_binding")?) {
                return Ok(false);
            }
            let active = self.env.attr(lp, "ACTIVE", Some(json!({})), true)?;
            let message_id = self.item(turn, "message_id")?;
            let owner = if py::is_ref(&active) { self.env.get(&active, &message_id, true)? } else { py::dget_any(&active, &message_id)? };
            if !self.env.same(&owner, turn) {
                return Ok(false);
            }
            Ok(self.env.same(&self.get(turn, "task")?, &self.env.current_task()))
        };
        let other_busy = || -> R<bool> {
            let active = self.active(lp)?;
            let chat_id = self.item(turn, "chat_id")?;
            for other in self.env.values(&active)? {
                if !self.env.same(&other, turn) && py::eq(&self.get(&other, "chat_id")?, &chat_id) && self.turn_busy(lp, &other)? {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        let attempt = self.with_timeout(3.0, || -> R<bool> {
            if !owns()? {
                return Err(RtErr::value("activity_owner_mismatch"));
            }
            if other_busy()? {
                self.set(turn, "developer_activity_state", s("deferred"))?;
                return Ok(true);
            }
            // This is the existing authenticated per-chat task API, not global task discovery.
            // Synthetic host IDs are never upstream task IDs.
            let path = format!("/api/tasks/chat/{}", py::quote(&self.item(turn, "chat_id")?)?);
            let (status, raw) = self.exchange(lp, "GET", &path, &self.item(turn, "auth")?, None, Some(3.0))?;
            let tasks = if py::eq(&status, &json!(200)) { py::loads(&raw)? } else { Value::Null };
            let ids = if py::is_dict(&tasks) { py::dget(&tasks, "task_ids")? } else { Value::Null };
            let Value::Array(ids) = ids else { return Err(RtErr::value("activity_task_query_failed")) };
            if !ids.iter().all(|v| v.as_str().is_some_and(|s| !s.is_empty())) {
                return Err(RtErr::value("activity_task_query_failed"));
            }
            if !owns()? {
                return Err(RtErr::value("activity_owner_mismatch"));
            }
            if !ids.is_empty() || other_busy()? {
                self.set(turn, "developer_activity_state", s("deferred"))?;
                return Ok(true);
            }
            let path = format!(
                "/api/v1/chats/{}/messages/{}/event",
                py::quote(&self.item(turn, "chat_id")?)?,
                py::quote(&self.item(turn, "message_id")?)?
            );
            let headers = self.headers_with(&self.item(turn, "auth")?, &[("content-type", "application/json")])?;
            let body = Dumps::default().dumps(&json!({"type": "chat:active", "data": {"active": false}}));
            let (status, raw) = self.exchange(lp, "POST", &path, &headers, Some(body.into_bytes()), Some(3.0))?;
            let acknowledged = py::bytes_like(&raw).is_some_and(|b| bytes_strip(&b) == b"true");
            if !py::eq(&status, &json!(200)) || !acknowledged {
                return Err(RtErr::value("activity_event_unacknowledged"));
            }
            if !owns()? {
                return Err(RtErr::value("activity_owner_mismatch"));
            }
            self.set(turn, "developer_activity_state", s("released"))?;
            Ok(true)
        });
        match attempt {
            Err(e) if e.caught() => {
                self.set(turn, "developer_activity_state", s("failed"))?;
                self.set(turn, "developer_activity_error", s("developer_ui_release_failed"))?;
                Ok(false)
            }
            other => other,
        }
    }

    /// `finish_lifecycle(loop, turn, clean)`. Keep the owner cancellable until its cleanup
    /// starts, then protect this bounded acknowledgement from a second Stop cancelling it
    /// mid-publication.
    pub fn finish_lifecycle(&self, lp: &Value, turn: &Value, clean: bool) -> R<()> {
        self.env.release_cloud_hold(turn);
        if let Some(f) = self.global("finish_lifecycle") {
            return self.call_global(&f, vec![lp.clone(), turn.clone(), json!(clean)], Map::new(), Mode::Await).map(|_| ());
        }
        self.set(turn, "developer_cleanup", json!(true))?;
        self.set(turn, "stop_ok", json!(false))?;
        let body = (|| -> R<()> {
            let released = if py::truthy(&self.get(turn, "rea_cleanup_blocked")?) && !clean {
                false
            } else if py::truthy(&self.get(turn, "developer_activity_required")?) || py::truthy(&self.get(turn, "cancelled")?) {
                self.release_activity(lp, turn)?
            } else {
                // Rejected admission and ordinary-chat fallback never advertised a host task.
                // Releasing their local claim must not clear WebUI work.
                self.set(turn, "developer_activity_state", s("not_started"))?;
                true
            };
            let ack = if py::is_ref(turn) { self.env.call(turn, Some("get"), vec![s("developer_terminal_ack"), json!(true)], Map::new(), Mode::Sync, None)? } else { json!(true) };
            self.set(turn, "stop_ok", json!(clean && released && py::truthy(&ack)))
        })();
        let cleanup = (|| -> R<()> {
            self.set(turn, "developer_lifecycle_finished", json!(true))?;
            if !py::truthy(&self.item(turn, "stop_ok")?) {
                self.set(turn, "developer_activity_error", s("developer_ui_release_failed"))?;
                self.set(turn, "notice", s(tr(CANCELLED_HOLD)))?;
                if let Some(trace) = self.trace(turn)? {
                    self.emit(&trace, "stop", vec![("stop_acknowledged", json!(false))])?;
                }
            }
            self.event_set(&self.item(turn, "stopped_event")?)?;
            self.remember(lp, turn)
        })();
        finally(body, cleanup)
    }

    /// `finish_owned(loop, turn, record, identity, chat_id, message_id, done)`: a cancelled
    /// coroutine may never enter run_owned's try/finally.
    #[allow(clippy::too_many_arguments)]
    pub fn finish_owned(&self, lp: &Value, turn: &Value, record: &Value, identity: &Value, chat_id: &Value, message_id: &Value, done: &Value) -> R<()> {
        if let Some(f) = self.global("finish_owned") {
            let args = vec![lp.clone(), turn.clone(), record.clone(), identity.clone(), chat_id.clone(), message_id.clone(), done.clone()];
            return self.call_global(&f, args, Map::new(), Mode::Sync).map(|_| ());
        }
        let cancelled = py::truthy(&self.sync(done, Some("cancelled"), vec![])?);
        if cancelled && !py::truthy(&self.get(turn, "developer_started")?) {
            let receipt = self.job_receipt(turn, identity, "cancelled", vec![])?;
            self.record_failure(record, &receipt)?;
            self.update(
                turn,
                vec![
                    ("outcome", s("annullata")),
                    ("phase", s("annullata")),
                    ("notice", self.cancelled_text(lp)?),
                    ("settled", json!(true)),
                    ("developer_cleanup", json!(true)),
                    ("stop_ok", json!(false)),
                ],
            )?;
            let bound = kw(vec![("loop", lp.clone()), ("turn", turn.clone()), ("message_id", message_id.clone())]);
            let cleanup = self.env.closure("_finish_owned_cleanup", bound, true)?;
            let task = self.env.create_task(&cleanup, vec![], Map::new())?;
            return self.set(turn, "task", task);
        }
        self.settled(lp, turn, message_id)?;
        if !cancelled {
            self.sync(done, Some("exception"), vec![])?;
        }
        Ok(())
    }

    fn settled(&self, lp: &Value, turn: &Value, message_id: &Value) -> R<()> {
        self.sync(lp, Some("trace_finish"), vec![turn.clone()])?;
        if self.env.same(&self.active_get(lp, message_id)?, turn) && !py::truthy(&self.get(turn, "rea_cleanup_blocked")?) {
            self.active_pop(lp, message_id)?;
        }
        Ok(())
    }

    /// The `cleanup()` coroutine `finish_owned` starts.
    pub fn finish_owned_cleanup(&self, lp: &Value, turn: &Value, message_id: &Value) -> R<()> {
        let first = self.cancelled_text(lp).and_then(|text| self.terminal_message(lp, turn, &text).map(|_| ()));
        let inner = finally(self.finish_lifecycle(lp, turn, true), self.settled(lp, turn, message_id));
        finally(first, inner)
    }

    /// `review_model()`: Heavy reviews the tool loop when installed; otherwise the job's own model.
    ///
    /// Measured in docs/research/ear-104-developer-actor-2026-10/developer-review-v2.md: Medium
    /// reviewing its own work takes 6-22 minutes per review, Heavy 5-13 with 16/17 correct verdicts.
    pub fn review_model(&self) -> R<Value> {
        if let Some(f) = self.global("review_model") {
            return self.call_global(&f, vec![], Map::new(), Mode::Sync);
        }
        let attempt = (|| -> R<Value> {
            let model = self.env.heavy_model()?;
            let inventory = self.env.heavy_inventory()?;
            Ok(if py::contains(&inventory, &model)? { model } else { Value::Null })
        })();
        match attempt {
            Ok(v) => Ok(v),
            Err(RtErr::Exc(_)) => Ok(Value::Null),
            Err(e) => Err(e),
        }
    }

    /// `developer_job_class(contract)` as a choice: the tool loop with reviewer v2 (default,
    /// M1.3) unless the app selects the previous engine.
    ///
    /// The tool loop inherits every host check, packaging and receipt of DeveloperJob and replaces
    /// the actor and the static review (v2). Migrations and read-only verification keep the plan
    /// engine while the project fits its one message; past it the job is built on the tool loop
    /// (`construct_job`, `developer_jobs::plan_frame_fits`), which supports both.
    pub fn job_choice(&self, contract: &Value) -> R<JobChoice> {
        let engine = self.env.engine()?;
        if engine != json!("tools")
            || self.get(contract, Field::NeedsMigration.name())? == json!(true)
            || self.get(contract, Field::SourceReadonly.name())? == json!(true)
        {
            return Ok(JobChoice::Plan);
        }
        let model = self.review_model()?;
        Ok(JobChoice::ToolLoop { review_model: model })
    }

    /// `developer_job_class(contract)`: the class the host builds the job with.
    pub fn developer_job_class(&self, contract: &Value) -> R<Value> {
        if let Some(f) = self.global("developer_job_class") {
            return self.call_global(&f, vec![contract.clone()], Map::new(), Mode::Thread);
        }
        let choice = self.job_choice(contract)?;
        self.env.job_class(&choice)
    }

    /// `add_attachments(loop, turn, body, job)`: the files attached to the message that starts
    /// the project reach the job (M1.13).
    ///
    /// M1.11: data programs broke on the first line of the person's real export because the job
    /// never saw it; attachments reached only the chat's run_command sandbox. Same discovery and
    /// fetch as chat_commands; the job copies them into build/in/ with its own limits.
    pub fn add_attachments(&self, lp: &Value, turn: &Value, body: &Value, job: &Value) -> R<()> {
        if let Some(f) = self.global("add_attachments") {
            return self.call_global(&f, vec![lp.clone(), turn.clone(), body.clone(), job.clone()], Map::new(), Mode::Await).map(|_| ());
        }
        let files = crate::chat_commands::attachments(body).map_err(|r| RtErr::raise(&r.kind, r.message))?;
        // Files of the chat's project named with "@" (at_references), read again without links.
        let (referenced, missing) = crate::at_references::job_inputs(body.get(crate::at_references::KEY).unwrap_or(&Value::Null));
        if (files.is_empty() && referenced.is_empty() && missing.is_none()) || !self.has_attr(job, "add_inputs")? {
            return Ok(());
        }
        if let Some(line) = &missing {
            self.event(lp, turn, &s(line))?;
        }
        if files.is_empty() && referenced.is_empty() {
            return Ok(());
        }
        self.event(lp, turn, &s(tr("Copio nel progetto i file allegati.")))?;
        let limit = self.env.attr(job, "MAX_INPUT_FILES", Some(json!(4)), false)?;
        let Some(limit) = pyobj::int_i128(&limit) else {
            return Err(RtErr::raise("TypeError", "slice indices must be integers or None or have an __index__ method"));
        };
        // Every file reaches the job, which copies the first `limit` and names the rest as not copied;
        // a file past the count is not fetched (audit 2026-11-29: the fifth and later were dropped
        // with no word, for the model and for the person).
        let limit = limit.max(0) as usize;
        let mut inputs = Vec::new();
        let mut names = Vec::new();
        for (index, item) in files.iter().enumerate() {
            let name = py::ditem(item, "sandbox_name")?;
            let data = if index >= limit {
                Value::Null
            } else {
                match self.fetch_input(lp, turn, item) {
                    Ok(bytes) => py::bytes_value(&bytes),
                    Err(e) if e.caught() => Value::Null,
                    Err(e) => return Err(e),
                }
            };
            names.push(py::str_of(&name));
            inputs.push(py::tuple(vec![name, data]));
        }
        for (name, bytes) in referenced {
            names.push(name.clone());
            inputs.push(py::tuple(vec![json!(name), py::bytes_value(&bytes)]));
        }
        if let Some(line) = not_copied_line(&names, limit) {
            self.event(lp, turn, &s(&line))?;
        }
        let add = self.attr(job, "add_inputs")?;
        self.in_thread(&add, None, vec![Value::Array(inputs)]).map(|_| ())
    }

    /// `chat_commands.fetch_input(loop, turn, item)`.
    fn fetch_input(&self, lp: &Value, turn: &Value, item: &Value) -> R<Vec<u8>> {
        if let Some(data) = jp::plain_dict(item).and_then(|fields| fields.get("data")) {
            let Some(data) = data.as_str() else {
                return Err(RtErr::raise("AttributeError", format!("'{}' object has no attribute 'partition'", py::type_name(data))));
            };
            let (header, encoded) = data.split_once(',').unwrap_or((data, ""));
            if !header.contains(";base64") {
                return Err(RtErr::value("attachment_unreadable"));
            }
            return crate::chat_commands::b64decode_validate(encoded).map_err(|m| RtErr::new(&["Error", "ValueError", "Exception", "BaseException"], m));
        }
        let path = format!("/api/v1/files/{}/content", py::quote(&py::ditem(item, "id")?)?);
        let (status, payload) = self.exchange(lp, "GET", &path, &self.item(turn, "auth")?, None, Some(120.0))?;
        match py::bytes_like(&payload) {
            Some(bytes) if py::eq(&status, &json!(200)) => Ok(bytes),
            _ => Err(RtErr::value("attachment_unreadable")),
        }
    }
}

/// `clean_job_progress(value)` (runtime_diagnostics).
pub fn clean_progress(value: &Value) -> Value {
    use crate::resident_model::io::{val_to_value, value_to_val};
    val_to_value(&crate::runtime_diagnostics::clean_job_progress(&value_to_val(value)))
}

fn bytes_strip(b: &[u8]) -> &[u8] {
    let ws = |c: &u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);
    let start = b.iter().position(|c| !ws(c)).unwrap_or(b.len());
    let end = b.iter().rposition(|c| !ws(c)).map(|i| i + 1).unwrap_or(start);
    &b[start..end.max(start)]
}

/// `private_write(path, value)`: JSON with indent 2, written to an exclusive 0600 temporary and
/// renamed over the target (never through a link).
pub fn private_write(path: &Value, value: &Value) -> R<()> {
    let raw = py::dumps(value, &Dumps::default().ascii(false).indent(2))?;
    let path = py::path_of(path, "is_symlink")?;
    if std::path::Path::new(&path).is_symlink() {
        return Err(RtErr::value("unsafe_job_record"));
    }
    py::write_private(&path, raw.as_bytes(), &uuid4_hex())
}

/// `ancestor_project` with the route memo and the `support_receipt` the module uses.
pub fn ancestor_project(
    records: &Value,
    chat_id: &Value,
    messages: &Value,
    user: &Value,
    _routes: &di::Routes,
    support: &dyn Fn(&Value) -> R<Value>,
) -> R<Value> {
    let unavailable = || RtErr::value("developer_parent_unavailable");
    let invalid = || RtErr::value("developer_receipt_invalid");
    let mut parent = py::dget(user, "parentId")?;
    let first = py::ditem(user, "id")?;
    py::hashable(&first)?;
    let mut seen = vec![first];
    while py::truthy(&parent) {
        if !py::is_str(&parent) || seen.iter().any(|x| py::eq(x, &parent)) {
            return Err(unavailable());
        }
        seen.push(parent.clone());
        let message = py::dget_any(messages, &parent)?;
        if !py::is_dict(&message) || !py::eq(&jp::plain_dict(&message).and_then(|m| m.get("id")).cloned().unwrap_or(parent.clone()), &parent) {
            return Err(unavailable());
        }
        let role = py::dget(&message, "role")?;
        if role == json!("user") {
            // An explicit cancellation ends delegation. A question or a command in between does
            // not: the project is the one the nearest host receipt names (S4 rows 24-25,
            // 2026-10-29, where "che numero stampa adesso?" made the correction a new project).
            let content = py::dget(&message, "content")?;
            if content.as_str().is_some_and(di::ends_project) {
                return Ok(Value::Null);
            }
        }
        if role == json!("assistant") {
            let records_dir = py::path_of(records, "__truediv__")?;
            let path = py::join(&records_dir, &format!("{}.json", py::sha_text(&parent)?));
            if py::is_symlink(&path) {
                return Err(RtErr::value("unsafe_job_record"));
            }
            if py::exists(&path) {
                let receipt = match py::read_bytes(&path).and_then(|b| py::loads_file(&b)) {
                    Ok(v) => v,
                    Err(e) if e.caught() => return Err(invalid()),
                    Err(e) => return Err(e),
                };
                if !py::is_dict(&receipt) {
                    return Err(invalid());
                }
                let g = |k: &str| py::dget(&receipt, k).unwrap_or(Value::Null);
                // Old receipts without project binding cannot authorize a reopen.
                if py::truthy(&g("workspace_slug")) {
                    let message_parent = py::dget(&message, "parentId")?;
                    let previous_user = py::dget_any(messages, &message_parent)?;
                    let content = if py::is_dict(&previous_user) { py::dget(&previous_user, "content")? } else { Value::Null };
                    let bad = !py::eq(&g("chat_id"), chat_id)
                        || !py::eq(&g("assistant_message_id"), &parent)
                        || !py::is_dict(&previous_user)
                        || py::dget(&previous_user, "role")? != json!("user")
                        || !py::eq(&g("user_message_id"), &message_parent)
                        || !py::eq(&jp::plain_dict(&previous_user).and_then(|m| m.get("id")).cloned().unwrap_or(message_parent.clone()), &message_parent)
                        || !py::is_str(&content)
                        || !py::eq(&g("user_message_sha256"), &json!(py::sha_text(&py::ditem(&previous_user, "content")?)?))
                        || !py::eq(&g("user_parent_id"), &py::dget(&previous_user, "parentId")?)
                        || !py::contains(&json!(["running", "failed", "cancelled", "verified_build"]), &g("state"))?
                        || !py::is_str(&py::ditem(&receipt, "workspace_slug")?)
                        || !py::slug_ok(&py::ditem(&receipt, "workspace_slug")?);
                    if bad {
                        return Err(invalid());
                    }
                    let host_support = support(&g("host_support"))?;
                    if py::dhas(&receipt, "host_support") && host_support.is_null() {
                        return Err(invalid());
                    }
                    let mut out = Map::new();
                    for key in ["workspace_slug", "user_message_id", "assistant_message_id"] {
                        out.insert(key.into(), py::ditem(&receipt, key)?);
                    }
                    if g("state") != "verified_build" {
                        out.insert("unfinished".into(), json!({"state":g("state"), "reason":g("reason"), "request":content,
                            "request_sha256":receipt["identity"]["request_sha256"]}));
                    }
                    out.insert("host_support".into(), host_support);
                    return Ok(Value::Object(out));
                }
            }
        }
        parent = py::dget(&message, "parentId")?;
    }
    Ok(Value::Null)
}

mod owned;

/// What the person reads when a project request carries more files than a job takes (`limit`): which
/// ones are not copied, and how to send them. `None` when every file fits.
/// A .zip up to 1 MB is copied into the project like any file (the job's `max_input_bytes`).
pub fn not_copied_line(names: &[String], limit: usize) -> Option<String> {
    let past = names.get(limit..).filter(|past| !past.is_empty())?;
    Some(match past {
        [one] => trf!("Non copio nel progetto 1 file: {}. Un progetto riceve al massimo {} file per richiesta: mettili in un solo archivio .zip (fino a 1 MB) e allegalo.", one, limit),
        _ => trf!("Non copio nel progetto {} file: {}. Un progetto riceve al massimo {} file per richiesta: mettili in un solo archivio .zip (fino a 1 MB) e allegalo.",
            past.len(), past.join(", "), limit),
    })
}
