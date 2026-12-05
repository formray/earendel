//! Port of `scripts/developer_api.py`: host-owned, bounded Node API execution over a retained
//! Workspace listener.
//!
//! "Only an admitted server.mjs exporting handleRequest(req,res) is executed. The application
//! owns endpoint logic; this immutable runner owns socket/lifetime and sandbox limits. No model
//! argv, network target, dependency installation or port."
//!
//! Python runs `_serve` as an asyncio program on its own thread; here it is a plain thread that
//! runs the sandbox probe, a source monitor thread and the blocking `Sandbox::execute`. Like
//! Python's API thread it holds the workspace lock only around its checks, never across the run.

use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use earendel_sandbox::exec::{CallbackError, Event, Outcome, Request};
use earendel_sandbox::ffi::INHERITED_BASE;
use earendel_sandbox::leases::LoopbackLease;
use earendel_sandbox::policy::{quote, Options, PyPath};
use earendel_sandbox::sessions::{probe_unlocked, SourceIdentity};
use earendel_sandbox::workspace::{Error as WsError, Row};
use earendel_sandbox::Workspace;
use serde_json::{json, Value};

use crate::developer_preview::client;
use crate::developer_preview::http::Reader;
use crate::developer_preview::SharedWorkspace;

/// `_STARTUP_SECONDS = 10`
pub const STARTUP_SECONDS: f64 = 10.0;
/// `_LIFETIME_SECONDS = 300`
pub const LIFETIME_SECONDS: f64 = 300.0;
/// `_RUNNER`: the immutable Node entrypoint (`node --input-type=module -e _RUNNER -- fd source
/// ready nonce`).
pub const RUNNER: &str = r#"
import http from 'node:http';
import fs from 'node:fs';
import {pathToFileURL} from 'node:url';
const [fd, source, ready, nonce] = process.argv.slice(1);
// Entrypoint arguments describe host capabilities, not application configuration.
process.argv = [process.execPath, source];
const module = await import(pathToFileURL(source).href);
if (typeof module.handleRequest !== 'function') process.exit(65);
const server = http.createServer(async (req,res) => {
  if(req.method==='GET' && req.url==='/_earendel/ready/'+nonce){
    res.writeHead(200,{'content-type':'text/plain','content-length':String(nonce.length)});
    res.end(nonce);return;
  }
  if (!req.url.startsWith('/api/') || req.url.includes('\\')) {
    res.writeHead(404); res.end(); return;
  }
  let input=0, output=0;
  const timer=setTimeout(() => { req.destroy(); res.destroy(); },2000);
  timer.unref(); res.once('close',()=>clearTimeout(timer));
  req.on('data', chunk => { input+=chunk.length; if(input>65536) req.destroy(); });
  const length=req.headers['content-length'];
  if(length && (!/^\d+$/.test(length) || Number(length)>65536)) {
    res.writeHead(413);res.end();return;
  }
  const write=res.write.bind(res), end=res.end.bind(res);
  const size=(chunk,encoding)=>chunk==null?0:Buffer.isBuffer(chunk)?chunk.length:Buffer.byteLength(String(chunk),encoding);
  res.write=(chunk,encoding,callback)=> {
    output+=size(chunk,encoding); if(output>1048576){res.destroy();return false;}
    return write(chunk,encoding,callback);
  };
  res.end=(chunk,encoding,callback)=> {
    output+=size(chunk,encoding); if(output>1048576){res.destroy();return res;}
    return end(chunk,encoding,callback);
  };
  try { await module.handleRequest(req,res); }
  catch { if(!res.headersSent){res.writeHead(500);res.end();}else res.destroy(); }
});
server.requestTimeout=2000;server.headersTimeout=2000;server.keepAliveTimeout=1;
server.maxHeadersCount=64;server.maxConnections=8;
server.listen({fd:Number(fd)},()=>{fs.writeSync(Number(ready),'READY\n');fs.closeSync(Number(ready));});
"#;

/// What `OwnedAPI` methods raise: `OwnedAPIError(code)` ("closed host API failure; never
/// forwards source paths/provider details"), or a `WorkspaceError`/`OSError` passed through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    Api(&'static str),
    Workspace(WsError),
}

