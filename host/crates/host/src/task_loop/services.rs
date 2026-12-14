//! The modules `task_loop` calls, behind traits: the Python names they replace are on each
//! method. Native implementations are here for what the host crate already has; the developer
//! runtime (being ported), the verification runner and the skill pins (crates that depend on
//! this one) are plugged in by the binary.
//!
//! Tests replace any of them, as the Python tests use `patch.object`.

use super::state::{Host, LocalFuture, TraceRef, TurnRef};
use super::view::{auth_from, Headers};
use super::{Fail, Res};
use earendel_core::py::{get, truthy};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

// ---------------------------------------------------------------------------------------------
// The client connection's writer

/// `writer`: the client connection (or a buffer: the verification sink, tests).
#[derive(Clone)]
pub struct Writer(Arc<tokio::sync::Mutex<Sink>>, Arc<std::sync::Mutex<Option<String>>>);

pub enum Sink {
    Tcp(tokio::net::tcp::OwnedWriteHalf),
    Buffer(Vec<u8>),
}

impl Writer {
    pub fn tcp(half: tokio::net::tcp::OwnedWriteHalf) -> Writer {
        Writer(Arc::new(tokio::sync::Mutex::new(Sink::Tcp(half))), Arc::default())
    }
    pub fn buffer() -> Writer {
        Writer(Arc::new(tokio::sync::Mutex::new(Sink::Buffer(Vec::new()))), Arc::default())
    }
    /// The reply's head, whichever route writes it, names `origin` as allowed (CORS for the shell's
    /// web view on the host's own routes).
    pub fn allow_origin(&self, origin: &str) {
        *self.1.lock().unwrap_or_else(|e| e.into_inner()) = Some(origin.to_string());
    }
    /// `writer.write(data); await writer.drain()`
    pub async fn write(&self, data: &[u8]) -> Res<()> {
        let origin = self.1.lock().unwrap_or_else(|e| e.into_inner()).take();
        let with_origin = origin.and_then(|origin| allowing(data, &origin));
        let data = with_origin.as_deref().unwrap_or(data);
        let mut sink = self.0.lock().await;
        match &mut *sink {
            Sink::Tcp(half) => half.write_all(data).await.map_err(|e| Fail::from_io(&e)),
            Sink::Buffer(b) => {
                b.extend_from_slice(data);
                Ok(())
            }
        }
    }
    /// The same from a blocking thread.
    pub fn write_blocking(&self, handle: &tokio::runtime::Handle, data: &[u8]) -> Res<()> {
        handle.block_on(self.write(data))
    }
    /// What a buffer writer received.
    pub async fn written(&self) -> Vec<u8> {
        match &*self.0.lock().await {
            Sink::Buffer(b) => b.clone(),
            Sink::Tcp(_) => Vec::new(),
        }
    }
    pub fn inner(&self) -> &Arc<tokio::sync::Mutex<Sink>> {
        &self.0
    }
    /// `writer.close()`: the write side ends (the connection closes when the reader goes too).
    pub async fn close(&self) {
        if let Sink::Tcp(half) = &mut *self.0.lock().await {
            let _ = half.shutdown().await;
        }
    }
}

