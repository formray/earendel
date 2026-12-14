//! The module's state: `ACTIVE` (turns by message id), `ROUTING`, `LAST`, the route memo, the
//! diagnostics store, and the Python objects a turn dict holds (tasks, events, the trace).
//!
//! A turn's plain fields stay a JSON object ([`Turn::data`]) so `reasoning` reads and writes
//! them as the Python dict; the objects sit next to it. Locks are held only between awaits.

use super::http::Exchanged;
use super::services::Services;
use super::view::Headers;
use super::Res;
use crate::runtime_diagnostics as rd;
use earendel_core::developer_intent::Routes;
use earendel_core::py::{get, truthy};
use earendel_data::pyjson::Val;
use serde_json::{json, Map, Value};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::Notify;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type LocalFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------------------------
// asyncio.Event and asyncio.Task

/// `asyncio.Event`, also awaited from blocking threads.
#[derive(Default)]
pub struct Event {
    flag: AtomicBool,
    notify: Notify,
}

impl Event {
    pub fn new() -> Event {
        Event::default()
    }
    pub fn set(&self) {
        self.flag.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }
    pub fn is_set(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
    pub async fn wait(&self) {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.is_set() {
                return;
            }
            notified.await;
        }
    }
}

/// An `asyncio.Task` as the module sees it: `done()`, `cancel()`, `cancelling()`. The task body
/// races its cancellation (see [`Task::run`]): `cancel()` drops the body at its current await,
/// as Python raises CancelledError there, and the task's own `except CancelledError` branch runs.
#[derive(Default)]
pub struct Task {
    done: AtomicBool,
    cancelling: AtomicBool,
    cancelled: AtomicBool,
    signal: Event,
    finished: Event,
    /// `cancel()` calls, and how many reached the coroutine as CancelledError (one per await).
    requested: std::sync::atomic::AtomicU32,
    delivered: std::sync::atomic::AtomicU32,
    pending: Notify,
}

/// How a task body ended: its value, or cancelled.
pub enum Ended<T> {
    Done(T),
    Cancelled,
}

impl Task {
    pub fn new() -> Arc<Task> {
        Arc::new(Task::default())
    }
    pub fn done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }
    pub fn cancelling(&self) -> bool {
        self.cancelling.load(Ordering::SeqCst)
    }
    /// `task.cancelled()` once done.
    pub fn was_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
    /// `task.cancel()`: false when already done.
    pub fn cancel(&self) -> bool {
        if self.done() {
            return false;
        }
        self.cancelling.store(true, Ordering::SeqCst);
        self.requested.fetch_add(1, Ordering::SeqCst);
        self.signal.set();
        self.pending.notify_waiters();
        true
    }
    /// A `cancel()` not yet delivered to the coroutine.
    pub fn has_pending(&self) -> bool {
        self.requested.load(Ordering::SeqCst) > self.delivered.load(Ordering::SeqCst)
    }
    /// Deliver one pending cancellation (CancelledError at this await): true when there was one.
    pub fn take_pending(&self) -> bool {
        loop {
            let delivered = self.delivered.load(Ordering::SeqCst);
            if self.requested.load(Ordering::SeqCst) <= delivered {
                return false;
            }
            if self.delivered.compare_exchange(delivered, delivered + 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                return true;
            }
        }
    }
    /// Until a cancellation is pending (never, if none comes).
    pub async fn wait_pending(&self) {
        loop {
            let notified = self.pending.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.has_pending() {
                return;
            }
            notified.await;
        }
    }
    pub fn is_finished(&self) -> bool {
        self.finished.is_set()
    }
    pub fn cancel_requested(&self) -> bool {
        self.signal.is_set()
    }
    /// Wait for the cancellation signal.
    pub async fn cancelled_signal(&self) {
        self.signal.wait().await
    }
    /// Run `body` until it ends or the task is cancelled.
    pub async fn race<T>(&self, body: impl Future<Output = T>) -> Ended<T> {
        if self.cancel_requested() {
            return Ended::Cancelled;
        }
        tokio::select! {
            biased;
            _ = self.signal.wait() => Ended::Cancelled,
            value = body => Ended::Done(value),
        }
    }
    pub fn finish(&self, cancelled: bool) {
        self.cancelled.store(cancelled, Ordering::SeqCst);
        self.done.store(true, Ordering::SeqCst);
        self.finished.set();
    }
    /// `await task` (shielded: never cancels it).
    pub async fn join(&self) {
        self.finished.wait().await
    }
}