impl ApiError {
    pub fn code(&self) -> String {
        match self {
            ApiError::Api(code) => (*code).to_owned(),
            ApiError::Workspace(error) => error.to_string(),
        }
    }
}

impl From<WsError> for ApiError {
    fn from(error: WsError) -> Self {
        ApiError::Workspace(error)
    }
}

/// The module limits Python tests patch (`_STARTUP_SECONDS`, `_LIFETIME_SECONDS`).
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub startup: f64,
    pub lifetime: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { startup: STARTUP_SECONDS, lifetime: LIFETIME_SECONDS }
    }
}

fn lock(workspace: &SharedWorkspace) -> MutexGuard<'_, Workspace> {
    workspace.lock().unwrap_or_else(|e| e.into_inner())
}

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// `self._process`: the spawned child and whether it was reaped (`returncode is not None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Process {
    pub pid: i32,
    pub exited: bool,
}

/// A settable flag with a timed wait (`threading.Event`).
#[derive(Default)]
struct Flag {
    set: Mutex<bool>,
    signal: Condvar,
}

impl Flag {
    fn set(&self) {
        *guard(&self.set) = true;
        self.signal.notify_all();
    }
    fn clear(&self) {
        *guard(&self.set) = false;
    }
    fn is_set(&self) -> bool {
        *guard(&self.set)
    }
    fn wait(&self, timeout: Duration) -> bool {
        let held = guard(&self.set);
        *self.signal.wait_timeout_while(held, timeout, |set| !*set).unwrap_or_else(|e| e.into_inner()).0
    }
}

/// The state shared with the API thread.
#[derive(Default)]
struct Run {
    stop: AtomicBool,
    /// `self._cancel` (the run's stop event, set by `_cancel_run` and the monitor).
    cancel: Mutex<Option<Event>>,
    finished: Flag,
    reason: Mutex<Option<String>>,
    process: Mutex<Option<Process>>,
    result: Mutex<Option<Outcome>>,
    lease: Mutex<Option<LoopbackLease>>,
    private: Mutex<Option<PathBuf>>,
    ready_writer: Mutex<Option<OwnedFd>>,
    rows: Mutex<Vec<Row>>,
    identities: Mutex<Vec<SourceIdentity>>,
    nonce: Mutex<String>,
    fingerprint: Mutex<Option<String>>,
    /// Allocation steps that fail on purpose (Rust tests of `_rollback_allocation`).
    #[cfg(test)]
    fail_at: Mutex<Option<&'static str>>,
}

impl Run {
    /// `_cancel_run()`
    fn cancel_run(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(cancel) = guard(&self.cancel).as_ref() {
            cancel.set();
        }
    }

    fn set_reason_if_unset(&self, reason: &str) {
        let mut held = guard(&self.reason);
        if held.is_none() {
            *held = Some(reason.to_owned());
        }
    }

    /// `_source_changed()`
    fn source_changed(&self, ws: &Workspace) -> bool {
        let rows = guard(&self.rows).clone();
        match ws.list_files() {
            Ok(current) if current == rows => match ws.source_identities(&rows) {
                Ok(identities) => identities != *guard(&self.identities),
                Err(_) => true,
            },
            _ => true,
        }
    }

    #[cfg(test)]
    fn fails(&self, step: &str) -> bool {
        guard(&self.fail_at).is_some_and(|s| s == step)
    }
    #[cfg(not(test))]
    fn fails(&self, _step: &str) -> bool {
        false
    }
}

#[derive(Default)]
struct State {
    thread: Option<(JoinHandle<()>, Arc<Flag>)>,
}

/// `OwnedAPI(workspace)`
pub struct OwnedApi {
    workspace: SharedWorkspace,
    run: Arc<Run>,
    /// `self._lock`
    state: Mutex<State>,
    /// `self._ready_reader` (start's own end of the readiness pipe).
    ready_reader: Mutex<Option<OwnedFd>>,
}

/// `uuid.uuid4().hex`
fn uuid_hex() -> String {
    earendel_sandbox::exec::uuid4_hex()
}

impl OwnedApi {
    pub fn new(workspace: SharedWorkspace) -> OwnedApi {
        OwnedApi { workspace, run: Arc::new(Run::default()), state: Mutex::new(State::default()), ready_reader: Mutex::new(None) }
    }