/// `head` with `Access-Control-Allow-Origin` after its status line (None: not a reply's head).
fn allowing(head: &[u8], origin: &str) -> Option<Vec<u8>> {
    if !head.starts_with(b"HTTP/") {
        return None;
    }
    let end = head.windows(2).position(|w| w == b"\r\n")? + 2;
    let mut out = Vec::with_capacity(head.len() + origin.len() + 48);
    out.extend_from_slice(&head[..end]);
    out.extend_from_slice(format!("Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\n").as_bytes());
    out.extend_from_slice(&head[end..]);
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Traits

/// `developer_runtime` as task_loop calls it.
pub trait DeveloperRuntime: Send + Sync {
    /// `await developer_runtime.pending_clarification(loop, body, headers)`
    fn pending_clarification<'a>(&'a self, host: &'a Arc<Host>, body: &'a Value, headers: &'a Headers) -> LocalFuture<'a, Res<Option<Value>>>;
    /// `await developer_runtime.dispatch(loop, writer, body, headers, trace)`: handled or not.
    fn dispatch<'a>(&'a self, host: &'a Arc<Host>, writer: &'a Writer, body: &'a Value, headers: &'a Headers, trace: &'a TraceRef)
        -> LocalFuture<'a, Res<bool>>;
    /// Admit a file turn using its current owner and normal project authorization.
    fn adopt_file_turn<'a>(&'a self, _host: &'a Arc<Host>, _turn: &'a TurnRef, _body: &'a Value,
                           _headers: &'a Headers, _trace: &'a TraceRef) -> LocalFuture<'a, super::Res<bool>> {
        Box::pin(async { Ok(false) })
    }
    /// `await developer_runtime.stop_owned(turn)`
    fn stop_owned<'a>(&'a self, host: &'a Arc<Host>, turn: &'a TurnRef) -> LocalFuture<'a, Res<bool>>;
    /// `clean_job_progress(turn['developer_job'].progress_snapshot(now=now))`, when there is a job.
    fn progress(&self, turn: &TurnRef, now: f64) -> Option<Value> {
        let _ = (turn, now);
        None
    }
    /// The running job's `request`, `brief`, `plan`, `acceptance_contract` and `checker_verdict`, for the
    /// status stack (`workspace::stack_payload`); `None` without a native job.
    fn job_view(&self, turn: &TurnRef) -> Option<Value> {
        let _ = turn;
        None
    }
    /// The running job's live tree for the Agenti panel (`workspace` agents routes).
    fn board(&self, turn: &TurnRef) -> Option<Arc<earendel_job::agent_board::Board>> {
        let _ = turn;
        None
    }
    /// The person's message in a running job's chat goes to the job's next model turn; false while
    /// the turn has no job yet (or the job takes no messages).
    fn correct(&self, turn: &TurnRef, text: &str) -> bool {
        let _ = (turn, text);
        false
    }
}

/// `portable_verification.Runner` as task_loop calls it (`verification_runner()`).
pub trait Verification: Send + Sync {
    /// The task module this runner serves (`Backend(sys.modules[__name__])`), once it exists.
    fn attach(&self, host: &Arc<Host>) {
        let _ = host;
    }
    /// `runner.backend.unsafe`
    fn unsafe_backend(&self) -> bool;
    /// `await runner.backend.stop()`
    fn backend_stop<'a>(&'a self) -> LocalFuture<'a, bool>;
    /// The same, with the exception Python lets reach the handler (then answered 502).
    fn try_backend_stop<'a>(&'a self) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async move { Ok(self.backend_stop().await) })
    }
    /// `runner.busy`
    fn busy(&self) -> bool;
    /// `await runner.stop(reason)`
    fn stop<'a>(&'a self, reason: &'a str) -> LocalFuture<'a, bool>;
    /// The same, with the exception Python lets reach the handler (then answered 502).
    fn try_stop<'a>(&'a self, reason: &'a str) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async move { Ok(self.stop(reason).await) })
    }
    /// `await asyncio.wait_for(asyncio.shield(runner.task), seconds)` when there is a task:
    /// `false` when it timed out.
    fn wait_task<'a>(&'a self, seconds: f64) -> LocalFuture<'a, bool>;
    /// `runner.owner`
    fn owner(&self) -> Value;
    /// `runner.status()`
    fn status(&self) -> Value;
    /// `await runner.start(auth, window, profile)`
    fn start<'a>(&'a self, host: &'a Arc<Host>, auth: &'a Headers, window: &'a str, profile: &'a Value) -> LocalFuture<'a, (i64, Value)>;
}