// ---------------------------------------------------------------------------------------------
// Diagnostics: the store and a request's trace

/// `diagnostics.STORE` with the I/O seams of this process.
pub struct Diagnostics {
    pub store: Mutex<rd::Store>,
    pub session: String,
    pub build: rd::Build,
    pub seams: Box<dyn rd::Seams + Send + Sync>,
}

impl Diagnostics {
    pub fn emit(&self, event: &Value) {
        let pairs = val_pairs(event);
        let _ = lock(&self.store).emit(&pairs, self.seams.as_ref());
    }
    pub fn emit_pairs(&self, event: Vec<(String, Val)>) -> crate::resident_model::io::PyResult<()> {
        lock(&self.store).emit(&event, self.seams.as_ref()).map(|_| ())
    }
    pub fn errors(&self) -> i64 {
        lock(&self.store).errors
    }
    pub fn identifiers(&self) -> Vec<(String, Val)> {
        rd::identifiers(&self.build)
    }
}

impl rd::Sink for Diagnostics {
    fn emit(&self, event: Vec<(String, Val)>) -> crate::resident_model::io::PyResult<()> {
        self.emit_pairs(event)
    }
}

pub fn to_val(v: &Value) -> Val {
    crate::resident_model::io::value_to_val(v)
}

pub fn val_pairs(v: &Value) -> Vec<(String, Val)> {
    match v {
        Value::Object(m) => m.iter().map(|(k, v)| (k.clone(), to_val(v))).collect(),
        _ => Vec::new(),
    }
}

fn pairs(fields: &[(&str, Value)]) -> Vec<(String, Val)> {
    fields.iter().map(|(k, v)| (k.to_string(), to_val(v))).collect()
}

/// `diagnostics.Trace`: one request's events.
pub struct Trace {
    inner: Mutex<rd::Trace>,
    diagnostics: Arc<Diagnostics>,
    /// Set once `complete_traced` has passed the point where Python first suspends (see
    /// [`Trace::open_prefix`]).
    prefix: Event,
}

pub type TraceRef = Arc<Trace>;

impl Trace {
    /// `diagnostics.Trace(body, validation_run_id=...)`.
    pub fn new(diagnostics: &Arc<Diagnostics>, body: Option<&Value>, validation_run_id: Value) -> TraceRef {
        let body = body.filter(|b| truthy(b)).cloned().unwrap_or(json!({}));
        let ids = diagnostics.identifiers();
        let trace = rd::Trace::new(&to_val(&body), to_val(&validation_run_id), &diagnostics.session, ids, diagnostics.as_ref()).unwrap_or_else(|_| {
            rd::Trace {
                validation_run_id: to_val(&validation_run_id),
                request_id: crate::resident_model::io::uuid4_hex(),
                started: super::monotonic(),
                ended: false,
                first: false,
                phase: None,
                tools: vec![],
                skill: vec![],
                model: "other".into(),
                session: diagnostics.session.clone(),
                checked: false,
            }
        });
        Arc::new(Trace { inner: Mutex::new(trace), diagnostics: diagnostics.clone(), prefix: Event::new() })
    }
    pub fn emit(&self, event: &str, fields: &[(&str, Value)]) {
        let _ = lock(&self.inner).emit(event, pairs(fields), self.diagnostics.as_ref());
    }
    pub fn finish(&self, outcome: &str) {
        let _ = lock(&self.inner).finish(&Val::Str(outcome.into()), vec![], self.diagnostics.as_ref());
    }
    pub fn observe(&self, phase: &str, message: &Value, prose: &str) {
        let _ = lock(&self.inner).observe(&Val::Str(phase.into()), &to_val(message), &Val::Str(prose.into()), self.diagnostics.as_ref());
    }
    pub fn model(&self) -> String {
        lock(&self.inner).model.clone()
    }
    /// `trace.validation_run_id` truthy.
    pub fn validation_run(&self) -> bool {
        lock(&self.inner).validation_run_id.truthy()
    }
    pub fn set_skill(&self, skill_id: &Value, skill_version: &Value) {
        lock(&self.inner).skill = vec![("skill_id".into(), to_val(skill_id)), ("skill_version".into(), to_val(skill_version))];
    }
    pub fn request_id(&self) -> String {
        lock(&self.inner).request_id.clone()
    }
    /// Python's `handle_completion` starts the `sample` thread with `asyncio.create_task`, so it
    /// begins only when `complete_traced` first suspends; on a skill request that is after
    /// `trace.skill` is set, and its sample event carries the skill identity. The Rust
    /// developer runtime suspends even when it declines a request, so the sample of a skill
    /// request waits for this instead of racing it.
    pub fn open_prefix(&self) {
        self.prefix.set();
    }
    pub async fn prefix_done(&self) {
        self.prefix.wait().await
    }
}

