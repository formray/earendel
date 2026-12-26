//! The native [`Env`] of `developer_runtime`: the task loop's turns, tasks, events, writer and
//! trace, the admission lock, the Rust job (`earendel-job`), the Rust workspace and sessions,
//! as the host objects the runtime port calls by Python name.
//!
//! Every object the runtime holds is a reference value (`{"\0py": "object", "type", "ref"}`)
//! into one table; the same turn or task always has the same reference (`is`).
//!
//! Coroutines: each `developer_runtime` coroutine (the request's `dispatch`, `run_owned`, a live
//! view's `flush`, `finish_owned`'s cleanup) runs on its own thread with its [`Task`]. Awaited
//! calls block that thread on the loop's runtime (`Handle::block_on`), so the loop keeps
//! serving; a `cancel()` reaches the coroutine at its next await, once ([`Task::take_pending`]),
//! and interrupts the await in progress, as asyncio does. The job runs on the coroutine's thread
//! in its own current-thread runtime; its callbacks into the runtime (`notify`, the progress
//! observer, the live sink) hop to a fresh thread, because a runtime thread must not block on
//! another runtime.
//!
//! The REA lane (imported-project analyses) is native too: `rea_env` binds the Rust
//! `rea_job.run_owned` and `ReaJob` to this env, the sessions controller's project Workspace and
//! the Rust `ReaAdapter`.

use earendel_core::developer_contract::Field;
use super::recall::{declare_message, Declare};
use super::services::{DeveloperRuntime, Writer};
use super::state::{lock, turn_busy, Host, LocalFuture, Task, TraceRef, TurnRef};
use super::view::{self, Headers};
use super::{monotonic, Fail};
use crate::developer_runtime::live::LiveView;
use crate::developer_runtime::{py, Env, Exc, Global, JobChoice, Mode, Rt, RtErr, R};
use crate::developer_sessions::{self as ds, native::NativeResources};
use earendel_core::developer_context::pyobj;
use earendel_core::developer_intent as di;
use earendel_job::developer_job::{Host as JobHost, Job};
use earendel_job::jobs_host::{Callable, JobError, Scope, JR};
use earendel_job::job_runner::{configs, ChatFn, Observers, PortTransport, RunnerCancel, RustWs};
use earendel_job::pyshared::Fut;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[path = "rea_env.rs"]
mod rea_env;

/// The table id of `rea_job.run_owned`.
const REA_RUNNER: u64 = 8;
/// The references below this one are the fixed objects (loop, ACTIVE, modules); the others
/// belong to turns and are dropped once nothing can hold them ([`Busy`]).
const FIRST_ID: u64 = 10;

// ---------------------------------------------------------------------------------------------
// Objects

/// A LiveView instance: its state and the attributes the host keeps (`loop`, `turn`, `pending`).
pub struct Live {
    pub view: LiveView,
    pub lp: Value,
    pub turn: Value,
    pub pending: Mutex<Value>,
}

/// The workspace of one admission: the job's Rust workspace, its shared sandbox workspace and
/// the job's cancellation event (the workspace receives it as `cancel_event`).
pub struct NativeWs {
    pub rust: RustWs,
    pub cancel: earendel_sandbox::exec::Event,
}

/// A Rust job with the attributes the app sets on the Python object.
pub struct NativeJob {
    pub job: Job,
    pub choice: JobChoice,
    pub workspace: Arc<NativeWs>,
    pub notify: Mutex<Value>,
    pub observer: Mutex<Value>,
    pub live_sink: Mutex<Value>,
}

enum Obj {
    Loop,
    Active,
    Verification,
    Lock,
    Module(&'static str),
    Writer(Writer),
    Turn(TurnRef),
    StoppedEvent(TurnRef),
    CancelEvent(earendel_sandbox::exec::Event),
    Trace(TraceRef),
    Task(Arc<Task>),
    JobClass(JobChoice),
    Job(Arc<NativeJob>),
    Workspace(Arc<NativeWs>),
    Live(Arc<Live>),
    /// The turn's REA job (`developer_job` of an analysis).
    Rea(Arc<rea_env::NativeRea>),
    /// The imported project's Workspace of an analysis.
    ReaWorkspace(Arc<rea_env::ReaWorkspace>),
    /// `obj.method` as a value (`job.add_inputs`, `view.sink`, ...).
    Bound(u64, &'static str),
    Closure(String, Map<String, Value>),
    Dict(Mutex<Map<String, Value>>),
}

fn type_name(o: &Obj) -> &'static str {
    match o {
        Obj::Loop => "module",
        Obj::Active => "dict",
        Obj::Verification => "module",
        Obj::Lock => "Lock",
        Obj::Module(_) => "function",
        Obj::Writer(_) => "StreamWriter",
        Obj::Turn(_) => "dict",
        Obj::StoppedEvent(_) | Obj::CancelEvent(_) => "Event",
        Obj::Trace(_) => "Trace",
        Obj::Task(_) => "Task",
        Obj::JobClass(_) => "type",
        Obj::Job(_) => "Job",
        Obj::Workspace(_) => "Workspace",
        Obj::Live(_) => "LiveView",
        Obj::Rea(_) => "ReaJob",
        Obj::ReaWorkspace(_) => "Workspace",
        Obj::Bound(..) => "method",
        Obj::Closure(..) => "function",
        Obj::Dict(_) => "dict",
    }
}

#[derive(Default)]
struct Table {
    next: u64,
    objects: HashMap<u64, Arc<Obj>>,
    /// Arc pointer → reference, so one turn or task is always the same object.
    by_ptr: HashMap<usize, u64>,
    /// `task.add_done_callback(...)`: the finish_owned arguments per task reference.
    on_done: HashMap<u64, Vec<Vec<Value>>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Arc<Task>>> = const { RefCell::new(None) };
    static LOCKS: RefCell<Vec<tokio::sync::OwnedMutexGuard<()>>> = const { RefCell::new(Vec::new()) };
}

fn current() -> Option<Arc<Task>> {
    CURRENT.with(|c| c.borrow().clone())
}

fn set_current(task: Option<Arc<Task>>) {
    CURRENT.with(|c| *c.borrow_mut() = task);
}

/// What the native env shares across its coroutine threads.
pub struct Inner {
    pub host: Arc<Host>,
    pub handle: tokio::runtime::Handle,
    table: Mutex<Table>,
    pub sessions: &'static ds::ProjectSessions,
    pub resources: &'static NativeResources,
    pub config: earendel_sandbox::HostConfig,
    pub migrate: Option<PathBuf>,
    /// The loopback Ollama port the job's model calls use (`OLLAMA_URL`).
    pub port: u16,
    /// Runtime coroutines (and finish callbacks) running now; see [`Busy`].
    busy: Mutex<usize>,
}

#[derive(Clone)]
pub struct NativeEnv(pub Arc<Inner>);

/// One running user of the table's references ([`NativeEnv::busy`]); the last one to end sweeps.
pub struct Busy(NativeEnv);

impl Drop for Busy {
    fn drop(&mut self) {
        let mut count = lock(&self.0 .0.busy);
        *count -= 1;
        if *count == 0 {
            // Under the count's lock: a coroutine starting now waits before making references.
            self.0.sweep();
        }
    }
}

fn reference(kind: &str, id: u64) -> Value {
    json!({pyobj::PY: "object", "type": kind, "ref": id})
}

fn ref_id(v: &Value) -> Option<u64> {
    if py::is_ref(v) {
        v["ref"].as_u64()
    } else {
        None
    }
}

fn attribute_error(kind: &str, name: &str) -> RtErr {
    RtErr::raise("AttributeError", format!("'{kind}' object has no attribute '{name}'"))
}

/// A module error (`Fail`) as the runtime's exception.
fn rt_fail(e: Fail) -> RtErr {
    let mut kinds = vec![e.kind.to_string()];
    let mut probe = e.clone();
    for parent in ["ConnectionError", "OSError", "UnicodeError", "ValueError", "LookupError"] {
        probe.kind = e.kind;
        if e.kind != parent && probe.is(parent) {
            kinds.push(parent.to_string());
        }
    }
    kinds.extend(["Exception".to_string(), "BaseException".to_string()]);
    RtErr::Exc(Exc { kinds, message: e.msg, id: None })
}

fn rt_job(e: JobError) -> RtErr {
    if e.is_cancelled() {
        return RtErr::Cancelled;
    }
    RtErr::Exc(Exc { kinds: e.kinds(), message: e.message().to_string(), id: None })
}

fn job_rt(e: RtErr) -> JobError {
    match e {
        RtErr::Cancelled => JobError::cancelled(),
        RtErr::Expired(_) => JobError::timeout(""),
        RtErr::Exc(x) => JobError::raise(x.kinds.first().map(String::as_str).unwrap_or("Exception"), x.message),
    }
}

fn rt_sess(e: ds::SessError) -> RtErr {
    let kind = e.kind().to_string();
    let mut kinds = vec![kind.clone()];
    match kind.as_str() {
        "ProjectSessionError" | "DataError" | "WorkspaceError" | "PreviewError" | "OwnedAPIError" => kinds.push("ValueError".into()),
        k if k.ends_with("Error") && k != "ValueError" && k != "OSError" && Fail::new(super::kind_static(k), "").is("OSError") => {
            kinds.push("OSError".into())
        }
        _ => {}
    }
    kinds.extend(["Exception".to_string(), "BaseException".to_string()]);
    RtErr::Exc(Exc { kinds, message: e.message.clone(), id: None })
}

fn ws_rt(e: earendel_sandbox::workspace::Error) -> RtErr {
    rt_job(earendel_job::job_runner::ws_error(e))
}

impl NativeEnv {
    pub fn new(host: Arc<Host>, handle: tokio::runtime::Handle, sessions: &'static ds::ProjectSessions, resources: &'static NativeResources,
               config: earendel_sandbox::HostConfig, migrate: Option<PathBuf>) -> NativeEnv {
        let port = earendel_job::job_runner::Endpoint::parse(&crate::chat_agent::ollama_url()).map(|e| e.port).unwrap_or_else(|_| earendel_address::port());
        // Test isolation: never the live Ollama (port 1 refuses every connection).
        let port = if crate::resident_model::io::refuse_live_ollama(port) { 1 } else { port };
        let mut table = Table { next: FIRST_ID, ..Table::default() };
        for (id, obj) in [(1, Obj::Loop), (2, Obj::Active), (3, Obj::Verification), (4, Obj::Lock), (5, Obj::Module("DeveloperJob")),
                          (6, Obj::Module("LiveView")), (7, Obj::Module("run_owned")), (REA_RUNNER, Obj::Module("rea_run_owned"))] {
            table.objects.insert(id, Arc::new(obj));
        }
        NativeEnv(Arc::new(Inner { host, handle, table: Mutex::new(table), sessions, resources, config, migrate, port, busy: Mutex::new(0) }))
    }

    /// How many objects the table holds (tests: it must not grow with finished turns).
    pub fn object_count(&self) -> usize {
        self.table().objects.len()
    }

    /// Held while runtime code may use references: taken before a coroutine makes its first one.
    pub fn busy(&self) -> Busy {
        *lock(&self.0.busy) += 1;
        Busy(self.clone())
    }

    /// Python frees a turn's objects when nothing refers to them any more; the table holds them by
    /// `Arc`, so it drops them itself, at the one point where no reference can be held: no runtime
    /// coroutine runs (the caller holds the busy count at 0) and no turn is active. Ids are never
    /// reused, so a stale reference fails as an AttributeError instead of reaching another object.
    fn sweep(&self) {
        if !self.0.host.active_values().is_empty() {
            return;
        }
        let dropped: Vec<Arc<Obj>> = {
            let mut t = self.table();
            if !t.on_done.is_empty() {
                return;
            }
            t.by_ptr.clear();
            let ids: Vec<u64> = t.objects.keys().copied().filter(|id| *id >= FIRST_ID).collect();
            ids.iter().filter_map(|id| t.objects.remove(id)).collect()
        };
        // Outside the table lock: dropping a job or workspace may take time.
        drop(dropped);
    }

    fn table(&self) -> std::sync::MutexGuard<'_, Table> {
        lock(&self.0.table)
    }

    fn put(&self, obj: Obj) -> Value {
        let kind = type_name(&obj);
        let mut t = self.table();
        t.next += 1;
        let id = t.next;
        t.objects.insert(id, Arc::new(obj));
        reference(kind, id)
    }

    /// The reference of an object kept by `Arc` identity.
    fn keyed(&self, ptr: usize, make: impl FnOnce() -> Obj) -> Value {
        let mut t = self.table();
        if let Some(id) = t.by_ptr.get(&ptr).copied() {
            let kind = t.objects.get(&id).map(|o| type_name(o)).unwrap_or("object");
            return reference(kind, id);
        }
        let obj = make();
        let kind = type_name(&obj);
        t.next += 1;
        let id = t.next;
        t.objects.insert(id, Arc::new(obj));
        t.by_ptr.insert(ptr, id);
        reference(kind, id)
    }