/// What `skill_readiness` reads from `pin-chat-models.py`.
pub trait SkillPins: Send + Sync {
    fn chat_models(&self) -> Vec<String>;
    /// `pins.file_tool_source()`
    fn file_tool_source(&self) -> Res<String>;
    /// `pins.budget_source()`
    fn budget_source(&self) -> Res<String>;
    /// `pins.model_body(model, True, True)['meta']['builtinTools']`
    fn builtin_tools(&self, model: &str) -> Res<Value>;
}

/// `chat_commands.dispatch` and `chat_commands.stop`.
pub trait Commands: Send + Sync {
    fn dispatch<'a>(&'a self, host: &'a Arc<Host>, writer: &'a Writer, body: &'a Value, headers: &'a Headers, trace: &'a TraceRef, route: &'a Value)
        -> LocalFuture<'a, Res<bool>>;
    fn stop<'a>(&'a self, host: &'a Arc<Host>, turn: &'a TurnRef) -> LocalFuture<'a, Res<bool>>;
}

/// `developer_sessions` as task_loop calls it.
pub trait Sessions: Send + Sync {
    /// `sessions().prepare()` (startup, in a thread)
    fn prepare(&self) -> Res<()>;
    /// `sessions().stop_window(window_id)` (in a thread)
    fn stop_window(&self, window: &str) -> Res<()>;
    /// The same, limited to the previews of `user` when given (`POST /earendel/stop`).
    fn stop_window_of(&self, window: &str, user: Option<&str>) -> Res<()> {
        let _ = user;
        self.stop_window(window)
    }
    /// `sessions().stop_all()`
    fn stop_all(&self) -> Res<()>;
    /// `await developer_sessions.handle_control(loop, reader, writer, method, route, headers, rest)`
    fn handle_control<'a>(&'a self, host: &'a Arc<Host>, io: ControlIo) -> LocalFuture<'a, Res<()>>;
}

/// The connection's reader, shared with a blocking adapter while a route runs.
pub type Reader = Arc<tokio::sync::Mutex<tokio::net::tcp::OwnedReadHalf>>;

/// The request a control route reads: method, route, headers, and the body's reader.
pub struct ControlIo {
    pub reader: Reader,
    pub writer: Writer,
    pub method: String,
    pub route: String,
    pub headers: Headers,
    pub rest: Vec<u8>,
}

/// `heavy_model.status(details)` (in a thread).
pub trait HeavyStatus: Send + Sync {
    fn installed(&self) -> Res<Value>;
    fn status(&self, details: bool) -> Res<Value>;
    /// The models Ollama holds in memory (`/api/ps`), `None` when it does not answer.
    fn resident(&self) -> Option<Vec<String>> {
        None
    }
    /// The embedded engine's `GET /earendel/downloads`; `None` with Ollama or no answer.
    fn downloads(&self) -> Option<Value> {
        None
    }
    /// `POST /earendel/downloads/pause|resume` on the engine: `{"paused": bool}`, `None` without it.
    fn pause_downloads(&self, _pause: bool) -> Option<Value> {
        None
    }
    /// The engine's cloud gate (`GET /earendel/cloud`) with the choices of `account` (the account
    /// key, see `cloud_gate::account_key`); `None` without it.
    fn cloud(&self, _account: Option<&str>) -> Option<Value> {
        None
    }
}

/// `chat_agent.route_request(body, project_mode, history)` (in a thread).
pub trait RouteModel: Send + Sync {
    fn route_request(&self, host: &Host, body: &mut Value, project_mode: bool, history: Option<&Value>) -> Res<Option<Value>>;
}

/// `diagnostics.sample(model)` (in a thread).
pub trait Sampler: Send + Sync {
    fn sample(&self, model: &str) -> Value;
}

/// `subprocess.Popen([python, resident_model.py, "note", model])`: remember the chat model.
pub trait Resident: Send + Sync {
    fn note(&self, model: &str) -> Res<()>;
    /// The chat model the person last used, when known.
    fn remembered(&self) -> Option<String> {
        None
    }
}

