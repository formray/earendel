//! The verification backend on the native task loop: `verification_runner()` of
//! `scripts/task_loop.py` (`Runner(Backend(sys.modules[__name__]))`) for `earendel-host`.
//!
//! * [`LoopVerification`]: the task loop's `Verification` service (status, start, stop, the
//!   checks `handle_completion` makes), one [`Runner`] with one [`LoopBackend`].
//! * [`LoopBackend`]: `portable_verification.Backend`, whose `self.loop` is the Rust task loop
//!   ([`LoopChat`]): `exchange`, `ACTIVE`, `turn_busy`, `fetch_message`, `stop_window`,
//!   `complete_traced`, `verify_file_message`, `receipts`, `prose_of`, `requested_file`.
//! * [`LoopPort`]: how the runner's thread reaches the loop. The runner runs on its own thread
//!   (`runner.rs`); the loop's coroutines (`complete_traced` spawns local tasks) run only on the
//!   loop's `LocalSet`. Every awaited call is sent to a pump task on the loop and the runner's
//!   thread waits for its answer with the emulated loop released ([`Turn::wait`]); a cancellation
//!   (a `wait_for` deadline) drops the coroutine, as asyncio cancels it. The forward of a case is
//!   a task of its own (`asyncio.create_task` + `shield`): it is never dropped by a deadline.
//!
//! The task loop calls the service from its event loop; every runner entry that awaits
//! (`start`, `stop`, `backend.stop()`) runs on a fresh thread so the loop keeps serving the calls
//! the runner makes into it.

use crate::backend::{self, BackendEnv, ChatLoop, Ref};
use crate::report;
use crate::rt::{Attrs, Cancel, MemAttrs, Raise, Res, Turn};
use crate::runner::{Backend, Diagnostics, Runner, RunnerEnv, RunnerRef};
use crate::socket::{Drain, LocalSocket};
use crate::val::{self, int, s};
use earendel_data::pyjson::Val;
use earendel_host::resident_model::io::{self, HttpRequest, PyExc, PyResult};
use earendel_host::runtime_diagnostics as rd;
use earendel_host::task_loop::services::{Verification, Writer};
use earendel_host::task_loop::state::{self as st, Host, LocalFuture, Trace, TurnRef};
use earendel_host::task_loop::view::Headers;
use earendel_host::task_loop::{self as tl, Fail};
use serde_json::{json, Value};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn exc(e: Fail) -> PyExc {
    PyExc::new(e.kind, e.msg)
}