    pub fn loop_ref(&self) -> Value {
        reference("module", 1)
    }
    pub fn turn_ref(&self, turn: &TurnRef) -> Value {
        let t = turn.clone();
        self.keyed(Arc::as_ptr(turn) as usize, || Obj::Turn(t))
    }
    pub fn task_ref(&self, task: &Arc<Task>) -> Value {
        let t = task.clone();
        self.keyed(Arc::as_ptr(task) as usize, || Obj::Task(t))
    }
    pub fn trace_ref(&self, trace: &TraceRef) -> Value {
        let t = trace.clone();
        self.keyed(Arc::as_ptr(trace) as usize, || Obj::Trace(t))
    }
    pub fn writer_ref(&self, writer: &Writer) -> Value {
        self.put(Obj::Writer(writer.clone()))
    }

    fn obj(&self, v: &Value) -> Option<Arc<Obj>> {
        let id = ref_id(v)?;
        self.table().objects.get(&id).cloned()
    }

    fn obj_or(&self, v: &Value, what: &str) -> R<Arc<Obj>> {
        self.obj(v).ok_or_else(|| attribute_error(&py::type_name(v), what))
    }

    fn object_field(&self, object: &Obj, key: &str, method: &str) -> R<Option<Value>> {
        match object {
            Obj::Turn(turn) => Ok(self.turn_get(turn, key)),
            Obj::Active => Ok(self.0.host.active_get(key).map(|turn| self.turn_ref(&turn))),
            Obj::Dict(dict) => Ok(lock(dict).get(key).cloned()),
            other => Err(attribute_error(type_name(other), method)),
        }
    }

    /// The job behind a turn's `developer_job` (the health payload's progress).
    pub fn job_of(&self, turn: &TurnRef) -> Option<Arc<NativeJob>> {
        match self.obj(&turn.get("developer_job"))?.as_ref() {
            Obj::Job(job) => Some(job.clone()),
            _ => None,
        }
    }

    // -- awaiting --------------------------------------------------------------------------

    /// The await point: a pending `cancel()` of this coroutine is delivered here, once.
    fn checkpoint(&self) -> R<()> {
        if current().is_some_and(|t| t.take_pending()) {
            return Err(RtErr::Cancelled);
        }
        Ok(())
    }