    fn thread_alive(state: &State) -> bool {
        state.thread.as_ref().is_some_and(|(_, done)| !done.is_set())
    }

    /// `busy`
    pub fn busy(&self) -> bool {
        Self::thread_alive(&guard(&self.state))
    }

    /// `lease`: the running server's capability, else `api_not_running`.
    pub fn lease(&self) -> Result<LoopbackLease, ApiError> {
        let lease = guard(&self.run.lease).clone();
        let running = guard(&self.run.process).is_some_and(|p| !p.exited);
        match lease {
            Some(lease) if self.busy() && !lease.revoked() && running => Ok(lease),
            _ => Err(ApiError::Api("api_not_running")),
        }
    }

    /// `self._process`
    pub fn process(&self) -> Option<Process> {
        *guard(&self.run.process)
    }

    /// `self._reason`
    pub fn reason(&self) -> Option<String> {
        guard(&self.run.reason).clone()
    }

    /// `self.result`
    pub fn result(&self) -> Option<Value> {
        guard(&self.run.result).as_ref().map(|r| {
            let mut value = json!({"ok": r.ok, "exit_code": r.exit_code, "stdout": r.stdout, "stderr": r.stderr, "timed_out": r.timed_out, "cancelled": r.cancelled});
            if let Some(reason) = r.reason {
                value["reason"] = json!(reason);
            }
            value
        })
    }

    /// `self.source_fingerprint`
    pub fn source_fingerprint(&self) -> Option<String> {
        guard(&self.run.fingerprint).clone()
    }

    /// `self._ready_reader is not None`, `self._ready_writer is not None`
    pub fn ready_descriptors(&self) -> (Option<i32>, Option<i32>) {
        let reader = guard(&self.ready_reader).as_ref().map(|fd| fd.as_raw_fd());
        let writer = guard(&self.run.ready_writer).as_ref().map(|fd| fd.as_raw_fd());
        (reader, writer)
    }

    /// `start()`: launch the sandboxed runner on a fresh lease and wait until it answers its
    /// readiness nonce; the lease of the running server.
    pub fn start(&self, limits: Limits) -> Result<LoopbackLease, ApiError> {
        {
            let mut state = guard(&self.state);
            let mut ws = lock(&self.workspace);
            if Self::thread_alive(&state) {
                return Err(ApiError::Api("api_busy"));
            }
            if ws.running() || ws.has_api_sessions() {
                return Err(ApiError::Api("workspace_busy"));
            }
            let present = |tool: &Option<String>| tool.as_deref().is_some_and(|t| !t.is_empty());
            if !cfg!(target_os = "macos") || !present(&ws.tools.sandbox_exec) {
                return Err(ApiError::Api("sandbox_unavailable"));
            }
            if !present(&ws.tools.node) {
                return Err(ApiError::Api("missing_node"));
            }
            let rows = ws.list_files()?;
            if !rows.iter().any(|row| row.path == "server.mjs") {
                return Err(ApiError::Api("api_entry_missing"));
            }
            *guard(&self.run.identities) = ws.source_identities(&rows)?;
            *guard(&self.run.fingerprint) = Some(crate::developer_preview::rows_fingerprint(&rows));
            *guard(&self.run.rows) = rows;
            *guard(&self.run.process) = None;
            *guard(&self.run.nonce) = uuid_hex();
            *guard(&self.run.lease) = None;
            *guard(&self.run.private) = None;
            if self.allocate(&mut state, &mut ws, limits).is_err() {
                state.thread = None;
                self.rollback_allocation(&ws);
                return Err(ApiError::Api("api_allocation_failed"));
            }
        }
        let outcome = self.await_ready(limits);
        let outcome = match outcome {
            Ok(lease) => Ok(lease),
            // `except BaseException: self.stop(); raise` (an error of stop() replaces it).
            Err(error) => Err(self.stop().err().unwrap_or(error)),
        };
        guard(&self.ready_reader).take();
        outcome
    }