pub struct Services {
    pub runtime: Box<dyn DeveloperRuntime>,
    pub verification: Box<dyn Verification>,
    pub pins: Box<dyn SkillPins>,
    pub commands: Box<dyn Commands>,
    pub sessions: Box<dyn Sessions>,
    pub heavy: Box<dyn HeavyStatus>,
    pub route_model: Box<dyn RouteModel>,
    pub sampler: Box<dyn Sampler>,
    pub resident: Box<dyn Resident>,
}

// ---------------------------------------------------------------------------------------------
// Native implementations available in this crate

/// `heavy_model.MODEL`
pub fn heavy_model_name() -> &'static str {
    crate::heavy_model::MODEL
}

/// `heavy_model.status` on the native I/O.
pub struct NativeHeavy;

impl NativeHeavy {
    fn with<T>(f: impl FnOnce(&crate::heavy_model::Heavy) -> crate::resident_model::io::PyResult<T>) -> Res<T> {
        use crate::resident_model::{io::Overrides, Config, Native, Resident};
        let over = Overrides::none();
        let cfg = Config::from_env().map_err(super::fail_of_exc)?;
        let heavy = crate::heavy_model::Heavy {
            resident: Resident { cfg, sys: &Native, over: &over },
            model: crate::heavy_model::MODEL.to_string(),
            manifest_url: crate::heavy_model::MANIFEST_URL.to_string(),
            reserve_bytes: crate::heavy_model::RESERVE_BYTES,
        };
        f(&heavy).map_err(super::fail_of_exc)
    }
}

impl NativeHeavy {
    pub(crate) fn downloads_for_job(model: Option<&str>) -> Option<Value> {
        NativeHeavy::with(|h| {
            let mut address = format!("{}/earendel/downloads", h.resident.cfg.ollama_url);
            if let Some(model) = model {
                let query = url::form_urlencoded::Serializer::new(String::new()).append_pair("job_model", model).finish();
                address.push('?');
                address.push_str(&query);
            }
            let request = crate::resident_model::io::HttpRequest::get(address, 2.0);
            let raw = h.resident.sys.urlopen(&request)?;
            Ok(serde_json::from_slice::<Value>(&raw).ok())
        })
        .ok()
        .flatten()
    }
    /// `heavy_model.inventory()`: name → item.
    pub fn inventory() -> Res<Vec<(Value, Value)>> {
        NativeHeavy::with(|h| h.inventory()).map(|items| items.into_iter().map(|(k, v)| (k, crate::resident_model::io::val_to_value(&v))).collect())
    }
}

impl HeavyStatus for NativeHeavy {
    fn installed(&self) -> Res<Value> {
        NativeHeavy::with(|h| h.status(false)).map(|v| get(&v, "installed").clone())
    }
    fn status(&self, details: bool) -> Res<Value> {
        NativeHeavy::with(|h| h.status(details))
    }
    fn resident(&self) -> Option<Vec<String>> {
        let names = NativeHeavy::with(|h| h.resident.loaded_names()).ok()?;
        Some(names.iter().map(earendel_core::py::py_str).collect())
    }
    fn downloads(&self) -> Option<Value> {
        Self::downloads_for_job(None)
    }
    fn cloud(&self, account: Option<&str>) -> Option<Value> {
        crate::cloud_gate::bar_state(account)
    }
    fn pause_downloads(&self, pause: bool) -> Option<Value> {
        NativeHeavy::with(|h| {
            let request = crate::resident_model::io::HttpRequest {
                url: format!("{}/earendel/downloads/{}", h.resident.cfg.ollama_url, if pause { "pause" } else { "resume" }),
                method: Some("POST".into()),
                data: Some(b"{}".to_vec()),
                headers: vec![("Content-Type".into(), "application/json".into())],
                timeout: Some(5.0),
                as_request: false,
                read_limit: None,
            };
            let raw = h.resident.sys.urlopen(&request)?;
            Ok(serde_json::from_slice::<Value>(&raw).ok())
        })
        .ok()
        .flatten()
    }
}

/// `chat_agent.route_request` asking the local model over HTTP (`OLLAMA_URL`).
pub struct NativeRouteModel;