    /// Await `future` on the loop's runtime, interrupted by this coroutine's cancellation and by
    /// the timeout scope's remaining seconds.
    fn await_on<T, F>(&self, future: F, scope: Option<f64>) -> R<T>
    where
        F: std::future::Future<Output = R<T>>,
    {
        self.checkpoint()?;
        let task = current();
        let outcome = self.0.handle.block_on(async {
            let cancel = async {
                match &task {
                    Some(t) => t.wait_pending().await,
                    None => std::future::pending::<()>().await,
                }
            };
            let expire = async {
                match scope {
                    Some(s) if s <= 0.0 => (),
                    Some(s) => tokio::time::sleep(std::time::Duration::from_secs_f64(s.min(1e9))).await,
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                biased;
                _ = cancel => None,
                _ = expire => Some(Err(RtErr::Expired(0))),
                value = future => Some(value),
            }
        });
        match outcome {
            Some(value) => value,
            None => {
                if let Some(t) = &task {
                    t.take_pending();
                }
                Err(RtErr::Cancelled)
            }
        }
    }

    /// Await a job future (its own runtime on this thread), cancellable like [`Self::await_on`].
    fn await_job<T>(&self, future: impl std::future::Future<Output = JR<T>>, scope: Option<f64>) -> R<T> {
        self.checkpoint()?;
        let task = current();
        let outcome = earendel_job::bridge::block_on(async {
            let cancel = async {
                match &task {
                    Some(t) => t.wait_pending().await,
                    None => std::future::pending::<()>().await,
                }
            };
            let expire = async {
                match scope {
                    Some(s) if s <= 0.0 => (),
                    Some(s) => tokio::time::sleep(std::time::Duration::from_secs_f64(s.min(1e9))).await,
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::select! {
                biased;
                _ = cancel => None,
                _ = expire => Some(Err(RtErr::Expired(0))),
                value = future => Some(value.map_err(rt_job)),
            }
        });
        match outcome {
            Some(value) => value,
            None => {
                if let Some(t) = &task {
                    t.take_pending();
                }
                Err(RtErr::Cancelled)
            }
        }
    }

    // -- coroutines ------------------------------------------------------------------------

    /// `asyncio.create_task(body)`: a thread with its own task; done callbacks run after it.
    pub fn spawn(&self, task: Arc<Task>, body: impl FnOnce(&Rt) -> R<()> + Send + 'static) {
        let env = self.clone();
        let busy = self.busy();
        let _ = std::thread::Builder::new().name("earendel-runtime".into()).spawn(move || {
            let _busy = busy;
            set_current(Some(task.clone()));
            let outcome = {
                let rt = Rt::new(&env);
                body(&rt)
            };
            task.finish(matches!(outcome, Err(RtErr::Cancelled)));
            set_current(None);
            let id = ref_id(&env.task_ref(&task)).unwrap_or(0);
            let callbacks = env.table().on_done.remove(&id).unwrap_or_default();
            for args in callbacks {
                env.finish_owned(&task, args);
            }
        });
    }

    fn finish_owned(&self, task: &Arc<Task>, args: Vec<Value>) {
        let done = self.task_ref(task);
        let rt = Rt::new(self);
        let a = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        let _ = rt.finish_owned(&a(0), &a(1), &a(2), &a(3), &a(4), &a(5), &done);
    }

    // -- calls by object -----------------------------------------------------------------------

    fn call_loop(&self, method: &str, args: &[Value], kwargs: &Map<String, Value>, timeout: Option<f64>) -> R<Value> {
        let host = &self.0.host;
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        match method {
            "auth_from" => Ok(Value::Object(view::auth_from(&arg(0).as_object().cloned().unwrap_or_default()))),
            "reply" => {
                let status = arg(0).as_i64().unwrap_or(500);
                let body = py::str_of(&arg(1));
                Ok(py::bytes_value(&super::http::reply_json(status, &body)))
            }
            "turn_busy" => Ok(json!(turn_busy(self.turn_of(&arg(0)).as_ref()))),
            "remember" => {
                if let Some(t) = self.turn_of(&arg(0)) {
                    host.remember(&t);
                }
                Ok(Value::Null)
            }
            "trace_finish" => {
                if let Some(t) = self.turn_of(&arg(0)) {
                    host.trace_finish(&t);
                }
                Ok(Value::Null)
            }
            "messages_of" => Ok(view::messages_of(&arg(0))),
            "attach_decision" => {
                let turn = self.turn_of(&arg(0)).ok_or_else(|| attribute_error("NoneType", "__setitem__"))?;
                let routes = host.routes();
                let now = arg(2).as_f64().unwrap_or_else(monotonic);
                earendel_core::reasoning::attach_decision(&mut lock(&turn.data), &arg(1), now, &routes);
                Ok(Value::Null)
            }
            "declare_message" => {
                let get = |k: &str| kwargs.get(k).cloned().unwrap_or(Value::Null);
                let files = get("files");
                let guard = self.turn_of(&get("guard"));
                let opts = Declare {
                    files: if files.is_null() { None } else { py::items(&files) },
                    preserve_output: py::truthy(&get("preserve_output")),
                    guard: guard.as_ref(),
                    terminal: py::truthy(&get("terminal")),
                    file_event: py::truthy(&get("file_event")),
                    ..Default::default()
                };
                let (chat, message, text) = (py::str_of(&arg(0)), py::str_of(&arg(1)), py::str_of(&arg(3)));
                let auth = arg(2).as_object().cloned().unwrap_or_default();
                let host = host.clone();
                self.await_on(async move { declare_message(&host, &chat, &message, &auth, &text, opts).await.map_err(rt_fail) }, timeout).map(|b| json!(b))
            }
            other => Err(attribute_error("module", other)),
        }
    }

    fn turn_of(&self, v: &Value) -> Option<TurnRef> {
        match self.obj(v)?.as_ref() {
            Obj::Turn(t) => Some(t.clone()),
            _ => None,
        }
    }

    fn turn_get(&self, turn: &TurnRef, key: &str) -> Option<Value> {
        match key {
            "task" => Some(turn.task().map(|t| self.task_ref(&t)).unwrap_or(Value::Null)),
            "stopped_event" => {
                let t = turn.clone();
                turn.stopped_event.as_ref().map(|_| self.keyed(Arc::as_ptr(turn) as usize ^ 1, || Obj::StoppedEvent(t)))
            }
            "diagnostics" => turn.trace().map(|t| self.trace_ref(&t)),
            "provider_tasks" => Some(json!({pyobj::PY: "set", "items": turn.provider_tasks()})),
            _ => {
                let data = lock(&turn.data);
                data.as_object().and_then(|m| m.get(key)).cloned()
            }
        }
    }

    fn turn_set(&self, turn: &TurnRef, key: &str, value: Value) -> R<()> {
        match key {
            "task" => {
                let task = match self.obj(&value).as_deref() {
                    Some(Obj::Task(t)) => Some(t.clone()),
                    _ => None,
                };
                turn.set_task(task);
            }
            "diagnostics" => {
                let trace = match self.obj(&value).as_deref() {
                    Some(Obj::Trace(t)) => Some(t.clone()),
                    _ => None,
                };
                *lock(&turn.diagnostics) = trace;
            }
            "provider_tasks" => {
                let items = py::items(&value).or_else(|| value.get("items").and_then(Value::as_array).cloned()).unwrap_or_default();
                *lock(&turn.provider_tasks) = items.iter().filter_map(|t| t.as_str().map(str::to_string)).collect();
            }
            _ => turn.set(key, value),
        }
        Ok(())
    }

    fn call_turn(&self, turn: &TurnRef, method: &str, args: &[Value]) -> R<Value> {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        let key = py::str_of(&arg(0));
        match method {
            "__contains__" => Ok(json!(self.turn_get(turn, &key).is_some())),
            "get" => Ok(self.turn_get(turn, &key).unwrap_or_else(|| arg(1))),
            "pop" => {
                let popped = lock(&turn.data).as_object_mut().and_then(|m| m.shift_remove(&key));
                Ok(popped.unwrap_or_else(|| arg(1)))
            }
            other => Err(attribute_error("dict", other)),
        }
    }

    fn call_job(&self, job: &Arc<NativeJob>, method: &str, args: &[Value], scope: Option<f64>) -> R<Value> {
        match method {
            "run" => self.run_job(job, scope),
            "context" => self.with_job_host(job, |h| job.job.context(h)).map_err(rt_job),
            "close_migration" => self.with_job_host(job, |h| job.job.close_migration(h).map(|_| Value::Null)).map_err(rt_job),
            "commit_migration" => {
                let job2 = job.clone();
                let env = self.clone();
                self.await_job(async move { env.job_future(&job2, None, |j, h| Box::pin(async move { j.commit_migration(h).await })).await }, scope)
            }
            "add_inputs" => self.with_job_host(job, |h| job.job.add_inputs(h, &args.first().cloned().unwrap_or(Value::Null)).map(|_| Value::Null)).map_err(rt_job),
            "progress_snapshot" => Ok(job.job.progress_snapshot(None)),
            "facts_at_stop" => {
                // The job's cancel is set by the Stop: the checks watch a fresh event, set when `scope`
                // (developer_runtime::STOP_FACTS_S) runs out, so the sandbox ends a build still running.
                let job2 = job.clone();
                let port = self.0.port;
                let limit = scope.unwrap_or(crate::developer_runtime::STOP_FACTS_S);
                self.await_job(
                    async move {
                        let stop = earendel_sandbox::exec::Event::new();
                        let ws = job2.workspace.rust.with_cancel(stop.clone());
                        let cancel = RunnerCancel(stop.clone());
                        let transport = PortTransport::new(port);
                        let host = bare_host(&ws, &cancel, &transport);
                        let run = job2.job.facts_at_stop(&host);
                        tokio::pin!(run);
                        match tokio::time::timeout(std::time::Duration::from_secs_f64(limit), &mut run).await {
                            Ok(facts) => facts,
                            Err(_) => {
                                stop.set();
                                let _ = run.await;
                                Err(JobError::timeout("stop_facts_timeout"))
                            }
                        }
                    },
                    None,
                )
            }
            other => Err(attribute_error("Job", other)),
        }
    }

    /// The job's collaborators for a synchronous call (no model, no callbacks).
    fn with_job_host<T>(&self, job: &Arc<NativeJob>, f: impl FnOnce(&JobHost<'_>) -> JR<T>) -> JR<T> {
        let cancel = RunnerCancel(job.workspace.cancel.clone());
        let transport = PortTransport::new(self.0.port);
        let host = bare_host(&job.workspace.rust, &cancel, &transport);
        f(&host)
    }

    /// Run `f` with the job's full host (model calls, callbacks) inside the caller's runtime.
    async fn job_future<T>(&self, job: &Arc<NativeJob>, engine_job_id: Option<&str>, f: impl for<'h> FnOnce(&'h Job, &'h JobHost<'h>) -> Fut<'h, JR<T>>) -> JR<T> {
        let cancel = RunnerCancel(job.workspace.cancel.clone());
        let transport = PortTransport::new(self.0.port);
        let mut chat = ChatFn::new(self.0.port);
        chat.engine_job_id = engine_job_id;
        let (cfg, _) = configs(&self.0.host.scripts);
        let assistant_message_id = job.job.with_state(|st| (!job.job.kind.tool_loop && !st.tl.assistant_message_id.is_empty()).then(|| st.tl.assistant_message_id.clone()));
        let generator = earendel_job::jobs_bridge::NativePlan { assistant_message_id, review: false, cfg: cfg.clone(), port: self.0.port };
        let reviewer = earendel_job::jobs_bridge::NativePlan { assistant_message_id: None, review: true, cfg, port: self.0.port };
        let notify = Hopped { env: self.clone(), target: lock(&job.notify).clone(), kind: HopKind::Notify };
        let observer = Hopped { env: self.clone(), target: lock(&job.observer).clone(), kind: HopKind::Observer };
        let sink = Hopped { env: self.clone(), target: lock(&job.live_sink).clone(), kind: HopKind::Sink };
        let observer_ref: Option<&dyn Callable> = if observer.target.is_null() { None } else { Some(&observer) };
        let sink_ref: Option<&dyn Callable> = if sink.target.is_null() { None } else { Some(&sink) };
        let notify_ref: Option<&dyn Callable> = if notify.target.is_null() { None } else { Some(&notify) };
        // With a journal, every process the job runs is recorded (earendel_job::journal).
        let journaled = job.job.journal().map(|j| earendel_job::journal::Journaled::new(&job.workspace.rust, j));
        let workspace: &dyn earendel_job::jobs_host::Workspace = match &journaled {
            Some(journaled) => journaled,
            None => &job.workspace.rust,
        };
        chat.attach(Observers { job: &job.job, workspace: &job.workspace.rust, cancel: &cancel, transport: &transport, progress_observer: observer_ref, live_sink: sink_ref });
        let host = JobHost {
            workspace,
            cancel: &cancel,
            generator: Some(&generator),
            reviewer: Some(&reviewer),
            chat: Some(&chat),
            notify: notify_ref,
            briefer: None,
            progress_observer: observer_ref,
            live_sink: sink_ref,
            vision: None,
            review_v2_generate: None,
            overrides: HashMap::new(),
            engine_probe: None,
            thinking_supported: None,
            chat_turn_module: Some(&chat),
            chat_turn_default: Some(&chat),
            transport: &transport,
            web: crate::web_search::shared(),
            today: Some(today_and_person(job)),
            connectors: crate::connectors::for_jobs(),
        };
        f(&job.job, &host).await
    }

    /// `await job.run()`: the result and the dict it is (the runtime pops `history` from it).
    fn run_job(&self, job: &Arc<NativeJob>, scope: Option<f64>) -> R<Value> {
        job.job.open_journal(&job.workspace.rust);
        begin_board(job);
        // The engine may unload Light while the job runs (it serves only the chat), so Heavy gets back
        // the slots Light's memory held; its slots are read again after (final22).
        let engine_job = job.job.kind.tool_loop.then(|| {
            let model = job.job.with_state(|st| earendel_job::jobs_py::str_of(&st.model));
            let (engine_job, reply) = EngineJob::open(&model)?;
            if reply.is_some() {
                job.job.with_state(|st| {
                    st.tl.parallel = slots_in(reply.as_deref(), &model).min(crate::arc_settings::ArcSettings::current().max_helpers.max(1));
                    st.tl.memory_limited = memory_limited_in(reply.as_deref(), &model);
                })
            }
            Some(engine_job)
        }).flatten();
        let engine_job_id = engine_job.as_ref().map(|job| job.id.clone());
        let job2 = job.clone();
        let env = self.clone();
        let ran = self.await_job(
            async move {
                env.job_future(&job2, engine_job_id.as_deref(), |j, h| {
                    Box::pin(async move {
                        let ran = if j.kind.tool_loop { j.run_tool_loop(h).await } else { j.run_plan(h).await };
                        if let Some(journal) = j.journal() {
                            earendel_job::journal::finish_job(&journal, &ran, h.workspace);
                            send_changes(&journal, h);
                        }
                        end_board(j, &ran);
                        let mut result = ran?;
                        if earendel_job::jobs_py::has(&result, "history") {
                            result["history"] = Value::Array(j.history());
                        }
                        Ok(result)
                    })
                })
                .await
            },
            scope,
        );
        close_dropped_board(&job.job.board(), &ran);
        // The same for its journal, which the job list reads (prova guidata 2026-11-27: «Running»
        // and counting after a Stop).
        if let Some(journal) = job.job.journal() {
            match &ran {
                Err(RtErr::Cancelled) => earendel_job::journal::close_dropped(&journal, "cancelled"),
                Err(RtErr::Expired(_)) => earendel_job::journal::close_dropped(&journal, "failed"),
                _ => {}
            }
        }
        record_lesson_job(&self.0.host, job, &ran);
        ran
    }

    fn construct_job(&self, choice: &JobChoice, args: &[Value], kwargs: &Map<String, Value>) -> R<Value> {
        let workspace = match args.first().and_then(|w| self.obj(w)).as_deref() {
            Some(Obj::Workspace(ws)) => ws.clone(),
            _ => return Err(RtErr::raise("TypeError", "the job needs the Rust workspace")),
        };
        let mut contract = args.get(1).cloned().unwrap_or(Value::Null);
        // A fenced level leaves the person's folders out of the request; the open one keeps them (rc.17 walk).
        if earendel_job::jobs_host::Workspace::terminal(&workspace.rust) != "open" {
            earendel_core::developer_intent::fence_person_folders(&mut contract);
        }
        let model = args.get(2).cloned().unwrap_or(Value::Null);
        let jget = earendel_job::jobs_py::get;
        let (cfg, tools_cfg) = configs(&self.0.host.scripts);
        // The plan engine frames every source in one message: a project past it runs on the tool loop,
        // which reads it in parts and keeps a read-only request's sources and a migration's stage
        // (review 2026-11-29: an imported repository of ordinary size stopped with source_limit).
        let routed = engine_for_project(choice, &workspace.rust, &cfg).map_err(rt_job)?;
        let choice = &routed;
        let class = choice.class();
        let prepared = kwargs.get("prepared_support").cloned().unwrap_or(Value::Null);
        let fields = class.kind.tool_loop.then(|| json!({"route": "developer", "engine": class.name, "model": model, "runtime": jget(&contract, Field::Runtime.name()), "request": jget(&contract, Field::Request.name()),
            "assistant_message_id":contract[Field::AssistantMessageId.name()]}));
        let model_name = earendel_job::jobs_py::str_of(&model);
        let job = choice.construct(cfg, contract, model, prepared);
        job.with_state(|st| st.tl.cfg = tools_cfg);
        if let Ok(settings) = crate::developer_settings::current_path() {
            configure_job(&job, &settings);
        }
        if job.kind.tool_loop {
            // view_image is offered only when a model can read the picture (final2, 2026-11-25): the job's own
            // with its projector (founder, 2026-12-11), or Arc Light's for a job on a cloud model.
            let ollama = crate::resident_model::Config::from_env().map(|c| c.ollama_url).unwrap_or_else(|_| earendel_address::url());
            let vision = crate::capabilities::job_vision(crate::capabilities::ollama_tags(&ollama).as_deref(), &model_name);
            let mut attrs = job.attrs.lock().unwrap_or_else(|e| e.into_inner());
            attrs.vision = vision.is_some();
            attrs.vision_model = vision.filter(|m| *m != model_name);
        }
        // Impostazioni › Avanzate › Limiti di Arc (today's values when nothing was chosen).
        let arc = crate::arc_settings::ArcSettings::current();
        job.with_state(|st| apply_limits(&mut st.tl.cfg, &arc));
        // How much Arc thinks while it works: the chat's choice for this job, else the model's
        // (Impostazioni › Modelli), else the measured rules (earendel_core::thinking).
        let chosen = job.inputs.field(Field::Thinking).as_str().map(str::to_string);
        let think_level = arc.job_level_in(chosen.as_deref(), &model_name, &engine_job_row(&model_name));
        job.with_state(|st| st.tl.cfg.think_level = think_level);
        // Builder parts at once: as many as the engine's slots for this model (1 with Ollama), and
        // never more than the person allows (Modelli › Sotto-agenti in parallelo).
        let (parallel, memory_limited) = engine_slots(&model_name);
        job.with_state(|st| st.tl.parallel = parallel.min(arc.max_helpers.max(1)));
        job.with_state(|st| st.tl.memory_limited = memory_limited);
        if let Some(fields) = fields {
            // Opened by run_job: the job built only to validate the request leaves no journal.
            job.defer_journal(fields);
        }
        let native = Arc::new(NativeJob {
            job,
            choice: choice.clone(),
            workspace,
            notify: Mutex::new(kwargs.get("notify").cloned().unwrap_or(Value::Null)),
            observer: Mutex::new(Value::Null),
            live_sink: Mutex::new(Value::Null),
        });
        let binding = kwargs.get("migration_binding").cloned().unwrap_or(Value::Null);
        let n2 = native.clone();
        let env = self.clone();
        let init = earendel_job::bridge::block_on(async move {
            env.job_future(&n2, None, move |j, h| Box::pin(async move { j.init(h, binding).await })).await
        });
        init.map_err(rt_job)?;
        if native.job.kind.tool_loop {
            native.job.init_tool_loop(arc.max_turns);
        }
        Ok(self.put(Obj::Job(native)))
    }

    fn job_attr(&self, job: &Arc<NativeJob>, id: u64, name: &str) -> Option<Value> {
        let tool = job.job.kind.tool_loop;
        Some(match name {
            "deadline" => job.job.with_state(|st| pycompat::json::float(st.deadline)),
            "support" => job.job.with_state(|st| st.support.clone()),
            "migration_result" => job.job.with_state(|st| st.migration_result.clone()),
            "review_report" => job.job.with_state(|st| st.review_report.clone()),
            "cancel" => {
                let event = job.workspace.cancel.clone();
                self.keyed(Arc::as_ptr(job) as usize ^ 2, || Obj::CancelEvent(event))
            }
            "progress_observer" => lock(&job.observer).clone(),
            "run" | "context" | "close_migration" | "commit_migration" | "progress_snapshot" => self.put(Obj::Bound(id, static_name(name))),
            "live_sink" if tool => lock(&job.live_sink).clone(),
            "tool_in_flight" if tool => job.job.tool_in_flight(earendel_job::jobs_host::monotonic()),
            "brief" if tool => job.job.with_state(|st| st.tl.brief.clone()),
            "review_v2_model" if tool => job.job.a().review_v2_model.clone(),
            // The id lessons.rs keeps for the job: the learned skill waits under the same one.
            "journal_id" if tool => job.job.journal().map_or(Value::Null, |j| json!(j.job_id())),
            "preferences_path" if tool => job.job.with_state(|st| st.tl.preferences_path.clone()),
            "MAX_INPUT_FILES" if tool => json!(job.job.a().max_input_files),
            "add_inputs" if tool => self.put(Obj::Bound(id, "add_inputs")),
            _ => return None,
        })
    }

    fn call_bound(&self, owner: u64, method: &str, args: &[Value], kwargs: &Map<String, Value>, mode: Mode, timeout: Option<f64>) -> R<Value> {
        let target = reference("object", owner);
        self.call(&target, Some(method), args.to_vec(), kwargs.clone(), mode, timeout)
    }

    fn call_closure(&self, rt: &Rt, name: &str, bound: &Map<String, Value>, args: &[Value]) -> R<Value> {
        let b = |k: &str| bound.get(k).cloned().unwrap_or(Value::Null);
        let arg0 = args.first().cloned().unwrap_or(Value::Null);
        match name {
            "_notify" => rt.notify(&b("loop"), &b("turn"), &b("record"), &b("identity"), &b("cell"), &arg0).map(|_| Value::Null),
            "_observe_progress" => rt.observe_progress(&b("turn"), &arg0).map(|_| Value::Null),
            "_finish_owned_cleanup" => rt.finish_owned_cleanup(&b("loop"), &b("turn"), &b("message_id")).map(|_| Value::Null),
            other => Err(RtErr::raise("RuntimeError", format!("unknown closure {other}"))),
        }
    }

    fn call_live(&self, live: &Arc<Live>, view_ref: &Value, method: &str, args: &[Value]) -> R<Value> {
        let rt = Rt::new(self);
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        if let Some(value) = live_view_extra(&live.view, method, args) {
            return Ok(value);
        }
        match method {
            "close" => live.view.close(&rt, view_ref).map(|_| Value::Null),
            "render" => live.view.render(&rt, view_ref).map(|s| json!(s)),
            "sink" => live.view.sink(&rt, view_ref, &arg(0), &arg(1)).map(|_| Value::Null),
            "schedule" => live.view.schedule(&rt, view_ref).map(|_| Value::Null),
            "flush" => live.view.flush(&rt, view_ref, &arg(0)).map(|_| Value::Null),
            other => Err(attribute_error("LiveView", other)),
        }
    }
}

/// The files the job changed, as Rivedi o annulla will list them (journal::review of the project,
/// only when its last job is this one), to the live view for the card under the answer.
fn send_changes(journal: &earendel_job::journal::Journal, h: &JobHost<'_>) {
    let (Some(sink), Ok(Some(root))) = (h.live_sink, h.workspace.root()) else { return };
    let Ok(review) = earendel_job::journal::review(std::path::Path::new(&root)) else { return };
    if review["job_id"].as_str() != Some(journal.job_id()) {
        return;
    }
    let files: Vec<Value> = review["files"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|f| json!({"path": f["path"], "op": f["op"], "plus": f["plus"], "minus": f["minus"], "diff": f["diff"], "diff_truncated": f["diff_truncated"]}))
        .collect();
    let _ = sink.call_sync(vec![json!("changes"), json!({"job_id": journal.job_id(), "files": files})], Map::new());
}

/// The LiveView methods that need no runtime: `note(name, text)` (the delivery's folded "Cosa avevo
/// previsto" step), `blocks()`, `answer_blocks()` and `answer_card()`, as the test bridge's LiveView
/// dispatches them.
/// None for any other method.
fn live_view_extra(view: &LiveView, method: &str, args: &[Value]) -> Option<Value> {
    let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
    match method {
        "note" => {
            view.note(&arg(0), &arg(1));
            Some(Value::Null)
        }
        "blocks" => Some(json!(view.blocks())),
        "answer_blocks" => Some(json!(view.answer_blocks())),
        "answer_card" => Some(json!(view.answer_card())),
        "job_line" => Some(json!(view.job_line(args.first().and_then(Value::as_f64)))),
        "files_block" => Some(json!(view.files_block())),
        "undo_card" => Some(json!(view.undo_card())),
        _ => None,
    }
}

fn static_name(name: &str) -> &'static str {
    match name {
        "run" => "run",
        "context" => "context",
        "close_migration" => "close_migration",
        "commit_migration" => "commit_migration",
        "progress_snapshot" => "progress_snapshot",
        "add_inputs" => "add_inputs",
        "export_source_zip" => "export_source_zip",
        "sink" => "sink",
        "flush" => "flush",
        "close" => "close",
        "remaining" => "remaining",
        "explanation_metadata" => "explanation_metadata",
        _ => "unknown",
    }
}

/// A job host without model or callbacks (synchronous job methods).
fn bare_host<'a>(ws: &'a RustWs, cancel: &'a RunnerCancel, transport: &'a PortTransport) -> JobHost<'a> {
    JobHost {
        workspace: ws,
        cancel,
        generator: None,
        reviewer: None,
        chat: None,
        notify: None,
        briefer: None,
        progress_observer: None,
        live_sink: None,
        vision: None,
        review_v2_generate: None,
        overrides: HashMap::new(),
        engine_probe: None,
        thinking_supported: None,
        chat_turn_module: None,
        chat_turn_default: None,
        transport,
        web: None,
        today: None,
        connectors: None,
    }
}