/// Opens [`Trace::open_prefix`] when dropped: every way out of `complete_traced`, a cancelled
/// request included, lets a waiting sample go.
pub struct OpenPrefixOnDrop(pub TraceRef);

impl Drop for OpenPrefixOnDrop {
    fn drop(&mut self) {
        self.0.open_prefix();
    }
}

// ---------------------------------------------------------------------------------------------
// Turns

/// Cleanup can race admission while the latter is waiting for the engine.
enum TurnHold {
    Open,
    Held(crate::cloud_projects::CloudHold),
    Closed,
}

/// One turn: Python's turn dict. JSON fields in `data`; objects beside it.
pub struct Turn {
    cloud_hold: Mutex<TurnHold>,
    pub data: Mutex<Value>,
    /// Follow-ups already passed to this running job, keyed by the completion id.
    pub correction_ids: Mutex<std::collections::HashSet<String>>,
    /// `turn["provider_tasks"]`: a set (insertion order kept).
    pub provider_tasks: Mutex<Vec<String>>,
    /// `turn['file_attempt_tasks']`, when set.
    pub file_attempt_tasks: Mutex<Option<Vec<String>>>,
    pub task: Mutex<Option<Arc<Task>>>,
    pub forward_event: Event,
    pub forward_result: Mutex<Option<Exchanged>>,
    /// `turn["stopped_event"]` (absent on a turn `schedule` created).
    pub stopped_event: Option<Event>,
    /// `turn['cancel_event']` of a chat command.
    pub cancel_event: Mutex<Option<earendel_sandbox::exec::Event>>,
    pub diagnostics: Mutex<Option<TraceRef>>,
    /// What the developer runtime keeps on the turn (its job, records).
    pub runtime: Mutex<Option<Box<dyn std::any::Any + Send>>>,
}

pub type TurnRef = Arc<Turn>;

impl Turn {
    pub fn new(data: Value, stopped_event: bool) -> TurnRef {
        Arc::new(Turn {
            cloud_hold: Mutex::new(TurnHold::Open),
            data: Mutex::new(data),
            correction_ids: Mutex::new(Default::default()),
            provider_tasks: Mutex::new(Vec::new()),
            file_attempt_tasks: Mutex::new(None),
            task: Mutex::new(None),
            forward_event: Event::new(),
            forward_result: Mutex::new(None),
            stopped_event: if stopped_event { Some(Event::new()) } else { None },
            cancel_event: Mutex::new(None),
            diagnostics: Mutex::new(None),
            runtime: Mutex::new(None),
        })
    }
    pub(crate) fn attach_cloud_hold(&self, hold: crate::cloud_projects::CloudHold) -> bool {
        let mut slot = lock(&self.cloud_hold);
        if matches!(*slot, TurnHold::Open) {
            *slot = TurnHold::Held(hold);
            true
        } else {
            false
        }
    }

    pub(crate) fn release_cloud_hold(&self) {
        let prior = std::mem::replace(&mut *lock(&self.cloud_hold), TurnHold::Closed);
        if let TurnHold::Held(hold) = prior {
            drop(hold);
        }
    }