impl RouteModel for NativeRouteModel {
    fn route_request(&self, host: &Host, body: &mut Value, project_mode: bool, history: Option<&Value>) -> Res<Option<Value>> {
        let url = crate::chat_agent::ollama_url();
        // Test isolation: never the live Ollama (port 1 refuses: the route is "unavailable").
        let port = earendel_job::job_runner::Endpoint::parse(&url).map(|e| e.port).ok();
        let url = if port.is_some_and(crate::resident_model::io::refuse_live_ollama) { "http://127.0.0.1:1".to_string() } else { url };
        // While a job runs the routing model may be out of memory; the route still asks the engine,
        // which answers in turn or with the model it holds (founder, 2026-11-29: routed by its words
        // alone while a job ran, a request to make a PDF went down the chat path in 1 ms, «the model
        // did not choose in time»). A busy engine is waited for (chat_agent::first_action_busy).
        let turn = body["assistant_message_id"].as_str().filter(|id| !id.is_empty()).or_else(|| body["id"].as_str());
        let mut stream = crate::chat_agent::OllamaHttp::new(&url).probing_router().for_turn(turn);
        let file = super::state::lock(&host.routes_file).clone();
        let mut routes = host.routes();
        let result = crate::chat_agent::route_request(body, project_mode, history, None, &mut routes, file.as_deref(), &mut stream);
        *super::state::lock(&host.routes) = routes;
        result.map_err(|e| {
            if e.kind == "RoutingUnavailable" { Fail::new("RoutingUnavailable", e.message) } else { Fail::value(format!("{e:?}")) }
        })
    }
}

/// `diagnostics.sample` (loopback reads of Ollama).
pub struct NativeSampler {
    pub seams: Box<dyn crate::runtime_diagnostics::Seams + Send + Sync>,
}

impl Sampler for NativeSampler {
    fn sample(&self, model: &str) -> Value {
        let model = earendel_data::pyjson::Val::Str(model.to_string());
        match crate::runtime_diagnostics::sample(&model, self.seams.as_ref()) {
            Ok(pairs) => crate::resident_model::io::val_to_value(&earendel_data::pyjson::Val::Dict(pairs)),
            Err(_) => json!({}),
        }
    }
}

/// `resident_model.py note MODEL` in a detached thread (Python starts a process for it).
pub struct NativeResident;

impl Resident for NativeResident {
    fn remembered(&self) -> Option<String> {
        crate::resident_model::remembered_model()
    }

    fn note(&self, model: &str) -> Res<()> {
        let model = model.to_string();
        std::thread::Builder::new()
            .name("earendel-resident-note".into())
            .spawn(move || {
                let _ = crate::resident_model::main(&["note".to_string(), model]);
            })
            .map(|_| ())
            .map_err(|e| Fail::from_io(&e))
    }
}

/// No developer runtime in this process yet: `pending_clarification` is ported here (it reads
/// only the account's job records), `dispatch` keeps the ordinary-chat gate of
/// `developer_runtime.dispatch` and refuses a project request it cannot run.
pub struct NoRuntime;