#[derive(Clone, Copy)]
enum HopKind {
    Notify,
    Observer,
    Sink,
}

/// A runtime callable the job calls (`notify`, `progress_observer`, `live_sink`), run on a
/// fresh thread with the owning coroutine's task.
struct Hopped {
    env: NativeEnv,
    target: Value,
    kind: HopKind,
}

impl Hopped {
    fn invoke(&self, args: Vec<Value>) -> JR<Value> {
        let target = self.target.clone();
        let mode = match self.kind {
            HopKind::Notify => Mode::Await,
            _ => Mode::Sync,
        };
        let task = current();
        let env = self.env.clone();
        std::thread::spawn(move || {
            set_current(task);
            env.call(&target, None, args, Map::new(), mode, None)
        })
        .join()
        .unwrap_or_else(|_| Err(RtErr::raise("RuntimeError", "callback panicked")))
        .map_err(job_rt)
    }
}

impl Callable for Hopped {
    fn identity(&self) -> u64 {
        ref_id(&self.target).unwrap_or(0)
    }
    fn call<'a>(&'a self, args: Vec<Value>, _kwargs: Map<String, Value>, _scope: Scope) -> Fut<'a, JR<Value>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let target = self.target.clone();
        let env = self.env.clone();
        let task = current();
        let mode = match self.kind {
            HopKind::Notify => Mode::Await,
            _ => Mode::Sync,
        };
        std::thread::spawn(move || {
            set_current(task);
            let _ = tx.send(env.call(&target, None, args, Map::new(), mode, None));
        });
        Box::pin(async move { rx.await.unwrap_or_else(|_| Err(RtErr::raise("RuntimeError", "callback lost"))).map_err(job_rt) })
    }
    fn call_sync(&self, args: Vec<Value>, _kwargs: Map<String, Value>) -> JR<Value> {
        self.invoke(args)
    }
}

impl Env for NativeEnv {
    fn attach_cloud_hold(&self, turn: &Value, hold: crate::cloud_projects::CloudHold) -> R<()> {
        let turn = self.turn_of(turn).ok_or_else(|| RtErr::value("cloud job requires a native turn"))?;
        if turn.attach_cloud_hold(hold) {
            Ok(())
        } else {
            Err(RtErr::value("turn already reserved or closed"))
        }
    }

    fn release_cloud_hold(&self, turn: &Value) {
        if let Some(turn) = self.turn_of(turn) {
            turn.release_cloud_hold();
        }
    }