    /// The `try` block of `start()` that allocates the private directory, the lease, the API
    /// session, the readiness pipe and the thread.
    fn allocate(&self, state: &mut State, ws: &mut Workspace, limits: Limits) -> Result<(), ()> {
        let run = &self.run;
        let relative = format!(".earendel-tmp/api-{}", uuid_hex());
        let private = PyPath::new(ws.root_text()).join(&relative).as_string();
        *guard(&run.private) = Some(PathBuf::from(&private));
        ws.mkdir_internal(&relative).map_err(|_| ())?;
        let lease = ws.lease_loopback_listener(false).map_err(|_| ())?;
        *guard(&run.lease) = Some(lease.clone());
        let cancel_target = Arc::downgrade(run);
        ws.register_api_session(
            lease.token(),
            Arc::new(move || {
                if let Some(run) = cancel_target.upgrade() {
                    run.cancel_run();
                }
            }),
        );
        if run.fails("pipe") {
            return Err(());
        }
        let (reader, writer) = rustix::pipe::pipe().map_err(|_| ())?;
        *guard(&self.ready_reader) = Some(reader);
        *guard(&run.ready_writer) = Some(writer);
        if run.fails("set_blocking") {
            return Err(());
        }
        if let Some(reader) = guard(&self.ready_reader).as_ref() {
            rustix::fs::fcntl_setfl(reader, rustix::fs::OFlags::NONBLOCK).map_err(|_| ())?;
        }
        run.stop.store(false, Ordering::SeqCst);
        run.finished.clear();
        *guard(&run.reason) = None;
        *guard(&run.result) = None;
        *guard(&run.cancel) = Some(Event::new());
        if run.fails("thread_start") {
            return Err(());
        }
        let done = Arc::new(Flag::default());
        let (thread_run, workspace, thread_done) = (run.clone(), self.workspace.clone(), done.clone());
        let handle = std::thread::Builder::new()
            .name("earendel-owned-api".into())
            .spawn(move || {
                run_thread(&workspace, &thread_run, limits);
                thread_done.set();
            })
            .map_err(|_| ())?;
        state.thread = Some((handle, done));
        Ok(())
    }

    /// `_rollback_allocation()`: called only before the thread started, so there is no child.
    fn rollback_allocation(&self, ws: &Workspace) {
        guard(&self.ready_reader).take();
        guard(&self.run.ready_writer).take();
        if let Some(lease) = guard(&self.run.lease).take() {
            ws.retire_lease(&lease);
        }
        if let Some(private) = guard(&self.run.private).take() {
            let _ = std::fs::remove_dir_all(private);
        }
    }

    /// The readiness wait of `start()`.
    fn await_ready(&self, limits: Limits) -> Result<LoopbackLease, ApiError> {
        let deadline = Instant::now() + Duration::try_from_secs_f64(limits.startup.max(0.0)).unwrap_or(Duration::ZERO);
        let mut payload: Vec<u8> = Vec::new();
        while Instant::now() < deadline && !self.run.finished.is_set() {
            let chunk = {
                let held = guard(&self.ready_reader);
                let Some(reader) = held.as_ref() else { break };
                let mut fds = [rustix::event::PollFd::new(reader, rustix::event::PollFlags::IN)];
                let timeout = rustix::event::Timespec { tv_sec: 0, tv_nsec: 50_000_000 };
                match rustix::event::poll(&mut fds, Some(&timeout)) {
                    Ok(n) if n > 0 => {
                        let mut buffer = [0u8; 32];
                        match rustix::io::read(reader, &mut buffer) {
                            Ok(count) => Some(buffer[..count].to_vec()),
                            Err(rustix::io::Errno::AGAIN) | Err(rustix::io::Errno::INTR) => continue,
                            Err(_) => return Err(ApiError::Workspace(WsError::Os(libc::EIO))),
                        }
                    }
                    Ok(_) | Err(rustix::io::Errno::INTR) => None,
                    Err(_) => return Err(ApiError::Workspace(WsError::Os(libc::EIO))),
                }
            };
            let Some(chunk) = chunk else { continue };
            payload.extend_from_slice(&chunk);
            if payload == b"READY\n" {
                self.check_readiness(deadline)?;
                let ws = lock(&self.workspace);
                if self.run.source_changed(&ws) || self.run.stop.load(Ordering::SeqCst) {
                    return Err(ApiError::Api("api_source_changed"));
                }
                drop(ws);
                return self.lease();
            }
            if chunk.is_empty() || payload.len() > 32 {
                break;
            }
        }
        let reason = self.reason().unwrap_or_else(|| if self.run.finished.is_set() { "api_startup_failed" } else { "api_startup_timeout" }.to_owned());
        Err(ApiError::Api(static_reason(&reason)))
    }