    /// `turn.get(key)` of a JSON field.
    pub fn get(&self, key: &str) -> Value {
        get(&lock(&self.data), key).clone()
    }
    pub fn has(&self, key: &str) -> bool {
        lock(&self.data).as_object().is_some_and(|m| m.contains_key(key))
    }
    pub fn truthy(&self, key: &str) -> bool {
        truthy(get(&lock(&self.data), key))
    }
    pub fn str(&self, key: &str) -> String {
        let v = self.get(key);
        if truthy(&v) {
            super::view::py_str(&v)
        } else {
            String::new()
        }
    }
    pub fn set(&self, key: &str, value: Value) {
        if let Value::Object(m) = &mut *lock(&self.data) {
            m.insert(key.to_string(), value);
        }
    }
    pub fn update(&self, fields: &[(&str, Value)]) {
        if let Value::Object(m) = &mut *lock(&self.data) {
            for (k, v) in fields {
                m.insert(k.to_string(), v.clone());
            }
        }
    }
    pub fn deadline(&self) -> Option<f64> {
        let d = self.get("deadline");
        if d.is_null() {
            None
        } else {
            d.as_f64()
        }
    }
    pub fn task(&self) -> Option<Arc<Task>> {
        lock(&self.task).clone()
    }
    pub fn set_task(&self, task: Option<Arc<Task>>) {
        *lock(&self.task) = task;
    }
    pub fn trace(&self) -> Option<TraceRef> {
        lock(&self.diagnostics).clone()
    }
    pub fn provider_tasks(&self) -> Vec<String> {
        lock(&self.provider_tasks).clone()
    }
    pub fn add_provider_tasks(&self, tasks: impl IntoIterator<Item = String>) {
        let mut set = lock(&self.provider_tasks);
        for t in tasks {
            if !set.contains(&t) {
                set.push(t);
            }
        }
    }
    pub fn auth(&self) -> Headers {
        self.get("auth").as_object().cloned().unwrap_or_default()
    }
    pub fn has_contract(&self, key: &str) -> bool {
        self.truthy(key)
    }
    /// `(turn.get('file_contract') or {}).get('skill_id')` truthy.
    pub fn skill(&self) -> bool {
        truthy(get(&self.get("file_contract"), "skill_id"))
    }
}

// ---------------------------------------------------------------------------------------------
// The module's globals

#[derive(Debug, Clone, Default)]
pub struct Last {
    pub notice: String,
    pub outcome: String,
    pub at: f64,
    /// Finished developer jobs, oldest first, for the native app's notification (`GET /earendel/jobs`).
    pub jobs: Vec<FinishedJob>,
    /// Finished chat turns (no job), for the routines: a routine's request answered in the chat
    /// ends with its turn, not when the chat goes quiet (final26: an expired turn read «Risposto»).
    /// Numbered with the jobs' counter.
    pub turns: Vec<FinishedJob>,
    pub job_seq: u64,
    /// The Open WebUI user who started the verification run: only that account sees or stops it.
    pub verification_user: Option<String>,
}

/// A developer job as it ended: what the native app needs to say the outcome and open the chat.
#[derive(Debug, Clone, PartialEq)]
pub struct FinishedJob {
    pub seq: u64,
    pub message_id: String,
    pub chat_id: String,
    pub result: &'static str,
}

/// Jobs kept for the app, which reads them within seconds of the end.
pub const FINISHED_JOBS: usize = 20;

/// The result word the app turns into a notification: `verified` and `reserved` follow the
/// delivery's own headline (`delivery` on the turn), so the notification never says more than the chat.
pub fn job_result(outcome: &str, delivery: &str) -> &'static str {
    match (outcome, delivery) {
        ("risposta", "verified") => "verified",
        ("risposta", "reserved") => "reserved",
        ("risposta", "delivered") => "delivered",
        ("risposta", _) => "answered",
        ("annullata", _) => "cancelled",
        _ => "failed",
    }
}

/// A chat turn's end for the routines: the outcome word of [`Last::turns`]; None while it has none.
pub fn turn_result(outcome: &str) -> Option<&'static str> {
    match outcome {
        "risposta" => Some("answered"),
        "annullata" => Some("cancelled"),
        "scaduta" => Some("timed_out"),
        "fallita" => Some("failed"),
        _ => None,
    }
}

impl Last {
    /// Record a chat turn's end ([`Last::turns`]), the last [`FINISHED_JOBS`] kept.
    pub fn finish_turn(&mut self, message_id: &str, chat_id: &str, result: &'static str) {
        self.turns.retain(|j| j.message_id != message_id);
        self.job_seq += 1;
        self.turns.push(FinishedJob { seq: self.job_seq, message_id: message_id.into(), chat_id: chat_id.into(), result });
        if self.turns.len() > FINISHED_JOBS {
            self.turns.remove(0);
        }
    }