    fn call(&self, target: &Value, method: Option<&str>, args: Vec<Value>, kwargs: Map<String, Value>, mode: Mode, timeout: Option<f64>) -> R<Value> {
        if mode == Mode::Await {
            self.checkpoint()?;
        }
        let obj = self.obj_or(target, method.unwrap_or("__call__"))?;
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Value::Null);
        match (obj.as_ref(), method) {
            (Obj::Loop, Some(m)) => self.call_loop(m, &args, &kwargs, timeout),
            (Obj::Active, Some("pop")) => {
                let key = py::str_of(&arg(0));
                Ok(self.0.host.active_pop(&key).map(|t| self.turn_ref(&t)).unwrap_or_else(|| arg(1)))
            }
            (Obj::Active, Some("get")) => Ok(self.0.host.active_get(&py::str_of(&arg(0))).map(|t| self.turn_ref(&t)).unwrap_or_else(|| arg(1))),
            (Obj::Active, Some("__contains__")) => Ok(json!(self.0.host.active_get(&py::str_of(&arg(0))).is_some())),
            (Obj::Writer(w), Some("write")) => {
                let data = pyobj::bytes_of(&arg(0)).unwrap_or_default();
                let w = w.clone();
                self.0.handle.block_on(async move { w.write(&data).await }).map_err(rt_fail).map(|_| Value::Null)
            }
            (Obj::Writer(_), Some("drain")) => Ok(Value::Null),
            (Obj::Writer(w), Some("close")) => {
                let w = w.clone();
                self.0.handle.block_on(async move { w.close().await });
                Ok(Value::Null)
            }
            (Obj::Turn(t), Some(m)) => self.call_turn(t, m, &args),
            (Obj::Dict(d), Some(m)) => {
                let key = py::str_of(&arg(0));
                let mut d = lock(d);
                match m {
                    "get" => Ok(d.get(&key).cloned().unwrap_or_else(|| arg(1))),
                    "pop" => Ok(d.shift_remove(&key).unwrap_or_else(|| arg(1))),
                    "__contains__" => Ok(json!(d.contains_key(&key))),
                    other => Err(attribute_error("dict", other)),
                }
            }
            (Obj::Trace(tr), Some("emit")) => {
                let fields: Vec<(&str, Value)> = kwargs.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
                tr.emit(&py::str_of(&arg(0)), &fields);
                Ok(Value::Null)
            }
            (Obj::Task(task), Some(m)) => match m {
                "done" => Ok(json!(task.done())),
                "cancelling" => Ok(json!(if task.cancelling() { 1 } else { 0 })),
                "cancel" => Ok(json!(task.cancel())),
                "cancelled" => Ok(json!(task.done() && task.was_cancelled())),
                "exception" => Ok(Value::Null),
                other => Err(attribute_error("Task", other)),
            },
            (Obj::StoppedEvent(t), Some(m)) => {
                let event = t.stopped_event.as_ref().ok_or_else(|| attribute_error("NoneType", m))?;
                match m {
                    "set" => {
                        event.set();
                        Ok(Value::Null)
                    }
                    "is_set" => Ok(json!(event.is_set())),
                    other => Err(attribute_error("Event", other)),
                }
            }
            (Obj::CancelEvent(e), Some(m)) => match m {
                "set" => {
                    e.set();
                    Ok(Value::Null)
                }
                "is_set" => Ok(json!(e.is_set())),
                other => Err(attribute_error("Event", other)),
            },
            (Obj::JobClass(choice), None) => self.construct_job(choice, &args, &kwargs),
            (Obj::Module("DeveloperJob"), None) => self.construct_job(&JobChoice::Plan, &args, &kwargs),
            (Obj::Module("LiveView"), None) => {
                let live = Arc::new(Live { view: LiveView::new(), lp: arg(0), turn: arg(1), pending: Mutex::new(Value::Null) });
                Ok(self.put(Obj::Live(live)))
            }
            (Obj::Job(job), Some(m)) => self.call_job(job, m, &args, timeout),
            (Obj::Workspace(ws), Some("admission")) => {
                let ws = ws.clone();
                self.await_job(async move { ws.rust.admission().await }, timeout)
            }
            // The tools found again after a missing one was installed (developer_runtime/missing_tools.rs).
            (Obj::Workspace(ws), Some("refresh_tools")) => {
                let shared = ws.rust.shared();
                let mut guard = lock(&shared);
                guard.refresh_tools();
                Ok(json!({"prerequisites": guard.prerequisites().to_json()}))
            }
            (Obj::Workspace(ws), Some("copy_app_to")) => {
                let directory = PathBuf::from(py::str_of(&arg(0)));
                if crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_desktop(&directory) {
                    return Err(RtErr::raise("PermissionError", "test isolation: refusing the real Desktop"));
                }
                let name = py::str_of(&arg(1));
                let shared = ws.rust.shared();
                let mut guard = lock(&shared);
                guard.copy_app_to(&directory, &name).map(|p| py::path_value(&p.to_string_lossy())).map_err(ws_rt)
            }
            (Obj::Live(live), Some(m)) => self.call_live(live, target, m, &args),
            (Obj::Bound(owner, name), None) => self.call_bound(*owner, name, &args, &kwargs, mode, timeout),
            (Obj::Workspace(ws), Some("export_source_zip")) => {
                let shared = ws.rust.shared();
                let reason = py::str_of(&arg(0));
                let export = lock(&shared).export_source_zip(&reason).map_err(ws_rt)?;
                let rows: Vec<Value> = export.sources.iter().map(|(p, b, h)| json!({"path": p, "bytes": b, "sha256": h})).collect();
                Ok(json!({"payload": py::bytes_value(&export.payload), "sha256": export.sha256, "sources": rows}))
            }
            (Obj::Closure(name, bound), None) => {
                let rt = Rt::new(self);
                self.call_closure(&rt, name, bound, &args)
            }
            (Obj::Module("run_owned"), None) => {
                let rt = Rt::new(self);
                rt.run_owned(&arg(0), &arg(1), &arg(2), &arg(3), &arg(4), &arg(5)).map(|_| Value::Null)
            }
            (Obj::Module("rea_run_owned"), None) => rea_env::run_owned(self, &args, &kwargs),
            (Obj::Rea(rea), Some(m)) => rea_env::call_job(self, rea, m),
            (o, m) => Err(attribute_error(type_name(o), m.unwrap_or("__call__"))),
        }
    }

    fn call_keep(&self, target: &Value, method: Option<&str>, timeout: Option<f64>) -> R<(Value, Value)> {
        let value = self.call(target, method, vec![], Map::new(), Mode::Await, timeout)?;
        let map = value.as_object().filter(|_| py::is_dict(&value)).cloned().unwrap_or_default();
        let handle = self.put(Obj::Dict(Mutex::new(map)));
        Ok((value, handle))
    }

    fn call_refs(&self, target: &Value, method: &str, args: Vec<Value>) -> R<Value> {
        match (self.obj(target).as_deref(), method) {
            (Some(Obj::Loop), "begin_turn") => {
                let message = py::str_of(&args.first().cloned().unwrap_or(Value::Null));
                let chat = args.get(1).map(py::str_of).unwrap_or_default();
                let headers = args.get(2).and_then(Value::as_object).cloned();
                let (owned, turn) = super::turns::begin_turn(&self.0.host, &message, &chat, headers.as_ref());
                Ok(py::tuple(vec![json!(owned), turn.map(|t| self.turn_ref(&t)).unwrap_or(Value::Null)]))
            }
            _ => self.call(target, Some(method), args, Map::new(), Mode::Sync, None),
        }
    }

    fn get(&self, obj: &Value, key: &Value, _refs: bool) -> R<Value> {
        let object = self.obj_or(obj, "get")?;
        Ok(self.object_field(&object, &py::str_of(key), "get")?.unwrap_or(Value::Null))
    }

    fn get_named(&self, obj: &Value, key: &str, _refs: bool) -> R<Value> {
        let object = self.obj_or(obj, "get")?;
        Ok(self.object_field(&object, key, "get")?.unwrap_or(Value::Null))
    }

    fn item(&self, obj: &Value, key: &str, _refs: bool) -> R<Value> {
        let object = self.obj_or(obj, "__getitem__")?;
        self.object_field(&object, key, "__getitem__")?.ok_or_else(|| RtErr::key(key))
    }

    fn set_item(&self, obj: &Value, key: &str, value: Value) -> R<()> {
        match self.obj_or(obj, "__setitem__")?.as_ref() {
            Obj::Turn(t) => self.turn_set(t, key, value),
            Obj::Dict(d) => {
                lock(d).insert(key.to_string(), value);
                Ok(())
            }
            other => Err(attribute_error(type_name(other), "__setitem__")),
        }
    }

    fn update(&self, obj: &Value, fields: Map<String, Value>) -> R<()> {
        for (k, v) in fields {
            self.set_item(obj, &k, v)?;
        }
        Ok(())
    }

    fn pop(&self, obj: &Value, key: &str) -> R<Value> {
        match self.obj_or(obj, "pop")?.as_ref() {
            Obj::Turn(t) => lock(&t.data).as_object_mut().and_then(|m| m.shift_remove(key)).ok_or_else(|| RtErr::key(key)),
            Obj::Dict(d) => lock(d).shift_remove(key).ok_or_else(|| RtErr::key(key)),
            other => Err(attribute_error(type_name(other), "pop")),
        }
    }

    fn values(&self, obj: &Value) -> R<Vec<Value>> {
        match self.obj_or(obj, "values")?.as_ref() {
            Obj::Active => Ok(self.0.host.active_values().iter().map(|t| self.turn_ref(t)).collect()),
            Obj::Dict(d) => Ok(lock(d).values().cloned().collect()),
            Obj::Turn(t) => Ok(lock(&t.data).as_object().map(|m| m.values().cloned().collect()).unwrap_or_default()),
            other => Err(attribute_error(type_name(other), "values")),
        }
    }

    fn attr(&self, obj: &Value, name: &str, default: Option<Value>, _refs: bool) -> R<Value> {
        let o = self.obj_or(obj, name)?;
        let id = ref_id(obj).unwrap_or(0);
        let found: Option<Value> = match o.as_ref() {
            Obj::Loop => match name {
                "CANCELLED" => Some(json!(crate::language::tr(earendel_core::reasoning::CANCELLED))),
                "ACTIVE" => Some(reference("dict", 2)),
                "WINDOW_HEADER" => Some(json!(super::WINDOW_HEADER)),
                "verification" => Some(reference("module", 3)),
                _ => None,
            },
            Obj::Verification => match name {
                "CHAT_MODELS" => Some(json!(crate::chat_agent::CHAT_MODELS)),
                _ => None,
            },
            Obj::Trace(_) => None,
            Obj::Job(job) => self.job_attr(job, id, name),
            Obj::Rea(rea) => rea_env::job_attr(self, rea, id, name),
            Obj::Workspace(ws) => match name {
                "terminal_level" => Some(json!(earendel_job::jobs_host::Workspace::terminal(&ws.rust))),
                "export_source_zip" => Some(self.put(Obj::Bound(id, "export_source_zip"))),
                "root" => earendel_job::jobs_host::Workspace::root(&ws.rust).ok().flatten().map(Value::String),
                _ => None,
            },
            Obj::Live(live) => match name {
                "sink" | "flush" => Some(self.put(Obj::Bound(id, static_name(name)))),
                "pending" => Some(lock(&live.pending).clone()),
                "turn" => Some(live.turn.clone()),
                "loop" => Some(live.lp.clone()),
                other => live.view.state.lock().unwrap_or_else(|e| e.into_inner()).attribute(other),
            },
            _ => None,
        };
        match (found, default) {
            (Some(v), _) => Ok(v),
            (None, Some(d)) => Ok(d),
            (None, None) => Err(attribute_error(type_name(&o), name)),
        }
    }

    fn set_attr(&self, obj: &Value, name: &str, value: Value) -> R<()> {
        match self.obj_or(obj, name)?.as_ref() {
            Obj::Job(job) => {
                match name {
                    "deadline" => job.job.with_state(|st| st.deadline = py::number(&value).unwrap_or(f64::NAN)),
                    "assistant_message_id" => job.job.with_state(|st| st.tl.assistant_message_id = value.as_str().unwrap_or("").to_string()),
                    "personal_memory_off" => job.job.with_state(|st| st.tl.personal_memory_off = value == true),
                    "chat_id" => job.job.with_state(|st| st.tl.chat_id = value.as_str().unwrap_or("").to_string()),
                    "progress_observer" => *lock(&job.observer) = value,
                    "live_sink" => *lock(&job.live_sink) = value,
                    "preferences_path" => job.job.with_state(|st| st.tl.preferences_path = value),
                    other => return Err(attribute_error("Job", other)),
                }
                Ok(())
            }
            Obj::Rea(rea) => rea_env::set_job_attr(rea, name, value),
            Obj::Trace(tr) if name == "skill" => {
                tr.set_skill(earendel_job::jobs_py::get(&value, "skill_id"), earendel_job::jobs_py::get(&value, "skill_version"));
                Ok(())
            }
            Obj::Live(live) if name == "pending" => {
                *lock(&live.pending) = value;
                Ok(())
            }
            other => Err(attribute_error(type_name(other), name)),
        }
    }

    fn has_attr(&self, obj: &Value, name: &str) -> R<bool> {
        Ok(self.attr(obj, name, None, false).is_ok())
    }

    fn callable(&self, obj: &Value) -> R<bool> {
        Ok(matches!(self.obj(obj).as_deref(), Some(Obj::Bound(..) | Obj::Closure(..) | Obj::Module(_) | Obj::JobClass(_))))
    }

    fn str(&self, obj: &Value) -> R<String> {
        if py::is_ref(obj) {
            return Ok(format!("<{} object>", obj["type"].as_str().unwrap_or("object")));
        }
        Ok(py::str_of(obj))
    }

    fn same(&self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Null, Value::Null) => true,
            _ => matches!((ref_id(a), ref_id(b)), (Some(x), Some(y)) if x == y),
        }
    }

    fn global(&self, name: &str) -> Global {
        let value = match name {
            "DeveloperJob" => reference("type", 5),
            "LiveView" => reference("type", 6),
            "run_owned" => reference("function", 7),
            "ADMISSION" => reference("Lock", 4),
            _ => Value::Null,
        };
        Global { value, native: true }
    }

    fn current_task(&self) -> Value {
        current().map(|t| self.task_ref(&t)).unwrap_or(Value::Null)
    }

    fn create_task(&self, function: &Value, args: Vec<Value>, kwargs: Map<String, Value>) -> R<Value> {
        let task = Task::new();
        let reference = self.task_ref(&task);
        let function = function.clone();
        if !matches!(self.obj(&function).as_deref(), Some(Obj::Bound(..) | Obj::Closure(..) | Obj::Module("run_owned" | "rea_run_owned"))) {
            return Err(RtErr::raise("TypeError", "a coroutine was expected"));
        }
        self.spawn(task, move |rt| rt.env.call(&function, None, args, kwargs, Mode::Await, None).map(|_| ()));
        Ok(reference)
    }

    fn closure(&self, name: &str, bound: Map<String, Value>, is_async: bool) -> R<Value> {
        let _ = is_async;
        Ok(self.put(Obj::Closure(name.to_string(), bound)))
    }

    fn new_dict(&self) -> R<Value> {
        Ok(self.put(Obj::Dict(Mutex::new(Map::new()))))
    }

    fn on_done_finish_owned(&self, task: &Value, args: Vec<Value>) -> R<()> {
        let t = match self.obj(task).as_deref() {
            Some(Obj::Task(t)) => t.clone(),
            _ => return Err(attribute_error(&py::type_name(task), "add_done_callback")),
        };
        let id = ref_id(task).unwrap_or(0);
        let mut table = self.table();
        if t.is_finished() {
            drop(table);
            let env = self.clone();
            let busy = self.busy();
            std::thread::spawn(move || {
                let _busy = busy;
                env.finish_owned(&t, args)
            });
        } else {
            table.on_done.entry(id).or_default().push(args);
        }
        Ok(())
    }

    fn wait_task(&self, task: &Value, timeout: f64) -> R<()> {
        let t = match self.obj(task).as_deref() {
            Some(Obj::Task(t)) => t.clone(),
            _ => return Err(attribute_error(&py::type_name(task), "add_done_callback")),
        };
        let t2 = t.clone();
        self.await_on(
            async move {
                match tokio::time::timeout(std::time::Duration::from_secs_f64(timeout.max(0.0)), t2.join()).await {
                    Ok(()) => Ok(()),
                    Err(_) => Err(RtErr::timeout("")),
                }
            },
            None,
        )?;
        if t.was_cancelled() {
            return Err(RtErr::Cancelled);
        }
        Ok(())
    }

    fn sleep(&self, seconds: &Value) -> R<()> {
        let s = py::number(seconds).unwrap_or(0.0).max(0.0);
        self.await_on(
            async move {
                tokio::time::sleep(std::time::Duration::from_secs_f64(s)).await;
                Ok(())
            },
            None,
        )
    }

    fn acquire(&self, _lock: &Value) -> R<()> {
        let mutex = self.0.host.admission.clone();
        let guard = self.await_on(async move { Ok(mutex.lock_owned().await) }, None)?;
        LOCKS.with(|l| l.borrow_mut().push(guard));
        Ok(())
    }

    fn release(&self, _lock: &Value) -> R<()> {
        LOCKS.with(|l| l.borrow_mut().pop());
        Ok(())
    }

    fn environ(&self, key: &str) -> R<Option<String>> {
        Ok(std::env::var(key).ok())
    }

    fn home(&self) -> R<String> {
        Ok(crate::resident_model::io::home().to_string_lossy().into_owned())
    }

    fn routes(&self) -> R<di::Routes> {
        Ok(self.0.host.routes())
    }

    fn engine(&self) -> R<Value> {
        use crate::resident_model::{io::Overrides, Config, Native, Resident};
        let over = Overrides::none();
        let cfg = Config::from_env().map_err(|e| rt_fail(super::fail_of_exc(e)))?;
        let resident = Resident { cfg, sys: &Native, over: &over };
        crate::developer_settings::engine(&resident).map(|e| json!(e)).map_err(|e| rt_fail(super::fail_of_exc(e)))
    }

    fn heavy_model(&self) -> R<Value> {
        Ok(json!(crate::heavy_model::MODEL))
    }

    fn heavy_inventory(&self) -> R<Value> {
        let inventory = super::services::NativeHeavy::inventory().map_err(rt_fail)?;
        Ok(Value::Object(inventory.into_iter().filter_map(|(k, v)| k.as_str().map(|k| (k.to_string(), v))).collect()))
    }

    fn job_class(&self, choice: &JobChoice) -> R<Value> {
        Ok(match choice {
            JobChoice::Plan => reference("type", 5),
            other => self.put(Obj::JobClass(other.clone())),
        })
    }

    fn workspace(&self, root: &str) -> R<Value> {
        let cancel = earendel_sandbox::exec::Event::new();
        // Impostazioni › Sicurezza › Terminale di Arc, read when the job's workspace opens.
        let level = crate::arc_settings::ArcSettings::current().terminal_level;
        let rust = RustWs::open_at(std::path::Path::new(root), &self.0.config, self.0.migrate.as_deref(), cancel.clone(), &level).map_err(rt_job)?;
        Ok(self.put(Obj::Workspace(Arc::new(NativeWs { rust, cancel }))))
    }

    fn sessions_stop_project(&self, root: &str) -> R<()> {
        self.0.sessions.stop_project(self.0.resources, root).map_err(rt_sess)
    }

    fn sessions_migration_binding(&self, user: &Value, slug: &Value) -> R<Value> {
        Ok(self.0.sessions.migration_binding(user, slug).map_err(rt_sess)?.unwrap_or(Value::Null))
    }

    /// `await asyncio.to_thread(controller._project, user_id, slug)`.
    fn sessions_project(&self, user: &Value, slug: &Value) -> R<Value> {
        self.checkpoint()?;
        rea_env::project(self, user, slug)
    }

    fn rea_runner(&self) -> R<Value> {
        Ok(rea_env::runner())
    }

    fn rea_aggregate_mode(&self) -> R<Value> {
        Ok(json!(earendel_job::rea_job::AGGREGATE_EXPLANATION_MODE))
    }

    fn learning_after_job(&self, args: Vec<Value>, brief: Value) -> R<()> {
        crate::developer_runtime::learn::native::after_job(&self.0.host.scripts, &args, &brief)
            .map(|_| ())
            .map_err(|e| RtErr::raise("RuntimeError", e))
    }

    fn learning_drain(&self, _lp: &Value) -> R<()> {
        use crate::developer_runtime::learn::native;
        use earendel_core::developer_skill_learning::{IDLE_POLL_S, IDLE_WAIT_S};
        let host = self.0.host.clone();
        // idle(): not ADMISSION.locked() and no loop.turn_busy(t) for t in loop.ACTIVE.values()
        let idle = Box::new(move || host.idle());
        let setup = native::Setup {
            scripts: self.0.host.scripts.clone(),
            port: self.0.port,
            idle,
            lease: Some(self.0.host.admission.clone()),
            wait_s: IDLE_WAIT_S,
            poll_s: IDLE_POLL_S,
        };
        let _ = native::start_drain(setup);
        Ok(())
    }

    fn learning_yield(&self) -> R<i64> {
        Ok(crate::developer_runtime::learn::native::yield_learning())
    }

    fn exchange(&self, _lp: &Value, method: &str, path: &str, headers: &Value, body: Option<Vec<u8>>, timeout: Option<f64>, scope: Option<f64>) -> R<(Value, Value)> {
        let host = self.0.host.clone();
        let (method, path) = (method.to_string(), path.to_string());
        let headers: Headers = headers.as_object().cloned().unwrap_or_default();
        let limit = timeout.unwrap_or(super::CHAT_TIMEOUT);
        let ex = self.await_on(async move { host.exchange(&method, &path, &headers, body.as_deref(), limit).await.map_err(rt_fail) }, scope)?;
        Ok((json!(ex.status as i64), py::bytes_value(&ex.payload)))
    }
}