    /// `GET /_earendel/ready/<nonce>` must answer 200 with exactly the nonce. The probe may take what
    /// is left of the startup limit: a server that wrote `READY` is listening, and on a loaded Mac a
    /// sandboxed Node can take more than a second to answer (the Python port capped it at 1 s, so a
    /// healthy server failed to start).
    fn check_readiness(&self, deadline: Instant) -> Result<(), ApiError> {
        let lease = guard(&self.run.lease).clone().ok_or(ApiError::Api("api_startup_failed"))?;
        let (host, port) = lease.endpoint();
        let remaining = deadline.saturating_duration_since(Instant::now()).as_secs_f64();
        let timeout = Duration::from_secs_f64(remaining.max(0.01));
        let nonce = guard(&self.run.nonce).clone();
        let failed = ApiError::Api("api_startup_failed");
        let socket = client::connect(&host, port, timeout).map_err(|_| failed.clone())?;
        let exchange = (|| -> Result<bool, client::ClientError> {
            client::send_request(&socket, &host, port, "GET", &format!("/_earendel/ready/{nonce}"), &[], None)?;
            let mut reader = Reader::new(socket.clone());
            let mut response = client::read_response(&mut reader, "GET")?;
            Ok(response.status == 200 && response.read(&mut reader, 33)? == nonce.as_bytes())
        })();
        match exchange {
            Ok(true) => Ok(()),
            // `ValueError` is not among the caught `(OSError, HTTPException)`.
            Err(client::ClientError::Value(_)) => Err(ApiError::Workspace(WsError::Value)),
            _ => Err(failed),
        }
    }

    /// `stop()`: cancel the run and wait for its thread (it kills and reaps the process group
    /// before releasing the capability and the private files).
    pub fn stop(&self) -> Result<(), ApiError> {
        let mut state = guard(&self.state);
        self.run.cancel_run();
        if let Some((_, done)) = state.thread.as_ref() {
            if !done.wait(Duration::from_secs(12)) {
                return Err(ApiError::Api("api_stop_pending"));
            }
        }
        if guard(&self.run.process).is_some_and(|p| !p.exited) {
            return Err(ApiError::Api("api_stop_pending"));
        }
        if let Some((handle, _)) = state.thread.take() {
            let _ = handle.join();
        }
        Ok(())
    }
}

impl Drop for OwnedApi {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// The closed reasons `_reason` takes, as `'static` codes.
fn static_reason(reason: &str) -> &'static str {
    [
        "api_startup_failed",
        "api_startup_timeout",
        "api_source_changed",
        "api_capability_revoked",
        "api_lifetime_expired",
        "api_process_exited",
        "api_execution_failed",
        "sandbox_probe_failed",
    ]
    .into_iter()
    .find(|known| *known == reason)
    .unwrap_or("api_startup_failed")
}

/// `_run()`: the API thread.
fn run_thread(workspace: &SharedWorkspace, run: &Arc<Run>, limits: Limits) {
    let served = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(workspace, run, limits)));
    if !matches!(served, Ok(Ok(()))) {
        run.set_reason_if_unset("api_execution_failed");
    }
    {
        let ws = lock(workspace);
        if let Some(lease) = guard(&run.lease).clone() {
            ws.retire_lease(&lease);
        }
    }
    guard(&run.ready_writer).take();
    if let Some(private) = guard(&run.private).clone() {
        let _ = std::fs::remove_dir_all(private);
    }
    run.finished.set();
}