    /// Record a developer job's end; a turn remembered twice keeps one entry, with its last result.
    pub fn finish_job(&mut self, message_id: &str, chat_id: &str, result: &'static str) {
        self.jobs.retain(|j| j.message_id != message_id);
        self.job_seq += 1;
        self.jobs.push(FinishedJob { seq: self.job_seq, message_id: message_id.into(), chat_id: chat_id.into(), result });
        if self.jobs.len() > FINISHED_JOBS {
            self.jobs.remove(0);
        }
    }
}

/// A `ROUTING` key: the message id, or a fresh `object()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteKey {
    Message(String),
    Object(u64),
}

/// What [`Host::exchange`] calls: the TCP exchange in production, a script in tests.
pub trait Exchanger: Send + Sync {
    fn exchange<'a>(&'a self, method: &'a str, path: &'a str, headers: &'a Headers, body: Option<&'a [u8]>, timeout: f64)
        -> BoxFuture<'a, Res<Exchanged>>;
}

pub struct TcpExchanger;

impl Exchanger for TcpExchanger {
    fn exchange<'a>(&'a self, method: &'a str, path: &'a str, headers: &'a Headers, body: Option<&'a [u8]>, timeout: f64)
        -> BoxFuture<'a, Res<Exchanged>> {
        Box::pin(super::http::exchange_tcp(method, path, headers, body, timeout))
    }
}

const SENT_KEEP: usize = 64;

/// The task module.
pub struct Host {
    active: Mutex<Vec<(String, TurnRef)>>,
    routing: Mutex<Vec<(RouteKey, Value)>>,
    /// When each recent message reached the host (route_entry), so its turn's clock counts from the
    /// send and not from the end of routing. Bounded: the newest `SENT_KEEP`.
    sent: Mutex<Vec<(String, f64)>>,
    /// Recent native first sends. An HTTP retry with the same login and message must reuse
    /// the chat even after routing finished. The keys are hashes, never bearer tokens.
    pub(super) first_chats: tokio::sync::Mutex<std::collections::VecDeque<(String, String, String)>>,
    next_object: AtomicU64,
    pub last: Mutex<Last>,
    pub routes: Mutex<Routes>,
    pub routes_file: Mutex<Option<PathBuf>>,
    pub diagnostics: Arc<Diagnostics>,
    pub services: Services,
    pub exchanger: Box<dyn Exchanger>,
    /// `developer_runtime.ADMISSION`
    pub admission: Arc<tokio::sync::Mutex<()>>,
    /// `sys.executable`: the interpreter Arc's programs and checks run with.
    pub python: String,
    pub revision: String,
    /// The folder holding the Python sources (`Path(__file__).parent`).
    pub scripts: PathBuf,
    pub step_ceiling: i64,
    pub recall_budget: i64,
    /// `(POLL_FIRST, POLL_MAX)` (tests shorten them, as the Python tests patch the module).
    pub polls: Mutex<(f64, f64)>,
    /// The runtime the blocking adapters reach the loop through.
    pub runtime: Mutex<Option<tokio::runtime::Handle>>,
}

impl Host {
    pub fn new(diagnostics: Arc<Diagnostics>, services: Services, exchanger: Box<dyn Exchanger>, revision: String, scripts: PathBuf) -> Arc<Host> {
        Arc::new(Host {
            active: Mutex::new(Vec::new()),
            routing: Mutex::new(Vec::new()),
            sent: Mutex::new(Vec::new()),
            first_chats: Default::default(),
            next_object: AtomicU64::new(1),
            last: Mutex::new(Last::default()),
            routes: Mutex::new(Routes::new()),
            routes_file: Mutex::new(None),
            diagnostics,
            services,
            exchanger,
            admission: Arc::new(tokio::sync::Mutex::new(())),
            python: host_python(),
            revision,
            scripts,
            step_ceiling: super::step_ceiling(),
            recall_budget: super::recall_budget(),
            polls: Mutex::new((super::POLL_FIRST, super::POLL_MAX)),
            runtime: Mutex::new(None),
        })
    }

    /// `await exchange(method, path, headers, body, timeout=...)`.
    pub async fn exchange(&self, method: &str, path: &str, headers: &Headers, body: Option<&[u8]>, timeout: f64) -> Res<Exchanged> {
        self.exchanger.exchange(method, path, headers, body, timeout).await
    }