// ---------------------------------------------------------------------------------------------
// The runtime the task loop calls

/// `developer_runtime` on the native env.
pub struct NativeRuntime {
    env: std::sync::OnceLock<NativeEnv>,
    pub sessions: super::adapters::NativeSessions,
}

impl NativeRuntime {
    pub fn new(sessions: super::adapters::NativeSessions) -> NativeRuntime {
        NativeRuntime { env: std::sync::OnceLock::new(), sessions }
    }

    fn env(&self, host: &Arc<Host>) -> Option<NativeEnv> {
        if let Some(env) = self.env.get() {
            return Some(env.clone());
        }
        let handle = host.handle()?;
        let (sessions, resources) = self.sessions.controller();
        let config = earendel_sandbox::HostConfig { python: self.sessions.python.clone(), support_dir: Some(self.sessions.support_dir.clone()) };
        let migrate = Some(self.sessions.runner.clone()).filter(|p| p.is_file());
        Some(self.env.get_or_init(|| NativeEnv::new(host.clone(), handle, sessions, resources, config, migrate)).clone())
    }

    /// Run one coroutine of the runtime on its own thread; the loop awaits its end.
    /// `busy` was taken before the references the body receives were made.
    async fn coroutine<T: Send + 'static>(env: NativeEnv, busy: Busy, task: Arc<Task>, body: impl FnOnce(&Rt) -> R<T> + Send + 'static) -> R<T> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let e2 = env.clone();
        let _ = std::thread::Builder::new().name("earendel-runtime".into()).spawn(move || {
            set_current(Some(task.clone()));
            let outcome = {
                let rt = Rt::new(&e2);
                body(&rt)
            };
            task.finish(matches!(outcome, Err(RtErr::Cancelled)));
            set_current(None);
            drop(busy);
            let _ = tx.send(outcome);
        });
        rx.await.unwrap_or_else(|_| Err(RtErr::raise("RuntimeError", "runtime coroutine lost")))
    }
}

fn fail_rt(e: RtErr) -> Fail {
    match e {
        RtErr::Exc(x) => Fail::new(super::kind_static(x.kinds.first().map(String::as_str).unwrap_or("Exception")), x.message),
        RtErr::Cancelled => Fail::new("RuntimeError", "cancelled"),
        RtErr::Expired(_) => Fail::timeout(),
    }
}

impl DeveloperRuntime for NativeRuntime {
    fn pending_clarification<'a>(&'a self, host: &'a Arc<Host>, body: &'a Value, headers: &'a Headers) -> LocalFuture<'a, super::Res<Option<Value>>> {
        Box::pin(async move {
            let Some(env) = self.env(host) else { return super::services::pending_clarification(host, body, headers).await };
            let busy = env.busy();
            let (lp, body, headers) = (env.loop_ref(), body.clone(), Value::Object(headers.clone()));
            let found = Self::coroutine(env, busy, Task::new(), move |rt| rt.pending_clarification(&lp, &body, &headers)).await.map_err(fail_rt)?;
            Ok(if found.is_null() { None } else { Some(found) })
        })
    }

    fn dispatch<'a>(&'a self, host: &'a Arc<Host>, writer: &'a Writer, body: &'a Value, headers: &'a Headers, trace: &'a TraceRef)
        -> LocalFuture<'a, super::Res<bool>> {
        Box::pin(async move {
            let Some(env) = self.env(host) else { return Err(Fail::new("RuntimeError", "no event loop")) };
            let busy = env.busy();
            let (lp, w, t) = (env.loop_ref(), env.writer_ref(writer), env.trace_ref(trace));
            let (body, headers) = (body.clone(), Value::Object(headers.clone()));
            match Self::coroutine(env, busy, Task::new(), move |rt| rt.dispatch(&lp, &w, &body, &headers, &t)).await {
                Ok(handled) => Ok(handled),
                // The request's task was cancelled (Stop during admission): nothing is answered.
                Err(RtErr::Cancelled) => Ok(true),
                Err(e) => Err(fail_rt(e)),
            }
        })
    }

    fn adopt_file_turn<'a>(&'a self, host: &'a Arc<Host>, turn: &'a TurnRef, body: &'a Value, headers: &'a Headers,
                           trace: &'a TraceRef) -> LocalFuture<'a, super::Res<bool>> {
        Box::pin(async move {
            let Some(env) = self.env(host) else { return Ok(false) };
            let busy = env.busy();
            let sink = Writer::buffer();
            let (lp, w, t, claimed) = (env.loop_ref(), env.writer_ref(&sink), env.trace_ref(trace), env.turn_ref(turn));
            let (body, headers) = (body.clone(), Value::Object(headers.clone()));
            let handled = Self::coroutine(env, busy, Task::new(), move |rt| rt.adopt_file_turn(&lp, &w, &body, &headers, &t, &claimed))
                .await.map_err(fail_rt)?;
            Ok(handled && sink.written().await.starts_with(b"HTTP/1.1 200"))
        })
    }

    fn stop_owned<'a>(&'a self, host: &'a Arc<Host>, turn: &'a TurnRef) -> LocalFuture<'a, super::Res<bool>> {
        Box::pin(async move {
            let Some(env) = self.env(host) else { return Ok(false) };
            let busy = env.busy();
            let t = env.turn_ref(turn);
            Self::coroutine(env, busy, Task::new(), move |rt| rt.stop_owned(&t)).await.map_err(fail_rt)
        })
    }

    fn progress(&self, turn: &TurnRef, now: f64) -> Option<Value> {
        let env = self.env.get()?;
        let job = env.job_of(turn)?;
        let snapshot = job.job.progress_snapshot(Some(now));
        let cleaned = crate::runtime_diagnostics::clean_job_progress(&crate::resident_model::io::value_to_val(&snapshot));
        Some(crate::resident_model::io::val_to_value(&cleaned))
    }

    fn board(&self, turn: &TurnRef) -> Option<Arc<earendel_job::agent_board::Board>> {
        Some(self.env.get()?.job_of(turn)?.job.board())
    }

    fn correct(&self, turn: &TurnRef, text: &str) -> bool {
        let Some(job) = self.env.get().and_then(|env| env.job_of(turn)) else { return false };
        if job.job.with_state(|st| st.model.as_str().is_some_and(|model| model.starts_with("cloud/"))) {
            return false;
        }
        job.job.add_correction(text);
        true
    }

    fn job_view(&self, turn: &TurnRef) -> Option<Value> {
        let env = self.env.get()?;
        let job = env.job_of(turn)?;
        let tool = job.job.tool_in_flight(earendel_job::jobs_host::monotonic());
        job.job.with_state(|st| {
            let request = job.job.inputs.field(Field::Request);
            Some(json!({"request": request, "connector_calls": st.tl.connector_calls, "brief": st.tl.brief, "plan": st.tl.plan, "acceptance_contract": st.tl.acceptance_contract, "checker_verdict": st.tl.checker_verdict, "tool": tool}))
        })
    }
}

/// The Agenti panel lists the job from its start (earendel_job::agent_board): its project folder
/// ties it to the account, the journal's id names it.
fn begin_board(job: &Arc<NativeJob>) {
    use earendel_job::jobs_host::Workspace as _;
    let board = job.job.board();
    let root = job.workspace.rust.root().ok().flatten().map(std::path::PathBuf::from);
    let journal = job.job.journal();
    let model = job.job.with_state(|st| earendel_job::jobs_py::str_of(&st.model));
    let request = earendel_job::jobs_py::str_of(job.job.inputs.field(Field::Request));
    board.begin(root.as_deref(), None, journal.as_ref().map(|j| j.job_id()), &model, &request);
    earendel_job::agent_board::remember(&board);
}

/// The job's row ends with the job: delivered, failed, or stopped by the person.
fn end_board(job: &Job, ran: &earendel_job::jobs_host::JR<Value>) {
    use earendel_job::agent_board::Status;
    let (status, summary) = match ran {
        Ok(v) if earendel_job::jobs_py::truthy(earendel_job::jobs_py::get(v, "ok")) => (Status::Done, crate::language::tr("Consegnato").to_string()),
        Ok(v) => match earendel_job::jobs_py::get(v, "reason").as_str().unwrap_or("") {
            "cancelled" => (Status::Stopped, crate::language::tr("Fermato dalla persona").to_string()),
            "needs_clarification" => (Status::Done, crate::language::tr("Arc ha una domanda per te").to_string()),
            reason => (Status::Failed, reason.to_string()),
        },
        Err(error) if error.is_cancelled() => (Status::Stopped, crate::language::tr("Fermato dalla persona").to_string()),
        Err(error) => (Status::Failed, error.type_name()),
    };
    job.board().end(status, &summary);
}

/// A cancel or an expired scope drops the job's future before `end_board` runs: its row would stay
/// «Al lavoro» in IN CORSO with its timer counting (live final28m). A row the job closed keeps its end.
fn close_dropped_board(board: &earendel_job::agent_board::Board, ran: &R<Value>) {
    use earendel_job::agent_board::Status;
    if !board.running() {
        return;
    }
    match ran {
        Err(RtErr::Cancelled) => board.end(Status::Stopped, crate::language::tr("Fermato dalla persona")),
        Err(RtErr::Expired(_)) => board.end(Status::Failed, "timeout"),
        _ => {}
    }
}

/// The limits of arc-settings.json a new job takes (the rest of `cfg` stays the scripts' values).
fn apply_limits(cfg: &mut earendel_job::developer_tools::ToolsConfig, arc: &crate::arc_settings::ArcSettings) {
    cfg.generation_retries = arc.generation_retries;
    cfg.read_limit_bytes = arc.read_limit_bytes;
    cfg.output_excerpt_bytes = arc.output_excerpt_bytes;
    cfg.subagent_turns = arc.helper_turns;
    cfg.subagent_think_bytes = arc.helper_think_bytes;
    // A question to the person or a command's approval waits as long as a connector write does
    // (Impostazioni › Sicurezza, 2 to 30 minutes), then Arc decides (audit 2026-11-29).
    cfg.person_wait_s = arc.approval_minutes as f64 * 60.0;
}

/// Settings of developer-settings.json that the native host applies to a new job: subagents for
/// the tool loop, on unless the Capacità page turned them off; the toolset (`small` or `full`); the
/// host's steering families; the separate brief; `report_environment` and the turn clock, off unless
/// turned on (their variables win when set).
fn configure_job(job: &Job, settings: &std::path::Path) {
    if job.kind.tool_loop {
        let mut attrs = job.attrs.lock().unwrap_or_else(|e| e.into_inner());
        attrs.delegate = crate::developer_settings::delegate_at(settings);
        // The toolset, the steering families, report_environment and the turn clock (the chat's jobs
        // read the same, chat_v1::runner).
        crate::developer_settings::job_switches(settings).apply(&mut attrs);
        // The separate brief: EARENDEL_BRIEF wins when set, else the file's switch.
        if std::env::var_os("EARENDEL_BRIEF").is_none() {
            if let Some(brief) = crate::developer_settings::brief_at(settings) {
                attrs.brief_first = brief;
            }
        }
    }
}