fn headers_of(v: &Val) -> Headers {
    match io::val_to_value(v) {
        Value::Object(m) => m,
        _ => Headers::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// The loop port

type Job = Box<dyn FnOnce(Arc<Host>) -> Pin<Box<dyn Future<Output = ()>>> + Send>;

/// The way from the runner's threads to the task loop.
pub struct LoopPort {
    host: OnceLock<Weak<Host>>,
    tx: tokio::sync::mpsc::UnboundedSender<Job>,
    rx: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<Job>>>,
}

impl Default for LoopPort {
    fn default() -> Self {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        LoopPort { host: OnceLock::new(), tx, rx: Mutex::new(Some(rx)) }
    }
}

impl LoopPort {
    /// The task module this port serves (once).
    pub fn attach(&self, host: &Arc<Host>) {
        let _ = self.host.set(Arc::downgrade(host));
    }

    pub fn host(&self) -> PyResult<Arc<Host>> {
        self.host.get().and_then(Weak::upgrade).ok_or_else(|| PyExc::new("RuntimeError", "no event loop"))
    }

    /// Start the pump (on the loop's thread, inside its `LocalSet`; once).
    pub fn ensure_pump(&self) {
        let Some(mut rx) = lock(&self.rx).take() else { return };
        let host = self.host.get().cloned().unwrap_or_default();
        tokio::task::spawn_local(async move {
            while let Some(job) = rx.recv().await {
                let Some(host) = host.upgrade() else { break };
                tokio::task::spawn_local(job(host));
            }
        });
    }

    /// Run a coroutine on the loop without waiting for it (`asyncio.create_task`).
    fn spawn(&self, f: impl FnOnce(Arc<Host>) -> Pin<Box<dyn Future<Output = ()>>> + Send + 'static) -> PyResult<()> {
        self.tx.send(Box::new(f)).map_err(|_| PyExc::new("RuntimeError", "event loop closed"))
    }

    /// `await <coroutine>` from a runner thread: the emulated loop is released while the real one
    /// runs it; a cancellation drops the coroutine and raises `CancelledError`.
    pub fn call<T: Send + 'static>(&self, t: &mut Turn, f: impl FnOnce(Arc<Host>) -> Pin<Box<dyn Future<Output = T>>> + Send + 'static) -> Res<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        let (abort, aborted) = tokio::sync::oneshot::channel::<()>();
        self.spawn(move |host| {
            Box::pin(async move {
                let work = f(host);
                tokio::select! {
                    out = work => { let _ = tx.send(out); }
                    _ = aborted => {}
                }
            })
        })?;
        loop {
            match t.wait(|| rx.recv_timeout(Duration::from_millis(20))) {
                Ok(out) => {
                    t.check()?;
                    return Ok(out);
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if t.cancel.cancelled() {
                        drop(abort);
                        return Err(Raise::Cancelled);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(PyExc::new("RuntimeError", "event loop closed").into()),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The task loop as the backend sees it

/// The result of a forward task: its sink's bytes, or its exception.
type ForwardSlot = Arc<Mutex<Option<Result<Vec<u8>, PyExc>>>>;

/// `self.loop`: the Rust task loop. Turns and forwards the backend holds are references into
/// tables here (the same turn is always the same reference, as Python holds the dict).
pub struct LoopChat {
    pub port: Arc<LoopPort>,
    turns: Mutex<Vec<TurnRef>>,
    forwards: Mutex<Vec<ForwardSlot>>,
}

impl LoopChat {
    pub fn new(port: Arc<LoopPort>) -> LoopChat {
        LoopChat { port, turns: Mutex::new(Vec::new()), forwards: Mutex::new(Vec::new()) }
    }

    fn turn_ref(&self, turn: &TurnRef) -> Ref {
        let mut turns = lock(&self.turns);
        let index = match turns.iter().position(|t| Arc::ptr_eq(t, turn)) {
            Some(i) => i,
            None => {
                turns.push(turn.clone());
                turns.len() - 1
            }
        };
        Val::dict(vec![("__turn__", int(index as i64))])
    }

    fn turn_of(&self, r: &Ref) -> PyResult<TurnRef> {
        let index = r.get("__turn__").and_then(|v| num_traits::ToPrimitive::to_usize(&val::to_float(v).ok()?));
        index.and_then(|i| lock(&self.turns).get(i).cloned()).ok_or_else(|| PyExc::new("TypeError", "not a turn"))
    }

    fn forward_of(&self, r: &Ref) -> PyResult<ForwardSlot> {
        let index = r.get("__forward__").and_then(|v| num_traits::ToPrimitive::to_usize(&val::to_float(v).ok()?));
        index.and_then(|i| lock(&self.forwards).get(i).cloned()).ok_or_else(|| PyExc::new("TypeError", "not a forward"))
    }

    /// `asyncio.create_task(complete_traced(sink, path, headers, raw, Trace(body, validation_run_id=run)))`.
    fn start_forward(&self, path: &str, headers: &Val, raw: &[u8], body: &Val, run_id: &Val) -> PyResult<(Ref, Val)> {
        let host = self.port.host()?;
        let trace = Trace::new(&host.diagnostics, Some(&io::val_to_value(body)), io::val_to_value(run_id));
        let request_id = s(&trace.request_id());
        let slot: ForwardSlot = Arc::new(Mutex::new(None));
        let index = {
            let mut forwards = lock(&self.forwards);
            forwards.push(slot.clone());
            forwards.len() - 1
        };
        let (path, headers, raw) = (path.to_string(), headers_of(headers), raw.to_vec());
        self.port.spawn(move |host| {
            Box::pin(async move {
                let sink = Writer::buffer();
                let outcome = tl::completion::complete_traced(&host, &sink, &path, &headers, raw, &trace).await;
                let data = sink.written().await;
                *lock(&slot) = Some(outcome.map(|()| data).map_err(exc));
            })
        })?;
        Ok((Val::dict(vec![("__forward__", int(index as i64))]), request_id))
    }
}

impl ChatLoop for LoopChat {
    fn window_header(&self) -> PyResult<String> {
        Ok(tl::WINDOW_HEADER.to_string())
    }
    fn upstream(&self) -> PyResult<(String, u16)> {
        tl::http::upstream().map_err(exc)
    }
    fn exchange(&self, method: &str, path: &str, headers: &Val, body: Option<Vec<u8>>, timeout: Option<f64>, t: &mut Turn) -> Res<(Val, Vec<u8>)> {
        let (method, path, headers) = (method.to_string(), path.to_string(), headers_of(headers));
        let timeout = timeout.unwrap_or(tl::CHAT_TIMEOUT);
        let out = self.port.call(t, move |host| {
            Box::pin(async move { host.exchange(&method, &path, &headers, body.as_deref(), timeout).await })
        })?;
        let ex = out.map_err(exc)?;
        Ok((Val::Int(ex.status.into()), ex.payload))
    }
    fn any_busy(&self) -> PyResult<bool> {
        Ok(self.port.host()?.active_values().iter().any(|t| st::turn_busy(Some(t))))
    }
    fn owned(&self, window: &Val) -> PyResult<Vec<Ref>> {
        let window = io::val_to_value(window);
        Ok(self.port.host()?.active_values().iter().filter(|t| t.get("window_id") == window).map(|t| self.turn_ref(t)).collect())
    }
    fn turn_busy(&self, turn: &Ref) -> PyResult<bool> {
        Ok(st::turn_busy(Some(&self.turn_of(turn)?)))
    }
    fn turn_get(&self, turn: &Ref, key: &str) -> PyResult<Val> {
        Ok(io::value_to_val(&self.turn_of(turn)?.get(key)))
    }
    fn turn_item(&self, turn: &Ref, key: &str) -> PyResult<Val> {
        let turn = self.turn_of(turn)?;
        if !turn.has(key) {
            return Err(PyExc::new("KeyError", format!("'{key}'")));
        }
        Ok(io::value_to_val(&turn.get(key)))
    }
    fn active_busy(&self, key: &Val) -> PyResult<bool> {
        let host = self.port.host()?;
        let turn = match key {
            Val::Str(k) => host.active_get(k),
            _ => None,
        };
        Ok(st::turn_busy(turn.as_ref()))
    }
    fn fetch_message(&self, chat: &Val, message: &Val, headers: &Val, t: &mut Turn) -> Res<Val> {
        let (chat, message, headers) = (report::py_str(chat), report::py_str(message), headers_of(headers));
        let out = self.port.call(t, move |host| Box::pin(async move { tl::recall::fetch_message(&host, &chat, &message, &headers).await }))?;
        Ok(out.map_err(exc)?.map(|m| io::value_to_val(&m)).unwrap_or(Val::Null))
    }
    fn stop_window(&self, window: &Val, t: &mut Turn) -> Res<()> {
        let window = report::py_str(window);
        let out = self.port.call(t, move |host| Box::pin(async move { tl::turns::stop_window(&host, &window).await }))?;
        out.map(|_| ()).map_err(|e| exc(e).into())
    }
    fn forward_done(&self, forward: &Ref) -> PyResult<bool> {
        let slot = self.forward_of(forward)?;
        let done = lock(&slot).is_some();
        Ok(done)
    }
    fn forward_result(&self, forward: &Ref) -> Res<Vec<u8>> {
        let slot = self.forward_of(forward)?;
        let result = lock(&slot).clone();
        match result.as_ref() {
            Some(Ok(data)) => Ok(data.clone()),
            Some(Err(e)) => Err(e.clone().into()),
            None => Err(PyExc::new("InvalidStateError", "Result is not set.").into()),
        }
    }
    fn complete(&self, path: &str, headers: &Val, raw: &[u8], body: &Val, run_id: &Val, t: &mut Turn) -> Res<Vec<u8>> {
        let (path, headers, raw) = (path.to_string(), headers_of(headers), raw.to_vec());
        let (body, run_id) = (io::val_to_value(body), io::val_to_value(run_id));
        let out = self.port.call(t, move |host| {
            Box::pin(async move {
                let sink = Writer::buffer();
                let trace = Trace::new(&host.diagnostics, Some(&body), run_id);
                let outcome = tl::completion::complete_traced(&host, &sink, &path, &headers, raw, &trace).await;
                let data = sink.written().await;
                outcome.map(|()| data)
            })
        })?;
        out.map_err(|e| exc(e).into())
    }
    fn requested_file(&self, body: &Val) -> PyResult<Val> {
        let host = self.port.host()?;
        let contract = earendel_core::file_contract::requested_file(&io::val_to_value(body), &host.routes());
        Ok(contract.map(|c| io::value_to_val(&c)).unwrap_or(Val::Null))
    }
    fn verify_file_message(&self, message: &Val, contract: &Val, headers: &Val, t: &mut Turn) -> Res<Val> {
        let (message, contract, headers) = (io::val_to_value(message), io::val_to_value(contract), headers_of(headers));
        let out = self.port.call(t, move |host| {
            Box::pin(async move { tl::recall::verify_file_message(&host, &message, &contract, &headers).await })
        })?;
        Ok(out.map_err(exc)?.map(|cards| Val::List(cards.iter().map(io::value_to_val).collect())).unwrap_or(Val::Null))
    }
    fn receipts(&self, message: &Val) -> PyResult<Val> {
        Ok(Val::List(earendel_core::file_contract::receipts(&io::val_to_value(message)).iter().map(io::value_to_val).collect()))
    }
    fn prose_of(&self, message: &Val) -> PyResult<Val> {
        let (text, complete) = tl::view::prose_of(&io::val_to_value(message)).map_err(exc)?;
        Ok(Val::List(vec![s(&text), Val::Bool(complete)]))
    }
}

// ---------------------------------------------------------------------------------------------
// Diagnostics

/// `runtime_diagnostics` as the task loop has it: its store, session and Ollama seams.
pub struct LoopDiagnostics {
    pub port: Arc<LoopPort>,
}

impl Diagnostics for LoopDiagnostics {
    fn identifiers(&self) -> PyResult<Val> {
        Ok(Val::Dict(self.port.host()?.diagnostics.identifiers()))
    }
    fn sample(&self, model: &str) -> PyResult<Val> {
        let host = self.port.host()?;
        rd::sample(&s(model), host.diagnostics.seams.as_ref()).map(Val::Dict)
    }
    fn emit(&self, event: Val) -> PyResult<()> {
        self.port.host()?.diagnostics.emit_pairs(val::items(&event)?)
    }
    fn session(&self) -> PyResult<Val> {
        Ok(s(&self.port.host()?.diagnostics.session))
    }
}

// ---------------------------------------------------------------------------------------------
// The backend

/// Ports a test or harness never opens under test isolation: the real task module and chat; the
/// engine's live ports (earendel-address `is_live`) beside them.
const LIVE_PORTS: [u16; 2] = [47321, 47322];

/// `portable_verification.Backend(task_loop)`.
pub struct LoopBackend {
    attrs: MemAttrs,
    chat: LoopChat,
    diagnostics: Arc<dyn Diagnostics>,
    admission: Box<dyn Fn() -> Val + Send + Sync>,
    stop_lock: Mutex<bool>,
    socket: Mutex<Option<Drain>>,
    turn: Mutex<Option<TurnRef>>,
    forward: Mutex<Option<Ref>>,
    /// Methods a test replaced with a fixed answer (`b.available = AsyncMock(return_value=True)`).
    fixed: Mutex<Vec<(&'static str, Val)>>,
}

impl LoopBackend {
    pub fn new(port: Arc<LoopPort>, diagnostics: Arc<dyn Diagnostics>) -> LoopBackend {
        LoopBackend::with_admission(port, diagnostics, Box::new(report::memory_admission))
    }

    /// The same with another memory observation (tests: `patch.object(v, 'memory_admission')`).
    pub fn with_admission(port: Arc<LoopPort>, diagnostics: Arc<dyn Diagnostics>, admission: Box<dyn Fn() -> Val + Send + Sync>) -> LoopBackend {
        LoopBackend {
            attrs: MemAttrs::new(backend::initial()),
            chat: LoopChat::new(port),
            diagnostics,
            admission,
            stop_lock: Mutex::new(false),
            socket: Mutex::new(None),
            turn: Mutex::new(None),
            forward: Mutex::new(None),
            fixed: Mutex::new(Vec::new()),
        }
    }

    /// Test seam: `backend.<method> = AsyncMock(return_value=value)` for `available`, `open`,
    /// `stop`, `close` and `release_resources`. Never used by the host.
    pub fn fix(&self, method: &'static str, value: Val) {
        lock(&self.fixed).push((method, value));
    }

    fn fixed(&self, method: &str) -> Option<Val> {
        lock(&self.fixed).iter().rev().find(|(m, _)| *m == method).map(|(_, v)| v.clone())
    }

    pub fn attributes(&self) -> &dyn Attrs {
        &self.attrs
    }
}

impl BackendEnv for LoopBackend {
    fn attrs(&self) -> &dyn Attrs {
        &self.attrs
    }
    fn chat(&self) -> &dyn ChatLoop {
        &self.chat
    }
    fn me(&self) -> &dyn Backend {
        self
    }
    fn request(&self, method: &str, path: &str, body: Option<&Val>, t: &mut Turn) -> Res<Val> {
        backend::request(self, method, path, body, t)
    }
    fn lock_stop(&self, t: &mut Turn) -> Res<()> {
        loop {
            {
                let mut held = lock(&self.stop_lock);
                if !*held {
                    *held = true;
                    return Ok(());
                }
            }
            t.sleep(0.005)?;
        }
    }
    fn unlock_stop(&self) -> PyResult<()> {
        *lock(&self.stop_lock) = false;
        Ok(())
    }
    fn memory_admission(&self) -> PyResult<Val> {
        Ok((self.admission)())
    }
    fn diagnostics(&self) -> &dyn Diagnostics {
        self.diagnostics.as_ref()
    }
    fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>> {
        // The task loop's seams: under test isolation the live Ollama is refused.
        rd::Seams::urlopen(&tl::app::HostSeams, request)
    }
    fn urlopen_background(&self, request: HttpRequest) -> std::sync::mpsc::Receiver<PyResult<Vec<u8>>> {
        let (send, answer) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new().name("earendel-verify-load".into()).spawn(move || {
            let _ = send.send(rd::Seams::urlopen(&tl::app::HostSeams, &request));
        });
        if let Err(e) = spawned {
            let (send, failed) = std::sync::mpsc::channel();
            let _ = send.send(Err(PyExc::from_io(&e, None)));
            return failed;
        }
        answer
    }
    fn check_output(&self, argv: &[&str], timeout: f64) -> PyResult<Vec<u8>> {
        io::native_check_output(argv, Some(timeout))
    }
    fn socket_open(&self, host: &str, port: u16, token: &str, t: &mut Turn) -> Res<Val> {
        if io::test_isolation() && (LIVE_PORTS.contains(&port) || earendel_address::is_live(port)) {
            return Err(PyExc::os(libc::ECONNREFUSED as i64, None).into());
        }
        let deadline = t.cancel.deadline.map(|d| std::time::Instant::now() + Duration::from_secs_f64((d - io::monotonic()).max(0.0)));
        let (host, token) = (host.to_string(), token.to_string());
        let opened = t.wait(|| LocalSocket::open(&host, port, &token, deadline));
        let (socket, sid) = match opened {
            Ok(v) => v,
            Err(crate::socket::SocketError::Timeout) => return Err(Raise::Timeout),
            Err(e) => return Err(e.to_exc().into()),
        };
        let drain = socket.spawn_drain().map_err(|e| e.to_exc())?;
        if let Some(old) = lock(&self.socket).replace(drain) {
            old.cancel();
        }
        Ok(sid)
    }
    fn socket_close(&self, t: &mut Turn) -> PyResult<()> {
        let drain = lock(&self.socket).take();
        if let Some(d) = drain {
            t.wait(|| {
                crate::socket::close_drained(&d);
                d.cancel();
            });
        }
        Ok(())
    }
    fn turn(&self) -> PyResult<Option<Ref>> {
        Ok(lock(&self.turn).as_ref().map(|t| self.chat.turn_ref(t)))
    }
    fn set_turn(&self, key: &Val) -> PyResult<()> {
        let host = self.chat.port.host()?;
        *lock(&self.turn) = match key {
            Val::Str(k) => host.active_get(k),
            _ => None,
        };
        Ok(())
    }
    fn forward(&self) -> PyResult<Option<Ref>> {
        Ok(lock(&self.forward).clone())
    }
    fn start_forward(&self, path: &str, headers: &Val, raw: &[u8], body: &Val, run_id: &Val) -> PyResult<(Ref, Val)> {
        let (forward, request_id) = self.chat.start_forward(path, headers, raw, body, run_id)?;
        *lock(&self.forward) = Some(forward.clone());
        Ok((forward, request_id))
    }
}

impl Backend for LoopBackend {
    fn busy(&self) -> PyResult<bool> {
        backend::busy(self)
    }
    fn unsafe_value(&self) -> PyResult<Val> {
        self.attrs.get("unsafe")
    }
    fn set_defer_lease(&self, on: bool) -> PyResult<()> {
        self.attrs.set("defer_lease", Val::Bool(on))
    }
    fn available(&self, auth: &Val, t: &mut Turn) -> Res<Val> {
        match self.fixed("available") {
            Some(v) => t.awaited(|| Ok(v)),
            None => backend::available(self, auth, t),
        }
    }
    fn comparison(&self, t: &mut Turn) -> Res<Option<Val>> {
        t.awaited(|| backend::comparison(self).map_err(Raise::from)).map(Some)
    }
    fn open(&self, auth: &Val, run_id: &str, t: &mut Turn) -> Res<()> {
        match self.fixed("open") {
            Some(_) => t.awaited(|| Ok(())),
            None => backend::open(self, auth, run_id, t),
        }
    }
    fn execute(&self, case: &Val, runner: &dyn RunnerRef, timeout: &Val, t: &mut Turn) -> Res<Val> {
        let seconds = val::to_float(timeout)?;
        t.wait_for(seconds, |t| backend::execute(self, case, runner, t))
    }
    fn prepare(&self, case: &Val, runner: &dyn RunnerRef, bound: f64, t: &mut Turn) -> Res<Val> {
        match self.fixed("prepare") {
            Some(v) => t.awaited(|| Ok(v)),
            None => backend::load_case_model(self, case, runner, bound, t),
        }
    }
    fn case_evidence(&self, _t: &mut Turn) -> Res<Val> {
        backend::case_evidence(self)
    }
    fn stop(&self, t: &mut Turn) -> Res<Val> {
        match self.fixed("stop") {
            Some(v) => t.awaited(|| Ok(v)),
            None => backend::stop(self, t),
        }
    }
    fn release_resources(&self, t: &mut Turn) -> Res<Val> {
        match self.fixed("release_resources") {
            Some(v) => t.awaited(|| Ok(v)),
            None => backend::release_resources(self, t),
        }
    }
    fn close(&self, t: &mut Turn) -> Res<Val> {
        match self.fixed("close") {
            Some(v) => t.awaited(|| Ok(v)),
            None => backend::close(self, t),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The service

/// `verification_runner()` for the Rust task loop.
pub struct LoopVerification {
    pub port: Arc<LoopPort>,
    pub runner: Arc<Runner>,
    pub backend: Arc<LoopBackend>,
}

impl LoopVerification {
    /// `Runner(Backend(task_loop))`: the default folder and suite.
    pub fn new() -> LoopVerification {
        LoopVerification::with(None, None, Box::new(report::memory_admission))
    }

    /// The same with another folder, suite and memory observation (tests).
    pub fn with(root: Option<PathBuf>, suite: Option<Val>, admission: Box<dyn Fn() -> Val + Send + Sync>) -> LoopVerification {
        let port = Arc::new(LoopPort::default());
        let diagnostics: Arc<dyn Diagnostics> = Arc::new(LoopDiagnostics { port: port.clone() });
        let admission: Arc<dyn Fn() -> Val + Send + Sync> = Arc::from(admission);
        let a2 = admission.clone();
        let backend = Arc::new(LoopBackend::with_admission(port.clone(), diagnostics.clone(), Box::new(move || a2())));
        let runner = Runner::with_admission(backend.clone(), root, suite, diagnostics, Box::new(move || admission()));
        LoopVerification { port, runner, backend }
    }
}

impl Default for LoopVerification {
    fn default() -> Self {
        LoopVerification::new()
    }
}

/// Run a blocking runner entry off the loop's thread; the loop awaits it.
async fn off_loop<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("earendel-verify-call".into())
        .spawn(move || {
            let _ = tx.send(f());
        })
        .ok()?;
    rx.await.ok()
}

/// A runner coroutine's outcome as the handler sees it: its truth, or the exception Python lets
/// reach the connection handler (answered 502 there).
fn outcome(v: Option<Res<Val>>) -> tl::Res<bool> {
    match v {
        Some(Ok(v)) => Ok(val::truthy_of(&v)),
        Some(Err(raise)) => {
            let (kind, msg) = match raise {
                Raise::Exc(e) => (e.kind().to_string(), e.message.clone()),
                Raise::Case(o, _) => ("CaseResult".to_string(), o),
                Raise::Timeout => ("TimeoutError".to_string(), String::new()),
                Raise::Cancelled => ("CancelledError".to_string(), String::new()),
            };
            // `type(error).__name__` for the diagnostics line; errors here are rare.
            Err(Fail::new(Box::leak(kind.into_boxed_str()), msg))
        }
        None => Err(Fail::new("RuntimeError", "verification call lost")),
    }
}

impl Verification for LoopVerification {
    fn attach(&self, host: &Arc<Host>) {
        self.port.attach(host);
    }
    fn unsafe_backend(&self) -> bool {
        self.runner.backend().and_then(|b| b.unsafe_value()).map(|v| val::truthy_of(&v)).unwrap_or(false)
    }
    fn backend_stop<'a>(&'a self) -> LocalFuture<'a, bool> {
        Box::pin(async move { self.try_backend_stop().await.unwrap_or(false) })
    }
    fn try_backend_stop<'a>(&'a self) -> LocalFuture<'a, tl::Res<bool>> {
        self.port.ensure_pump();
        let runner = self.runner.clone();
        Box::pin(async move {
            outcome(off_loop(move || runner.backend().map_err(Raise::from).and_then(|b| b.stop(&mut Turn::enter(Cancel::none())))).await)
        })
    }
    fn busy(&self) -> bool {
        self.runner.is_busy()
    }
    fn stop<'a>(&'a self, reason: &'a str) -> LocalFuture<'a, bool> {
        Box::pin(async move { self.try_stop(reason).await.unwrap_or(false) })
    }
    fn try_stop<'a>(&'a self, reason: &'a str) -> LocalFuture<'a, tl::Res<bool>> {
        self.port.ensure_pump();
        let (runner, reason) = (self.runner.clone(), reason.to_string());
        Box::pin(async move { outcome(off_loop(move || runner.stop(&reason)).await) })
    }
    fn wait_task<'a>(&'a self, seconds: f64) -> LocalFuture<'a, bool> {
        Box::pin(async move {
            let until = io::monotonic() + seconds;
            while self.runner.task_running().unwrap_or(false) {
                if io::monotonic() >= until {
                    return false;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            true
        })
    }
    fn owner(&self) -> Value {
        self.runner.attrs().get("owner").map(|v| io::val_to_value(&v)).unwrap_or(Value::Null)
    }
    fn status(&self) -> Value {
        self.runner.status().map(|v| io::val_to_value(&v)).unwrap_or_else(|_| json!({"state": "idle"}))
    }
    fn start<'a>(&'a self, host: &'a Arc<Host>, auth: &'a Headers, window: &'a str, profile: &'a Value) -> LocalFuture<'a, (i64, Value)> {
        self.port.attach(host);
        self.port.ensure_pump();
        let runner = self.runner.clone();
        let (auth, owner, profile) = (io::value_to_val(&Value::Object(auth.clone())), s(window), io::value_to_val(profile));
        Box::pin(async move {
            match off_loop(move || runner.start(&auth, &owner, &profile)).await {
                Some(Ok((code, body))) => (code, io::val_to_value(&body)),
                // An exception in the handler: the connection's generic answer.
                _ => (502, json!({"detail": "Il modulo non ha raggiunto la chat."})),
            }
        })
    }
}

/// Rust equivalents of the verification tests that drive `Backend(task_loop)`: here the backend's
/// loop is the native task loop (a test host whose upstream is a script).
#[cfg(test)]
mod tests;