/// `developer_runtime.pending_clarification` (host records only; no model, no keywords).
pub async fn pending_clarification(host: &Arc<Host>, body: &Value, headers: &Headers) -> Res<Option<Value>> {
    let direct = get(body, "user_message");
    let parent = if super::view::is_dict(direct) { get(direct, "parentId").clone() } else { Value::Null };
    let auth = auth_from(headers);
    let parent = match parent.as_str() {
        Some(p) if !p.is_empty() && !auth.is_empty() && truthy(get(body, "chat_id")) => p.to_string(),
        _ => return Ok(None),
    };
    let user_id = match host.exchange("GET", "/api/v1/auths/", &auth, None, 3.0).await {
        Ok(ex) if ex.status == 200 => match super::view::loads_bytes(&ex.payload) {
            Ok(v) if super::view::is_dict(&v) => get(&v, "id").clone(),
            Ok(v) => return Err(Fail::new("AttributeError", format!("'{}' object has no attribute 'get'", earendel_core::developer_context::pyobj::type_name(&v)))),
            Err(e) if e.is("ValueError") => return Ok(None),
            Err(e) => return Err(e),
        },
        Ok(_) => Value::Null,
        Err(e) if e.is_any(&["OSError", "ValueError", "TimeoutError"]) => return Ok(None),
        Err(e) => return Err(e),
    };
    let Some(user_id) = user_id.as_str() else { return Ok(None) };
    let base = projects_dir();
    let path = base
        .join(&pycompat::text::sha256_hex(user_id.as_bytes())[..24])
        .join(".earendel-jobs")
        .join(format!("{}.json", pycompat::text::sha256_hex(parent.as_bytes())));
    let receipt = tokio::task::spawn_blocking(move || -> Option<Value> {
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > 1024 * 1024 {
            return None;
        }
        super::view::loads_bytes(&std::fs::read(&path).ok()?).ok()
    })
    .await
    .ok()
    .flatten();
    let Some(receipt) = receipt else { return Ok(None) };
    if !super::view::is_dict(&receipt)
        || get(&receipt, "state").as_str() != Some("needs_clarification")
        || !crate::resident_model::py_eq(get(&receipt, "chat_id"), get(body, "chat_id"))
        || !get(&receipt, "request").is_string()
        || !get(&receipt, "runtime").as_str().is_some_and(earendel_core::developer_intent::known_runtime)
    {
        return Ok(None);
    }
    Ok(Some(receipt))
}

/// `EARENDEL_PROJECTS_DIR` or `Projects` in the support folder.
pub fn projects_dir() -> std::path::PathBuf {
    let dir = match std::env::var_os("EARENDEL_PROJECTS_DIR") {
        Some(p) => std::path::PathBuf::from(p),
        None => crate::resident_model::io::support_dir().join("Projects"),
    };
    // Test isolation: the routes file and job records under it are never the founder's.
    crate::resident_model::io::guard_support(&dir);
    dir
}

/// `developer_runtime.project_request(body)`: `rea_request(body) or developer_request(body)`.
pub fn project_request(body: &Value, routes: &earendel_core::developer_intent::Routes) -> Value {
    if let Some(rea) = earendel_core::rea_intent::rea_request(body) {
        if truthy(&rea) {
            return rea;
        }
    }
    earendel_core::developer_intent::developer_request(body, true, routes).unwrap_or(Value::Null)
}

/// `str(direct.get('content') or '')`
fn content_text(v: &Value) -> String {
    if truthy(v) {
        super::view::py_str(v)
    } else {
        String::new()
    }
}

/// `developer_runtime.project_continuation(text)`
pub fn project_continuation(text: &Value) -> bool {
    let intent = earendel_core::developer_intent::normalize_developer_intent(text);
    let continuation = pycompat::pyre!(
        r"(?:puoi\s+|per favore\s+)?(?:ok|s[iì]|vai|procedi|continua|metti|salva|compila|avvia|esegui|lancia|modific\w*|aggiorn\w*|corregg\w*|ripar\w*|aggiung\w*)\b",
        pycompat::re::I
    );
    let creation = pycompat::pyre!(
        r"(?:(?:ok|s[iì]|bene)[,!. ]*)?(?:puoi\s+|per favore\s+)?(?:crea\w*|costruisc\w*|genera\w*|realizz\w*|svilupp\w*|implement\w*|create|make|develop)\b",
        pycompat::re::I
    );
    continuation.match_(&intent).is_some() && creation.match_(&intent).is_none()
}