/// How many requests the engine serves at once for `model` (`GET /earendel/slots` on the model
/// port), and whether the engine gave it fewer because the Mac's memory is taken; 1 when it does
/// not say (Ollama, an older engine, no answer within a second).
pub(crate) fn engine_slots(model: &str) -> (usize, bool) {
    let base = crate::resident_model::Config::from_env().map(|c| c.ollama_url).unwrap_or_else(|_| earendel_address::url());
    let request = crate::resident_model::io::HttpRequest::get(format!("{base}/earendel/slots"), 1.0);
    let reply = crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).ok();
    (slots_in(reply.as_deref(), model), memory_limited_in(reply.as_deref(), model))
}

/// The model's job levels and default in the engine's table (`GET /earendel/reasoning`, earendel_core::thinking
/// `job_default`); None when the engine does not say (Ollama, an older engine, no answer within
/// five seconds) and never from the tests (the app's engine may be running on this Mac).
pub(crate) fn engine_job_row(model: &str) -> Value {
    job_row(model).unwrap_or_default()
}

fn job_row(model: &str) -> Option<Value> {
    if cfg!(test) {
        return None;
    }
    let base = crate::resident_model::Config::from_env().map(|c| c.ollama_url).unwrap_or_else(|_| earendel_address::url());
    let request = crate::resident_model::io::HttpRequest::get(format!("{base}/earendel/reasoning"), 5.0);
    let reply = crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).ok()?;
    let table: Value = serde_json::from_slice(&reply).ok()?;
    Some(table["models"][model].clone())
}

/// The model port's address (the engine's wherever it bound, or Ollama's).
fn engine_base() -> String {
    crate::resident_model::Config::from_env().map(|c| c.ollama_url).unwrap_or_else(|_| earendel_address::url())
}

/// `POST {base}{path}` with a JSON body: the engine's reply, or None when it does not serve it
/// (Ollama, an older engine, no answer).
/// A POST to the engine's controls, with the host's admin token (`admin`): the engine takes them
/// from Earendel's host only.
fn engine_post(base: &str, path: &str, body: &Value, timeout_s: f64, admin: Option<&str>) -> Option<Vec<u8>> {
    let mut request = crate::resident_model::io::HttpRequest::get(format!("{base}{path}"), timeout_s);
    request.method = Some("POST".into());
    request.data = Some(serde_json::to_vec(body).unwrap_or_default());
    request.headers.push(("Content-Type".into(), "application/json".into()));
    if let Some(token) = admin {
        request.headers.push(("X-Earendel-Admin".into(), token.to_string()));
    }
    crate::resident_model::io::urlopen(&crate::resident_model::io::Overrides::none(), &request).ok()
}

/// `POST /earendel/job/{what}` on the model port ("open", "close") for the job `id` of this host
/// ([`ENGINE_OWNER`]): the engine's reply, or None. Never from the tests: the app's engine may be
/// running on this Mac, and a test job must not unload its Light (the engine's own tests cover it).
fn engine_job(what: &str, id: &str) -> Option<Vec<u8>> {
    if cfg!(test) {
        return None;
    }
    let admin = crate::cloud_gate::host_admin_token();
    engine_post(&engine_base(), &format!("/earendel/job/{what}"), &json!({"id": id, "owner": ENGINE_OWNER.get()}), 30.0, admin.as_deref())
}

/// This host in the engine's job list: its listen port, the same after a restart, so a restarted
/// host's declaration replaces the jobs its predecessor left open and never another host's (a test
/// host on its own port). Set when the host starts ([`declare_engine_jobs_in_background`]).
static ENGINE_OWNER: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// This host's name in the engine's job list, once the host has started ([`ENGINE_OWNER`]).
pub fn engine_owner() -> Option<String> {
    ENGINE_OWNER.get().cloned()
}

/// Developer jobs this host has open in the engine, by id (`<pid>-<nonce>`). Each open and close names
/// its job, and the whole list is declared when the host starts and every [`DECLARE_EVERY`]
/// ([`declare_engine_jobs_in_background`]): the engine keeps a job of any length open and ends the
/// jobs of a host that crashed (audit 2026-11-29, #7). The lock is held across each call, so a
/// declaration never misses a job that is opening.
static ENGINE_JOBS: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// How often the host declares its jobs again: an engine that restarted learns them within this.
const DECLARE_EVERY: std::time::Duration = std::time::Duration::from_secs(60);

fn engine_jobs() -> std::sync::MutexGuard<'static, Vec<String>> {
    ENGINE_JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn engine_jobs_open() -> usize {
    engine_jobs().len()
}

/// `POST /earendel/jobs/declare` with this host's open job ids, as `owner`: the engine's reply, or
/// None.
fn declare_engine_jobs(base: &str, owner: &str, admin: Option<&str>) -> Option<Vec<u8>> {
    let jobs = engine_jobs();
    engine_post(base, "/earendel/jobs/declare", &json!({"owner": owner, "ids": *jobs, "cloud_holds": crate::cloud_projects::active_holds()}), 5.0, admin)
}

/// From the host's start, as the host on `port`: its jobs declared now (none, after a crash: the
/// jobs it left open end) and every [`DECLARE_EVERY`] (a job of any length keeps its hold; an engine
/// that restarted learns the running jobs again). Never from the tests (the app's engine may be
/// running on this Mac).
pub fn declare_engine_jobs_in_background(port: u16) {
    if cfg!(test) {
        return;
    }
    let owner = ENGINE_OWNER.get_or_init(|| port.to_string()).clone();
    let _ = std::thread::Builder::new().name("engine jobs".into()).spawn(move || loop {
        declare_engine_jobs(&engine_base(), &owner, crate::cloud_gate::host_admin_token().as_deref());
        std::thread::sleep(DECLARE_EVERY);
    });
}

/// Closes the engine's job however the run ends; after the last one, Light's slot gets the
/// classifier's prompt again once the engine has loaded Light back.
struct EngineJob {
    id: String,
}

impl EngineJob {
    /// The job registered and opened in the engine, with the engine's reply (its slots).
    fn open(model: &str) -> Option<(EngineJob, Option<Vec<u8>>)> {
        if model.starts_with("cloud/") {
            return None;
        }
        let id = format!("{}-{}", std::process::id(), earendel_sandbox::exec::uuid4_hex());
        let mut jobs = engine_jobs();
        jobs.push(id.clone());
        let reply = engine_job("open", &id);
        drop(jobs);
        Some((EngineJob { id }, reply))
    }
}

impl Drop for EngineJob {
    fn drop(&mut self) {
        let mut jobs = engine_jobs();
        jobs.retain(|j| *j != self.id);
        let left = jobs.len();
        let closed = engine_job("close", &self.id).is_some();
        drop(jobs);
        if closed && left == 0 {
            crate::chat_agent::reprime_after_job_in_background(engine_jobs_open);
        }
    }
}

/// `model` is in the engine's `memory_limited` list.
fn memory_limited_in(reply: Option<&[u8]>, model: &str) -> bool {
    reply
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
        .and_then(|v| v["memory_limited"].as_array().map(|a| a.iter().any(|m| m.as_str() == Some(model))))
        .unwrap_or(false)
}

/// The slots `model` has in the engine's reply, between 1 and 4.
fn slots_in(reply: Option<&[u8]>, model: &str) -> usize {
    reply
        .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
        .and_then(|v| v["models"][model].as_u64())
        .map(|n| n.clamp(1, 4) as usize)
        .unwrap_or(1)
}

#[cfg(test)]
mod delegate_tests {
    use super::configure_job;