    // ACTIVE --------------------------------------------------------------------------------

    pub fn active_get(&self, message_id: &str) -> Option<TurnRef> {
        lock(&self.active).iter().find(|(k, _)| k == message_id).map(|(_, t)| t.clone())
    }
    /// `ACTIVE[message_id] = turn` (an existing key keeps its place).
    pub fn active_set(&self, message_id: &str, turn: TurnRef) {
        let mut active = lock(&self.active);
        match active.iter_mut().find(|(k, _)| k == message_id) {
            Some(slot) => slot.1 = turn,
            None => active.push((message_id.to_string(), turn)),
        }
    }
    pub fn active_pop(&self, message_id: &str) -> Option<TurnRef> {
        let mut active = lock(&self.active);
        let at = active.iter().position(|(k, _)| k == message_id)?;
        Some(active.remove(at).1)
    }
    /// `if ACTIVE.get(message_id) is turn: ACTIVE.pop(message_id)`.
    pub fn active_pop_if(&self, message_id: &str, turn: &TurnRef) -> bool {
        let mut active = lock(&self.active);
        match active.iter().position(|(k, t)| k == message_id && Arc::ptr_eq(t, turn)) {
            Some(at) => {
                active.remove(at);
                true
            }
            None => false,
        }
    }
    pub fn active_is(&self, message_id: &str, turn: &TurnRef) -> bool {
        self.active_get(message_id).is_some_and(|t| Arc::ptr_eq(&t, turn))
    }
    /// `list(ACTIVE.items())`
    pub fn active_items(&self) -> Vec<(String, TurnRef)> {
        lock(&self.active).clone()
    }
    pub fn active_values(&self) -> Vec<TurnRef> {
        lock(&self.active).iter().map(|(_, t)| t.clone()).collect()
    }
    /// No run of the person's is working: the admission is free, no turn of the Open WebUI chat is
    /// busy and Earendel's own chat writes no answer and runs no job. What background model work (a
    /// lesson, learning a source) waits for, so it never runs beside them.
    pub fn idle(&self) -> bool {
        self.admission.try_lock().is_ok() && !self.active_values().iter().any(|t| turn_busy(Some(t))) && !crate::chat_v1::working()
    }
    pub fn active_clear(&self) {
        lock(&self.active).clear();
    }

    // ROUTING -------------------------------------------------------------------------------