impl DeveloperRuntime for NoRuntime {
    fn pending_clarification<'a>(&'a self, host: &'a Arc<Host>, body: &'a Value, headers: &'a Headers) -> LocalFuture<'a, Res<Option<Value>>> {
        Box::pin(pending_clarification(host, body, headers))
    }
    fn dispatch<'a>(&'a self, host: &'a Arc<Host>, writer: &'a Writer, body: &'a Value, headers: &'a Headers, _trace: &'a TraceRef)
        -> LocalFuture<'a, Res<bool>> {
        Box::pin(async move {
            let routes = host.routes();
            let initial = project_request(body, &routes);
            let direct = get(body, "user_message");
            let followup = super::view::is_dict(direct)
                && truthy(get(body, "chat_id"))
                && truthy(get(direct, "parentId"))
                && project_continuation(&json!(content_text(get(direct, "content"))));
            if initial.is_null() && !followup {
                return Ok(false);
            }
            // The refusals `dispatch` gives before any host effect.
            let auth = auth_from(headers);
            let window = super::view::header(headers, super::WINDOW_HEADER).to_string();
            let first = get(body, "assistant_message_id");
            let message_id = if truthy(first) { first } else { get(body, "id") };
            let window_ok = window.chars().count() == 36 && window.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
            if auth.is_empty() || !window_ok || !message_id.as_str().is_some_and(|m| !m.is_empty()) {
                let detail = json!({"detail": crate::language::tr("Accesso e finestra Earendel richiesti per lavorare sul progetto.")});
                writer.write(&super::http::reply_json(403, &String::from_utf8_lossy(&super::view::dumps(&detail)))).await?;
                return Ok(true);
            }
            if initial.is_null() {
                // A continuation continues a project only through this account's job records,
                // which only the developer runtime writes: without it the turn is ordinary chat.
                return Ok(false);
            }
            let reply = super::http::reply_json(503, &String::from_utf8_lossy(&super::view::dumps(&json!({
                "reason": "developer_runtime_unavailable",
                "detail": crate::language::tr("Il lavoro sui progetti non è ancora disponibile in questo modulo."),
            }))));
            writer.write(&reply).await?;
            Ok(true)
        })
    }
    fn stop_owned<'a>(&'a self, _host: &'a Arc<Host>, _turn: &'a TurnRef) -> LocalFuture<'a, Res<bool>> {
        Box::pin(async { Ok(false) })
    }
}

/// A runner that never ran: `{'state': 'idle'}`; starting needs the verification backend.
pub struct IdleVerification;

impl Verification for IdleVerification {
    fn unsafe_backend(&self) -> bool {
        false
    }
    fn backend_stop<'a>(&'a self) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn busy(&self) -> bool {
        false
    }
    fn stop<'a>(&'a self, _reason: &'a str) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn wait_task<'a>(&'a self, _seconds: f64) -> LocalFuture<'a, bool> {
        Box::pin(async { true })
    }
    fn owner(&self) -> Value {
        Value::Null
    }
    fn status(&self) -> Value {
        json!({"state": "idle"})
    }
    fn start<'a>(&'a self, host: &'a Arc<Host>, _auth: &'a Headers, _window: &'a str, profile: &'a Value) -> LocalFuture<'a, (i64, Value)> {
        Box::pin(async move {
            // Runner.start's checks before any run state; the run itself needs the backend.
            if !profile.is_null() && !matches!(profile.as_str(), Some("quick" | "extended")) {
                return (400, json!({"reason": "invalid_profile"}));
            }
            if host.active_values().iter().any(|t| super::state::turn_busy(Some(t))) {
                return (409, json!({"reason": "runtime_busy"}));
            }
            (503, json!({"reason": "verification_unavailable"}))
        })
    }
}

/// No installed pins known: skill readiness is never advertised.
pub struct NoPins;

impl SkillPins for NoPins {
    fn chat_models(&self) -> Vec<String> {
        Vec::new()
    }
    fn file_tool_source(&self) -> Res<String> {
        Err(Fail::new("OSError", "pins unavailable"))
    }
    fn budget_source(&self) -> Res<String> {
        Err(Fail::new("OSError", "pins unavailable"))
    }
    fn builtin_tools(&self, _model: &str) -> Res<Value> {
        Err(Fail::new("OSError", "pins unavailable"))
    }
}