    #[test]
    fn a_job_takes_the_limits_the_person_chose_and_todays_without_a_choice() {
        use crate::arc_settings::ArcSettings;
        let mut cfg = earendel_job::developer_tools::ToolsConfig::default();
        super::apply_limits(&mut cfg, &ArcSettings::default());
        let today = earendel_job::developer_tools::ToolsConfig::default();
        assert_eq!((cfg.generation_retries, cfg.read_limit_bytes, cfg.output_excerpt_bytes), (today.generation_retries, today.read_limit_bytes, today.output_excerpt_bytes));
        assert_eq!((cfg.subagent_turns, cfg.subagent_think_bytes), (today.subagent_turns, today.subagent_think_bytes));
        let chosen = ArcSettings::from_value(&json!({"generation_retries": 3, "read_limit_kb": 64, "output_excerpt_bytes": 8192, "max_turns": 150, "max_helpers": 1,
                                                     "helper_turns": 20, "helper_minutes": 30, "helper_effort": "off"}));
        super::apply_limits(&mut cfg, &chosen);
        assert_eq!((cfg.generation_retries, cfg.read_limit_bytes, cfg.output_excerpt_bytes), (3, 64 * 1024, 8192));
        // helper_minutes, written by builds before 2026-11-29, is no longer read: no time cap cuts a helper.
        assert_eq!((cfg.subagent_turns, cfg.subagent_think_bytes), (20, 0));
        assert_eq!((chosen.max_turns, chosen.max_helpers), (150, 1));
        assert_eq!(today.person_wait_s, 1800.0, "a question waits the approval minutes' default");
        super::apply_limits(&mut cfg, &ArcSettings::from_value(&json!({"approval_minutes": 5})));
        assert_eq!(cfg.person_wait_s, 300.0);
        // The tool loop counts its rounds from what init_tool_loop gets.
        let job = job(true);
        job.init_tool_loop(chosen.max_turns);
        job.with_state(|st| assert_eq!(st.tl.max_turns, 150));
        assert_eq!(super::slots_in(Some(br#"{"models": {"m": 4}}"#), "m").min(chosen.max_helpers), 1, "never more helpers than chosen");
    }

    #[test]
    fn builder_parts_at_once_follow_the_engines_slots_for_the_jobs_model() {
        let reply = br#"{"models": {"qwen3.6:35b-coding": 2, "qwen3.5:9b": 1, "big": 9}}"#;
        assert_eq!(super::slots_in(Some(reply), "qwen3.6:35b-coding"), 2);
        assert_eq!(super::slots_in(Some(reply), "qwen3.5:9b"), 1);
        assert_eq!(super::slots_in(Some(reply), "big"), 4, "never more than four");
        assert_eq!(super::slots_in(Some(reply), "absent"), 1);
        assert_eq!(super::slots_in(Some(b"404 page"), "qwen3.6:35b-coding"), 1, "Ollama: one at a time");
        assert_eq!(super::slots_in(None, "qwen3.6:35b-coding"), 1);
    }

    #[test]
    fn helpers_wait_in_turn_and_say_why_when_the_engine_limited_slots_for_memory() {
        let reply = br#"{"models": {"qwen3.6:35b-coding": 1, "qwen3.5:9b": 1}, "memory_limited": ["qwen3.6:35b-coding"]}"#;
        assert_eq!(super::slots_in(Some(reply), "qwen3.6:35b-coding"), 1);
        assert!(super::memory_limited_in(Some(reply), "qwen3.6:35b-coding"));
        assert!(!super::memory_limited_in(Some(reply), "qwen3.5:9b"));
        assert!(!super::memory_limited_in(Some(br#"{"models": {"qwen3.6:35b-coding": 2}}"#), "qwen3.6:35b-coding"), "an older engine");
        assert!(!super::memory_limited_in(None, "qwen3.6:35b-coding"));
        use earendel_job::tool_loop::{queued_note, QUEUED_FOR_MEMORY};
        assert_eq!(queued_note(2, 1, true), Some(QUEUED_FOR_MEMORY));
        assert_eq!(queued_note(2, 2, true), None, "both run at once");
        assert_eq!(queued_note(2, 1, false), None, "one slot by the Mac's size, not its memory");
    }
    use earendel_job::developer_job::{ClassAttrs, Job, Kind};
    use serde_json::{json, Value};

    fn job(tool_loop: bool) -> Job {
        Job::new(Kind { tool_loop, review_v2: false }, ClassAttrs::default(), Default::default(), json!({"request": "x"}), json!("m"), Value::Null)
    }

    /// The native host's developer jobs may delegate unless the person turned it off on the
    /// Capacità page (developer-settings.json `"delegate": false`); the plan engine never does.
    #[test]
    fn developer_jobs_delegate_by_default_and_follow_the_setting() {
        let dir = std::env::temp_dir().join(format!("earendel-delegate-setting-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("developer-settings.json");
        let _ = std::fs::remove_file(&file);
        let tools = job(true);
        configure_job(&tools, &file);
        assert!(tools.a().delegate, "no settings: on");
        std::fs::write(&file, r#"{"delegate": false}"#).unwrap();
        let off = job(true);
        configure_job(&off, &file);
        assert!(!off.a().delegate, "turned off on the Capacità page");
        std::fs::write(&file, "{}").unwrap();
        let plan = job(false);
        configure_job(&plan, &file);
        assert!(!plan.a().delegate, "the plan engine has no tool loop to delegate from");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Study 2026-12-08: «Segnalazione problemi d'ambiente» and «Mostra turno e tempo al modello» are
    /// off for a new job unless the Capacità page wrote `true` (their variables, unset here, would win).
    #[test]
    fn the_environment_report_and_the_turn_clock_are_off_until_turned_on() {
        use earendel_job::env_report as er;
        if std::env::var(er::ENV_REPORT_SWITCH).is_ok() || std::env::var(er::TURN_CLOCK_SWITCH).is_ok() {
            return; // a run that sets the variables decides for itself
        }
        let dir = std::env::temp_dir().join(format!("earendel-env-report-setting-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("developer-settings.json");
        let _ = std::fs::remove_file(&file);
        let none = job(true);
        configure_job(&none, &file);
        assert!(!none.a().env_report && !none.a().turn_clock, "no settings: off");
        std::fs::write(&file, r#"{"env_report": true}"#).unwrap();
        let report = job(true);
        configure_job(&report, &file);
        assert!(report.a().env_report && !report.a().turn_clock, "one switch, one setting");
        std::fs::write(&file, r#"{"env_report": true, "turn_clock": true}"#).unwrap();
        let both = job(true);
        configure_job(&both, &file);
        assert!(both.a().env_report && both.a().turn_clock);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod engine_job_tests {
    use super::{declare_engine_jobs, EngineJob};
    use std::io::{Read, Write};

    /// Audit 2026-11-29 (#7): each job this host opens in the engine has its own id, and the host
    /// declares the ids it has open (when it starts and while it runs), so the engine can end the
    /// jobs of a host that crashed and keep a long job's hold. The declaration is
    /// `POST /earendel/jobs/declare` with `{"ids": [...]}`.
    #[test]
    fn the_host_declares_the_ids_of_the_jobs_it_has_open() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let mut seen = vec![];
            for _ in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = vec![0u8; 65536];
                let mut got = vec![];
                loop {
                    let n = s.read(&mut buf).unwrap();
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let len = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                        if body.len() >= len {
                            seen.push((head.lines().next().unwrap().to_string(), body.to_string(), head.to_string()));
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let reply = b"{\"jobs\": 1}";
                write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reply.len()).unwrap();
                s.write_all(reply).unwrap();
            }
            seen
        });
        let base = format!("http://127.0.0.1:{port}");
        assert!(EngineJob::open("cloud/provider/model").is_none());
        let (a, _) = EngineJob::open("local").unwrap();
        let (b, _) = EngineJob::open("local").unwrap();
        assert_ne!(a.id, b.id, "every job has its own id");
        assert!(a.id.starts_with(&format!("{}-", std::process::id())), "{}", a.id);
        let token = "ad".repeat(32);
        assert!(declare_engine_jobs(&base, "47321", Some(&token)).is_some(), "the engine's reply comes back");
        let a_id = a.id.clone();
        drop(a);
        declare_engine_jobs(&base, "47321", Some(&token));
        let seen = server.join().unwrap();
        assert_eq!(seen[0].0, "POST /earendel/jobs/declare HTTP/1.1");
        assert!(seen.iter().all(|(_, _, head)| head.contains(&format!("X-Earendel-Admin: {token}"))), "the engine takes job declarations from the host only: {seen:?}");
        let first: serde_json::Value = serde_json::from_str(&seen[0].1).unwrap();
        assert_eq!(first["owner"], "47321", "the host names itself by its port: {first}");
        let ids = |v: &serde_json::Value| v["ids"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert!(ids(&first).contains(&a_id) && ids(&first).contains(&b.id), "{first}");
        let second: serde_json::Value = serde_json::from_str(&seen[1].1).unwrap();
        assert!(!ids(&second).contains(&a_id) && ids(&second).contains(&b.id), "a closed job is no longer declared: {second}");
    }
}

#[cfg(test)]
mod live_tests {
    use super::live_view_extra;
    use crate::developer_runtime::live::LiveView;
    use serde_json::{json, Value};

    /// 2026-10-29: every delivered project failed with internal_error:AttributeError on the native host,
    /// because the delivery calls `live.note(...)` ("Cosa avevo previsto") and `live.answer_blocks()`,
    /// which only the test bridge's LiveView dispatched.
    #[test]
    fn the_native_live_view_answers_note_blocks_and_answer_blocks() {
        let view = LiveView::new();
        assert_eq!(live_view_extra(&view, "note", &[json!("Cosa avevo previsto"), json!("una tabellina")]), Some(Value::Null));
        let answer = live_view_extra(&view, "answer_blocks", &[]).expect("answer_blocks is dispatched");
        assert!(answer.is_string() && answer.as_str().unwrap().contains("Cosa avevo previsto"), "{answer}");
        assert!(live_view_extra(&view, "blocks", &[]).expect("blocks is dispatched").is_string());
        // The final answer's closed line and its parts (developer_runtime::Rt::with_details).
        for method in ["job_line", "files_block", "undo_card", "answer_card"] {
            assert!(live_view_extra(&view, method, &[]).unwrap_or_else(|| panic!("{method} is dispatched")).is_string());
        }
        assert_eq!(live_view_extra(&view, "job_line", &[]), Some(json!("Cosa ha fatto Arc")), "the brief's note is not a step");
        // With the request's start (Rt::with_details): the time from the request to the delivery.
        let started = crate::chat_agent::support::monotonic() - 75.0;
        assert_eq!(live_view_extra(&view, "job_line", &[pycompat::json::float(started)]), Some(json!("Cosa ha fatto Arc · 1 min 15 s")));
        assert_eq!(live_view_extra(&view, "teleport", &[]), None);
    }
}

/// The app's job's context lines: today's date and time, then the owner's Memoria profile when
/// allowed for this chat and model. The job's Projects folder identifies the owner.
fn today_and_person(job: &NativeJob) -> String {
    let root = earendel_job::jobs_host::Workspace::root(&job.workspace.rust).ok().flatten();
    let (chat, memory_off, local) = job.job.with_state(|st| (st.tl.chat_id.clone(), st.tl.personal_memory_off, !st.model.as_str().is_some_and(|model| model.starts_with("cloud/"))));
    let contract = job.job.inputs.as_value();
    let text = |field: Field| contract[field.name()].as_str().unwrap_or("");
    root.map(|r| job_context_line(std::path::Path::new(&r), &chat, memory_off, local, text(Field::Request), text(Field::Runtime)))
        .unwrap_or_else(|| { let arc = crate::arc_settings::ArcSettings::current(); personality_last(&arc.today_line(), "", arc.personality_line()) })
}

/// A job's context line from its project folder (both chats' jobs: this runtime's and Earendel's own
/// chat, chat_v1): today, the owner's Memoria profile when allowed for this chat and model, what earlier
/// jobs taught (lessons.rs) with it, the personality last (Impostazioni › Chat, arc_settings.rs).
pub(crate) fn job_context_line(root: &std::path::Path, chat: &str, memory_off: bool, local: bool, request: &str, runtime: &str) -> String {
    let file = crate::personal_memory::path_for_workspace(&crate::personal_memory::dir(), root);
    let person = file.filter(|f| !memory_off && crate::personal_memory::chat_enabled(f, chat)).map(|f| crate::personal_memory::job_line_at(&f, local)).unwrap_or_default();
    let arc = crate::arc_settings::ArcSettings::current();
    let learned = crate::lessons::job_context(&crate::task_loop::app::scripts_dir(), root, chat, request, runtime);
    let person = [person, learned].into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    personality_last(&arc.today_line(), &person, arc.personality_line())
}

/// The job's record for lessons.rs, once it ended (a native chat job only; never fails the job).
fn record_lesson_job(host: &Arc<Host>, job: &NativeJob, ran: &R<Value>) {
    let Some(root) = earendel_job::jobs_host::Workspace::root(&job.workspace.rust).ok().flatten() else { return };
    let chat_id = job.job.with_state(|st| st.tl.chat_id.clone());
    if chat_id.is_empty() {
        return;
    }
    let contract = job.job.inputs.as_value();
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let journal = job.job.journal();
    let (ok, reason) = match ran {
        Ok(result) => (result.get("ok") == Some(&json!(true)), text(result, "reason")),
        Err(_) => (false, "error".to_string()),
    };
    let finished = crate::lessons::Finished {
        job_id: journal.as_ref().map(|j| j.job_id().to_string()).unwrap_or_default(),
        chat_id,
        request: text(contract, Field::Request.name()),
        runtime: text(contract, Field::Runtime.name()),
        ok,
        reason,
        journal: journal.as_ref().map(|j| j.path().to_path_buf()),
        ended_at: crate::lessons::now_s(),
    };
    let host2 = host.clone();
    let idle = Box::new(move || host2.idle());
    crate::lessons::record_finished(&host.scripts, std::path::Path::new(&root), finished, idle, Some(host.admission.clone()));
}

/// Today's line, the owner's profile, then the personality: the last line of the job's context.
fn personality_last(today: &str, person: &str, personality: Option<&str>) -> String {
    [Some(today), Some(person), personality].into_iter().flatten().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod board_end_tests {
    use super::close_dropped_board;
    use crate::developer_runtime::RtErr;
    use earendel_job::agent_board::Board;
    use serde_json::json;

    /// Live final28m 03:20: a cancelled job stayed «Al lavoro» in IN CORSO with its timer running,
    /// because the cancel drops the job's future before `end_board` runs.
    #[test]
    fn a_job_dropped_by_its_cancel_or_deadline_leaves_in_corso() {
        for (out, status) in [(Err(RtErr::Cancelled), "stopped"), (Err(RtErr::Expired(0)), "failed")] {
            let board = Board::default();
            board.begin(None, None, Some("j1"), "qwen3.6:35b-coding", "[prova] saluta.py");
            close_dropped_board(&board, &out);
            assert!(!board.running(), "{status}");
            assert_eq!(board.snapshot(1.0)["status"], json!(status));
        }
        let ended = Board::default();
        ended.begin(None, None, Some("j2"), "m", "g");
        ended.end(earendel_job::agent_board::Status::Done, "Consegnato");
        close_dropped_board(&ended, &Err(RtErr::Cancelled));
        assert_eq!(ended.snapshot(1.0)["status"], json!("done"), "a row the job closed keeps its own end");
        let running = Board::default();
        running.begin(None, None, Some("j3"), "m", "g");
        close_dropped_board(&running, &Ok(json!({"ok": true})));
        assert!(running.running(), "only a job that never closed its row is closed here");
    }
}

/// The engine a job on this project runs on: the plan engine frames every source in one message, so
/// a project past it (`developer_jobs::plan_frame_fits`) runs on the tool loop, which reads it in parts
/// and supports read-only requests and migrations (review 2026-11-29).
fn engine_for_project(choice: &JobChoice, workspace: &dyn earendel_job::jobs_host::Workspace, cfg: &earendel_job::developer_jobs::JobsConfig) -> JR<JobChoice> {
    Ok(match choice {
        JobChoice::Plan if !earendel_job::developer_jobs::plan_frame_fits(workspace, cfg)? => JobChoice::ToolLoop { review_model: Value::Null },
        other => other.clone(),
    })
}

#[cfg(test)]
mod engine_tests {
    use super::*;

    /// Review 2026-11-29: a read-only check or a migration of an imported repository (past 128 files)
    /// stopped with source_limit on the plan engine. On the real sandbox, such a project's job is built
    /// on the tool loop; a small one keeps the plan engine, and a tool-loop choice stays one.
    #[test]
    fn a_project_past_the_plan_frame_gets_the_tool_loop() {
        let root = std::env::temp_dir().join(format!("earendel-engine-route-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("pkg")).unwrap();
        std::fs::write(root.join("main.py"), "print('ok')\n").unwrap();
        let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].into_iter().find(|p| std::path::Path::new(p).exists()).unwrap();
        let config = earendel_sandbox::HostConfig { python: python.into(), support_dir: None };
        let open = || RustWs::open_at(&root, &config, None, earendel_sandbox::exec::Event::default(), "protected").unwrap();
        let (cfg, _) = configs(std::path::Path::new("scripts"));
        assert_eq!(engine_for_project(&JobChoice::Plan, &open(), &cfg).unwrap(), JobChoice::Plan);
        for i in 0..200 {
            std::fs::write(root.join(format!("pkg/m{i:03}.py")), format!("X = {i}\n")).unwrap();
        }
        assert_eq!(engine_for_project(&JobChoice::Plan, &open(), &cfg).unwrap(), JobChoice::ToolLoop { review_model: Value::Null });
        let tools = JobChoice::ToolLoop { review_model: json!("heavy") };
        assert_eq!(engine_for_project(&tools, &open(), &cfg).unwrap(), tools);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod personality_tests {
    /// Live final28p: the personality changed nothing where it sat; in a job it is the context's last line.
    #[test]
    fn a_jobs_personality_is_its_last_context_line() {
        let concise = crate::arc_settings::PERSONALITIES[0].1;
        assert_eq!(super::personality_last("Oggi è lunedì.", "La persona: TestUser.", Some(concise)), format!("Oggi è lunedì.\nLa persona: TestUser.\n{concise}"));
        assert_eq!(super::personality_last("Oggi è lunedì.", "", Some(concise)), format!("Oggi è lunedì.\n{concise}"));
        assert_eq!(super::personality_last("Oggi è lunedì.", "", None), "Oggi è lunedì.");
    }
}