    pub fn routing_key(&self, message_id: &str) -> RouteKey {
        if message_id.is_empty() {
            RouteKey::Object(self.next_object.fetch_add(1, Ordering::Relaxed))
        } else {
            RouteKey::Message(message_id.to_string())
        }
    }
    pub fn routing_set(&self, key: RouteKey, value: Value) {
        let mut routing = lock(&self.routing);
        match routing.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => routing.push((key, value)),
        }
    }
    pub fn routing_pop(&self, key: &RouteKey) -> Option<Value> {
        let mut routing = lock(&self.routing);
        let at = routing.iter().position(|(k, _)| k == key)?;
        Some(routing.remove(at).1)
    }
    /// Stop the selected request before its routing result can start a job or ordinary reply.
    pub fn cancel_routing_response(&self, chat: &str, message: &str, auth: &Value, window: &Value) -> i64 {
        let mut routes = lock(&self.routing);
        let Some((_, route)) = routes.iter_mut().find(|(_, r)| r["chat_id"] == chat && r["message_id"] == message) else {
            return 409;
        };
        if &route["auth"] != auth || &route["window_id"] != window { return 403; }
        route["cancelled"] = json!(true);
        200
    }
    /// Remember when `message_id` was sent (the first time the host saw it).
    pub fn sent_set(&self, message_id: &str, at: f64) {
        if message_id.is_empty() {
            return;
        }
        let mut sent = lock(&self.sent);
        sent.retain(|(id, _)| id != message_id);
        sent.push((message_id.to_string(), at));
        let excess = sent.len().saturating_sub(SENT_KEEP);
        sent.drain(..excess);
    }
    /// The send time of `message_id`, once: the turn takes it over.
    pub fn sent_take(&self, message_id: &str) -> Option<f64> {
        let mut sent = lock(&self.sent);
        let at = sent.iter().position(|(id, _)| id == message_id)?;
        Some(sent.remove(at).1)
    }
    pub fn routing_items(&self) -> Vec<(RouteKey, Value)> {
        lock(&self.routing).clone()
    }
    pub fn routing_values(&self) -> Vec<Value> {
        lock(&self.routing).iter().map(|(_, v)| v.clone()).collect()
    }

    // LAST, record ----------------------------------------------------------------------------

    /// `record(line)`: fixed enums and counts into the bounded store.
    pub fn record(&self, line: &Value) {
        if line.is_object() {
            self.diagnostics.emit(line);
        } else {
            self.diagnostics.emit(&json!({"event": "error", "error": "internal"}));
        }
    }

    /// `trace_finish(turn)`
    pub fn trace_finish(&self, turn: &Turn) {
        if let Some(trace) = turn.trace() {
            let outcome = match turn.get("outcome").as_str() {
                Some("risposta") => "succeeded",
                Some("annullata") => "cancelled",
                Some("scaduta") => "timed_out",
                Some("fallita") => "failed",
                _ => "partial",
            };
            trace.finish(outcome);
        }
    }

    /// `remember(turn)`
    pub fn remember(&self, turn: &Turn) {
        self.trace_finish(turn);
        let mut last = lock(&self.last);
        last.notice = turn.str("notice");
        last.outcome = turn.str("outcome");
        last.at = super::monotonic();
        if turn.truthy("developer_contract") && !turn.str("chat_id").is_empty() {
            let result = job_result(&turn.str("outcome"), &turn.str("delivery"));
            last.finish_job(&turn.str("message_id"), &turn.str("chat_id"), result);
        } else if let Some(result) = turn_result(&turn.str("outcome")).filter(|_| !turn.str("chat_id").is_empty()) {
            last.finish_turn(&turn.str("message_id"), &turn.str("chat_id"), result);
        }
    }

    pub fn routes(&self) -> Routes {
        lock(&self.routes).clone()
    }

    pub fn new_trace(&self, body: Option<&Value>) -> TraceRef {
        Trace::new(&self.diagnostics, body, Value::Null)
    }

    pub fn handle(&self) -> Option<tokio::runtime::Handle> {
        lock(&self.runtime).clone()
    }

    pub fn services_python(&self) -> String {
        self.python.clone()
    }
}

/// The interpreter Python's `sys.executable` names: `EARENDEL_PYTHON`, else the first `python3`
/// on `PATH` (`mac-setup.sh` puts the bundled one first), else `/usr/bin/python3`.
pub fn host_python() -> String {
    if let Some(p) = std::env::var_os("EARENDEL_PYTHON") {
        return p.to_string_lossy().into_owned();
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join("python3");
        if candidate.is_file() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    "/usr/bin/python3".into()
}

/// `turn_busy(turn)`
pub fn turn_busy(turn: Option<&TurnRef>) -> bool {
    let Some(turn) = turn else { return false };
    if turn.truthy("rea_cleanup_blocked") {
        return true;
    }
    let running = || turn.task().is_some_and(|t| !t.done());
    if turn.truthy("developer_contract") || turn.truthy("chat_command") {
        return turn.truthy("pending_forward") || running();
    }
    if turn.truthy("cancelled") {
        return false;
    }
    if turn.truthy("pending_forward") {
        return true;
    }
    running()
}

/// A fresh turn dict as `begin_turn` writes it.
pub fn begin_data(message_id: &str, chat_id: &str, auth: Headers, window_id: &str, now: f64) -> Value {
    let mut m = Map::new();
    m.insert("cancelled".into(), json!(false));
    m.insert("pending_forward".into(), json!(true));
    m.insert("chat_id".into(), json!(chat_id));
    m.insert("message_id".into(), json!(message_id));
    m.insert("auth".into(), Value::Object(auth));
    m.insert("window_id".into(), json!(window_id));
    m.insert("started_at".into(), pycompat::json::float(now));
    m.insert("phase".into(), json!("inoltro"));
    m.insert("outcome".into(), json!(""));
    m.insert("notice".into(), json!(""));
    m.insert("kind".into(), json!(""));
    m.insert("verified".into(), json!(""));
    m.insert("settled".into(), json!(false));
    Value::Object(m)
}