/// `_serve()`: probe, policy, source monitor, then the runner under `sandbox-exec`. `Err` is an
/// exception escaping (Python: `api_execution_failed`).
fn serve(workspace: &SharedWorkspace, run: &Arc<Run>, limits: Limits) -> Result<(), ()> {
    let cancel = guard(&run.cancel).clone().ok_or(())?;
    if run.stop.load(Ordering::SeqCst) {
        cancel.set();
    }
    let private = guard(&run.private).clone().ok_or(())?;
    let lease = guard(&run.lease).clone().ok_or(())?;
    // Existing real canaries verify outside-file/external/fork denial.
    if !probe_unlocked(|| lock(workspace), &private, true, false).map_err(|_| ())? {
        run.set_reason_if_unset("sandbox_probe_failed");
        return Ok(());
    }
    if run.stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let (sandbox, root) = {
        let ws = lock(workspace);
        (ws.sandbox_snapshot(), PyPath::new(ws.root_text()))
    };
    let private_text = PyPath::new(&private.to_string_lossy()).as_string();
    let mut policy = sandbox.policy(&private, &Options { loopback: true, ..Options::default() }).map_err(|_| ())?;
    // Runtime sources and host receipts stay read-only/inaccessible. Private HOME/TMP writes
    // remain available without granting other project data.
    policy += &format!("\n(deny file-write* (subpath {}))", quote(&root.as_string()));
    policy += &format!("\n(allow file-write* (subpath {}))", quote(&private_text));
    policy += &format!("\n(deny file-read* (subpath {}))", quote(&root.join(".earendel").as_string()));
    policy += &format!("\n(deny file-read* (subpath {}))", quote(&root.join("build").as_string()));
    policy += &format!("\n(deny file-read* (subpath {}))", quote(&root.join(".earendel-tmp").as_string()));
    policy += &format!("\n(allow file-read* (subpath {}))", quote(&private_text));
    // monitor(): every 0.1 s, a changed source or a revoked capability ends the run.
    let monitor_done = Arc::new(Flag::default());
    let monitor = {
        let (workspace, run, cancel, lease, done) = (workspace.clone(), run.clone(), cancel.clone(), lease.clone(), monitor_done.clone());
        std::thread::spawn(move || {
            while !cancel.is_set() {
                if done.wait(Duration::from_millis(100)) {
                    return;
                }
                let (changed, revoked) = {
                    let ws = lock(&workspace);
                    (run.source_changed(&ws), lease.revoked())
                };
                if changed || revoked {
                    *guard(&run.reason) = Some(if changed { "api_source_changed" } else { "api_capability_revoked" }.to_owned());
                    cancel.set();
                }
            }
        })
    };
    let node = sandbox.host.tools.node.clone().unwrap_or_default();
    let nonce = guard(&run.nonce).clone();
    let writer_fd = guard(&run.ready_writer).as_ref().map(|fd| fd.as_raw_fd()).unwrap_or(-1);
    // Pass the retained listener directly. The host never relinquishes or rebinds its paired
    // IPv4/IPv6 reservation while the child runs.
    let executed = lease.with_listener(|listener| {
        let listener_fd = listener.as_raw_fd();
        let argv = vec![
            node.clone(),
            "--input-type=module".into(),
            "-e".into(),
            RUNNER.into(),
            "--".into(),
            // The child has the passed descriptors as 3 and 4 (`inherited_fds` order).
            INHERITED_BASE.to_string(),
            root.join("server.mjs").as_string(),
            (INHERITED_BASE + 1).to_string(),
            nonce.clone(),
        ];
        let mut request = Request::new(argv, policy.clone(), &private, limits.lifetime);
        request.cancel = vec![cancel.clone()];
        request.inherited_fds = vec![listener_fd, writer_fd];
        let spawned_run = run.clone();
        request.on_spawn = Some(Box::new(move |pid| {
            *guard(&spawned_run.process) = Some(Process { pid, exited: false });
            guard(&spawned_run.ready_writer).take();
            Ok::<(), CallbackError>(())
        }));
        sandbox.execute(request)
    });
    let outcome = match executed {
        Some(Ok(outcome)) => Some(outcome),
        _ => None,
    };
    if let Some(process) = guard(&run.process).as_mut() {
        process.exited = true;
    }
    monitor_done.set();
    let _ = monitor.join();
    let outcome = outcome.ok_or(())?;
    let timed_out = outcome.timed_out;
    *guard(&run.result) = Some(outcome);
    if !run.stop.load(Ordering::SeqCst) && guard(&run.reason).is_none() {
        *guard(&run.reason) = Some(if timed_out { "api_lifetime_expired" } else { "api_process_exited" }.to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
