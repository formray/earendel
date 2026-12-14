//! The native task loop behind the blocking traits of `chat_commands` (`TaskLoop`, `Turn`,
//! `Trace`) and `developer_sessions` (`ControlLoop`, `Controller`). Those ports run on a
//! `spawn_blocking` thread and reach the loop's coroutines through `Handle::block_on`, as the
//! Python awaits them on the event loop.

use super::recall::{declare_message, Declare};
use super::services::{Commands, ControlIo, Sessions, Writer};
use super::state::{lock, turn_busy, Host, Task, TraceRef, TurnRef};
use super::turns::begin_turn;
use super::view::{self, Headers};
use super::{Fail, Res};
use crate::chat_commands::{self as cc, ChatError};
use crate::developer_sessions::{self as ds, native::NativeResources, ControlLoop, Controller, SessError};
use earendel_job::jobs_py::bytes_value;
use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

fn chat_error(e: Fail) -> ChatError {
    if e.is("OSError") {
        ChatError::Os(e.msg)
    } else if e.is("ValueError") {
        ChatError::Value(e.msg)
    } else {
        ChatError::Raise(crate::chat_agent::Raise::new(e.kind, e.msg))
    }
}

fn headers_of(v: &Value) -> Headers {
    v.as_object().cloned().unwrap_or_default()
}

fn handle_of(host: &Host) -> Res<tokio::runtime::Handle> {
    host.handle().ok_or_else(|| Fail::new("RuntimeError", "no event loop"))
}

// ---------------------------------------------------------------------------------------------
// chat_commands

/// A turn as `chat_commands` sees it.
#[derive(Clone)]
pub struct CommandTurn(pub TurnRef);

pub struct CommandTrace(TraceRef);

impl cc::Trace for CommandTrace {
    fn emit(&self, kind: &str, fields: Map<String, Value>) -> Result<(), ChatError> {
        let fields: Vec<(&str, Value)> = fields.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        self.0.emit(kind, &fields);
        Ok(())
    }
    fn finish(&self, outcome: &str) -> Result<(), ChatError> {
        self.0.finish(outcome);
        Ok(())
    }
}

impl cc::Turn for CommandTurn {
    type Event = earendel_sandbox::exec::Event;
    type Trace = CommandTrace;
    fn get(&self, key: &str) -> Result<Value, ChatError> {
        Ok(self.0.get(key))
    }
    fn item(&self, key: &str) -> Result<Value, ChatError> {
        if !self.0.has(key) {
            return Err(ChatError::Raise(crate::chat_agent::Raise::new("KeyError", format!("'{key}'"))));
        }
        Ok(self.0.get(key))
    }
    fn update(&self, fields: Map<String, Value>) -> Result<(), ChatError> {
        let fields: Vec<(&str, Value)> = fields.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        self.0.update(&fields);
        Ok(())
    }
    fn cancel_event(&self) -> Result<Self::Event, ChatError> {
        lock(&self.0.cancel_event).clone().ok_or_else(|| ChatError::Raise(crate::chat_agent::Raise::new("KeyError", "'cancel_event'")))
    }
    fn trace(&self) -> Result<Option<Self::Trace>, ChatError> {
        Ok(self.0.trace().map(CommandTrace))
    }
    fn set_cancel_event(&self) -> Result<(), ChatError> {
        if let Some(event) = lock(&self.0.cancel_event).as_ref() {
            event.set();
        }
        Ok(())
    }
    fn cancel_task(&self) -> Result<(), ChatError> {
        if let Some(task) = self.0.task() {
            if !task.done() {
                task.cancel();
            }
        }
        Ok(())
    }
}

/// The task loop as `chat_commands` uses it, from a blocking thread.
pub struct CommandLoop {
    pub host: Arc<Host>,
    pub handle: tokio::runtime::Handle,
    pub trace: TraceRef,
}

impl cc::TaskLoop for CommandLoop {
    type Turn = CommandTurn;
    type Writer = Writer;
    type Reply = Vec<u8>;
    fn auth_from(&self, headers: &Value) -> Result<Value, ChatError> {
        Ok(Value::Object(view::auth_from(&headers_of(headers))))
    }
    fn reply(&self, status: u16, body: &str) -> Result<Self::Reply, ChatError> {
        Ok(super::http::reply_json(status as i64, body))
    }
    fn send(&self, writer: &Self::Writer, reply: Self::Reply) -> Result<(), ChatError> {
        writer.write_blocking(&self.handle, &reply).map_err(chat_error)
    }
    fn exchange(&self, method: &str, path: &str, headers: &Value, body: Option<&[u8]>, timeout: Option<f64>) -> Result<cc::Response, ChatError> {
        let headers = headers_of(headers);
        let ex = self.handle.block_on(self.host.exchange(method, path, &headers, body, timeout.unwrap_or(super::CHAT_TIMEOUT))).map_err(chat_error)?;
        Ok(cc::Response { status: json!(ex.status as i64), body: cc::Body::Bytes(ex.payload) })
    }
    fn begin_turn(&self, message_id: &str, chat_id: &Value, headers: &Value) -> Result<(bool, Option<Self::Turn>), ChatError> {
        let headers = headers_of(headers);
        let chat = if chat_id.is_string() { view::py_str(chat_id) } else { String::new() };
        let (owned, turn) = begin_turn(&self.host, message_id, &chat, Some(&headers));
        Ok((owned, turn.map(CommandTurn)))
    }
    fn active_pop(&self, message_id: &str) -> Result<(), ChatError> {
        self.host.active_pop(message_id);
        Ok(())
    }
    fn declare_message(&self, chat_id: &Value, message_id: &Value, auth: &Value, text: &str, files: &[Value]) -> Result<bool, ChatError> {
        let (chat, message) = (view::py_str(chat_id), view::py_str(message_id));
        let auth = headers_of(auth);
        let opts = Declare { files: Some(files.to_vec()), file_event: true, ..Default::default() };
        self.handle.block_on(declare_message(&self.host, &chat, &message, &auth, text, opts)).map_err(chat_error)
    }
    fn remember(&self, turn: &Self::Turn) -> Result<(), ChatError> {
        self.host.remember(&turn.0);
        Ok(())
    }
    fn start_turn(&self, turn: &Self::Turn, fields: Map<String, Value>, task_id: &str, _trace: &Value) -> Result<(), ChatError> {
        let fields: Vec<(&str, Value)> = fields.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        turn.0.update(&fields);
        *lock(&turn.0.provider_tasks) = vec![task_id.to_string()];
        *lock(&turn.0.cancel_event) = Some(earendel_sandbox::exec::Event::new());
        *lock(&turn.0.diagnostics) = Some(self.trace.clone());
        Ok(())
    }
    fn spawn_turn(&self, turn: &Self::Turn, message_id: &str, body: &Value, command: &str, owner: &str) -> Result<(), ChatError> {
        let task = Task::new();
        turn.0.set_task(Some(task.clone()));
        let lp = CommandLoop { host: self.host.clone(), handle: self.handle.clone(), trace: self.trace.clone() };
        let (turn, message_id, body, command, owner) = (turn.clone(), message_id.to_string(), body.clone(), command.to_string(), owner.to_string());
        self.handle.spawn_blocking(move || {
            let python = lp.host.services_python();
            let support = lp.host.scripts.join("developer-support");
            let open = |root: &str| -> Result<Mutex<earendel_sandbox::Workspace>, ChatError> {
                let config = earendel_sandbox::HostConfig { python: python.clone(), support_dir: Some(support.clone()) };
                earendel_sandbox::Workspace::new(std::path::Path::new(root), &config).map(Mutex::new).map_err(|e| ChatError::Value(e.to_string()))
            };
            let watched = task.clone();
            let cancelled = move || watched.cancel_requested();
            let outcome = cc::run_turn(&lp, &turn, &body, &command, &owner, &open, cc::Limits::default(), &cancelled);
            task.finish(task.cancel_requested() && outcome.is_ok());
            lp.host.active_pop_if(&message_id, &turn.0);
        });
        Ok(())
    }    fn answer_from_files(&self, question: &str, body: &Value, files: &[(String, String)]) -> Result<Option<String>, ChatError> {
        use crate::resident_model::io::{self as rio, HttpRequest, Overrides};
        let model = crate::chat_agent::chat_model(body).to_string();
        let request = cc::answer_request(&model, question, files, &crate::arc_settings::ArcSettings::current().today_line());
        let url = crate::resident_model::Config::from_env().map(|c| c.ollama_url).unwrap_or_else(|_| earendel_address::url());
        let http = HttpRequest {
            url: format!("{url}/api/chat"),
            method: Some("POST".into()),
            data: Some(request.to_string().into_bytes()),
            headers: vec![("Content-Type".into(), "application/json".into())],
            timeout: Some(180.0),
            as_request: true,
            read_limit: None,
        };
        // A failure here leaves the factual reply about the command: never a second error.
        let Ok(bytes) = rio::urlopen(&Overrides::none(), &http) else { return Ok(None) };
        let answer = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v["message"]["content"].as_str().map(str::to_string));
        Ok(answer)
    }

}

/// `chat_commands.dispatch` / `chat_commands.stop` on the native loop.
pub struct NativeCommands;

impl Commands for NativeCommands {
    fn dispatch<'a>(&'a self, host: &'a Arc<Host>, writer: &'a Writer, body: &'a Value, headers: &'a Headers, trace: &'a TraceRef, route: &'a Value)
        -> super::state::LocalFuture<'a, Res<bool>> {
        Box::pin(async move {
            let handle = handle_of(host)?;
            let lp = CommandLoop { host: host.clone(), handle, trace: trace.clone() };
            let (writer, body, headers, route) = (writer.clone(), body.clone(), Value::Object(headers.clone()), route.clone());
            tokio::task::spawn_blocking(move || cc::dispatch(&lp, &writer, &body, &headers, &Value::Null, &route))
                .await
                .map_err(|e| Fail::new("RuntimeError", e.to_string()))?
                .map_err(|e| match e {
                    ChatError::Os(m) => Fail::new("OSError", m),
                    ChatError::Value(m) => Fail::value(m),
                    ChatError::Cancelled => Fail::new("RuntimeError", "cancelled"),
                    ChatError::Raise(r) => Fail::new(super::kind_static(&r.kind), r.message),
                })
        })
    }
    fn stop<'a>(&'a self, _host: &'a Arc<Host>, turn: &'a TurnRef) -> super::state::LocalFuture<'a, Res<bool>> {
        Box::pin(async move { cc::stop(&CommandTurn(turn.clone())).map_err(|_| Fail::new("RuntimeError", "stop")) })
    }
}

// ---------------------------------------------------------------------------------------------
// developer_sessions

fn sess_error(e: Fail) -> SessError {
    SessError::new(e.kind, e.msg)
}

/// The request side of one control route, on a blocking thread.
struct ControlAdapter {
    host: Arc<Host>,
    handle: tokio::runtime::Handle,
    io: Mutex<Option<ControlIo>>,
    turns: Mutex<Vec<TurnRef>>,
    admitted: Mutex<Option<tokio::sync::OwnedMutexGuard<()>>>,
    sessions: &'static ds::ProjectSessions,
    resources: &'static NativeResources,
}

impl ControlLoop for ControlAdapter {
    fn auth_from(&self, headers: &Value) -> ds::Res<Value> {
        Ok(Value::Object(view::auth_from(&headers_of(headers))))
    }
    fn exchange(&self, auth: &Value) -> ds::Res<(Value, Value)> {
        let ex = self.handle.block_on(self.host.exchange("GET", "/api/v1/auths/", &headers_of(auth), None, 3.0)).map_err(sess_error)?;
        Ok((json!(ex.status as i64), bytes_value(&ex.payload)))
    }
    fn window_header(&self) -> ds::Res<Value> {
        Ok(json!(super::WINDOW_HEADER))
    }
    fn read_body(&self) -> ds::Res<Value> {
        let mut io = lock(&self.io);
        let io = io.as_mut().ok_or_else(|| SessError::new("RuntimeError", "no request"))?;
        let rest = std::mem::take(&mut io.rest);
        let reader = io.reader.clone();
        let headers = io.headers.clone();
        let body = self
            .handle
            .block_on(async move {
                let mut reader = reader.lock().await;
                super::http::read_body(&mut *reader, &headers, rest).await
            })
            .map_err(sess_error)?;
        Ok(bytes_value(&body))
    }
    fn chat_jobs_running(&self) -> ds::Res<bool> {
        Ok(crate::chat_v1::jobs_running())
    }
    fn admission_locked(&self) -> ds::Res<Value> {
        Ok(json!(self.host.admission.try_lock().is_err()))
    }
    fn active_turns(&self) -> ds::Res<Vec<Value>> {
        let turns = self.host.active_values();
        let refs = (0..turns.len()).map(|i| json!({"turn": i})).collect();
        *lock(&self.turns) = turns;
        Ok(refs)
    }
    fn turn_busy(&self, turn: &Value) -> ds::Res<Value> {
        let i = turn["turn"].as_u64().unwrap_or(0) as usize;
        Ok(json!(turn_busy(lock(&self.turns).get(i))))
    }
    fn turn_get(&self, turn: &Value, key: &str) -> ds::Res<Value> {
        let i = turn["turn"].as_u64().unwrap_or(0) as usize;
        Ok(lock(&self.turns).get(i).map(|t| t.get(key)).unwrap_or(Value::Null))
    }
    fn acquire(&self) -> ds::Res<()> {
        let guard = self.host.admission.clone().blocking_lock_owned();
        *lock(&self.admitted) = Some(guard);
        Ok(())
    }
    fn release(&self) -> ds::Res<()> {
        lock(&self.admitted).take();
        Ok(())
    }
    fn reply(&self, code: i64, body: &str) -> ds::Res<()> {
        let writer = lock(&self.io).as_ref().map(|io| io.writer.clone()).ok_or_else(|| SessError::new("RuntimeError", "no request"))?;
        writer.write_blocking(&self.handle, &super::http::reply_json(code, body)).map_err(sess_error)
    }
    fn cancelled(&self) -> bool {
        false
    }
    fn sessions(&self) -> ds::Res<Box<dyn Controller + '_>> {
        Ok(Box::new(NativeController { sessions: self.sessions, resources: self.resources }))
    }
    fn chat_person(&self) -> ds::Res<Option<Value>> {
        let io = lock(&self.io);
        let chat = io.as_ref().is_some_and(|io| super::identity::chat_session(&io.headers));
        Ok(chat.then(|| json!(super::identity::local_id())))
    }
}

/// `ProjectSessions` with the preview/API resources of this process.
pub struct NativeController {
    pub sessions: &'static ds::ProjectSessions,
    pub resources: &'static NativeResources,
}

impl Controller for NativeController {
    fn authorize(&self, user: &Value, window: &Value, native_key: &Value) -> ds::Res<()> {
        self.sessions.authorize(user, window, native_key)
    }
    fn authorize_chat(&self, user: &Value, window: &Value) -> ds::Res<()> {
        self.sessions.authorize_chat(user, window)
    }
    fn project_choices(&self, user: &Value) -> ds::Res<Value> {
        self.sessions.project_choices(user)
    }
    fn list_projects(&self, user: &Value) -> ds::Res<Value> {
        self.sessions.list_projects(user)
    }
    fn import_selected(&self, user: &Value, window: &Value, path: &Value) -> ds::Res<Value> {
        self.sessions.import_selected(user, window, path)
    }
    fn start_preview(&self, user: &Value, window: &Value, project_id: &Value) -> ds::Res<Value> {
        self.sessions.start_preview(self.resources, user, window, project_id)
    }
    fn stop_window(&self, window: &Value, user: &Value) -> ds::Res<Value> {
        self.sessions.stop_window(self.resources, window, Some(user))
    }
    fn inspect_selected_data(&self, user: &Value, project_id: &Value) -> ds::Res<Value> {
        self.sessions.inspect_selected_data(user, project_id)
    }
    fn import_selected_data(&self, user: &Value, window: &Value, project_id: &Value, path: &Value, closed: &Value) -> ds::Res<Value> {
        self.sessions.import_selected_data(self.resources, user, window, project_id, path, closed)
    }
    fn rollback_selected_data(&self, user: &Value, window: &Value, project_id: &Value) -> ds::Res<Value> {
        self.sessions.rollback_selected_data(self.resources, user, window, project_id)
    }
    fn review_last_job(&self, user: &Value, project_id: &Value) -> ds::Res<Value> {
        self.sessions.review_last_job(user, project_id)
    }
    fn restore_last_job(&self, user: &Value, window: &Value, project_id: &Value, job_id: &Value) -> ds::Res<Value> {
        self.sessions.restore_last_job(self.resources, user, window, project_id, job_id)
    }
    fn restore_job(&self, user: &Value, window: &Value, project_id: &Value, body: &Value) -> ds::Res<Value> {
        self.sessions.restore_job(self.resources, user, window, project_id, body)
    }
    fn redo_job(&self, user: &Value, window: &Value, project_id: &Value, job_id: &Value) -> ds::Res<Value> {
        self.sessions.redo_job(self.resources, user, window, project_id, job_id)
    }
    fn recipe(&self, user: &Value, project_id: &Value) -> ds::Res<Value> {
        self.sessions.recipe(user, project_id)
    }
    fn edit_recipe(&self, user: &Value, window: &Value, project_id: &Value, commands: &Value) -> ds::Res<Value> {
        self.sessions.edit_recipe(self.resources, user, window, project_id, commands)
    }
}

/// `developer_sessions.sessions()` with the native preview/API resources.
pub struct NativeSessions {
    pub python: String,
    pub support_dir: PathBuf,
    pub runner: PathBuf,
}

static RESOURCES: OnceLock<NativeResources> = OnceLock::new();

impl NativeSessions {
    fn config(&self) -> earendel_sandbox::HostConfig {
        earendel_sandbox::HostConfig { python: self.python.clone(), support_dir: Some(self.support_dir.clone()) }
    }
    pub fn controller(&self) -> (&'static ds::ProjectSessions, &'static NativeResources) {
        let sessions = ds::sessions(|| (self.config(), self.runner.clone()));
        let resources = RESOURCES.get_or_init(|| NativeResources::new(self.config(), self.runner.clone()));
        (sessions, resources)
    }
}

impl Sessions for NativeSessions {
    fn prepare(&self) -> Res<()> {
        self.controller().0.prepare().map_err(|e| Fail::new(super::kind_static(e.kind()), e.message.clone()))
    }
    fn stop_window(&self, window: &str) -> Res<()> {
        self.stop_window_of(window, None)
    }
    fn stop_window_of(&self, window: &str, user: Option<&str>) -> Res<()> {
        let (sessions, resources) = self.controller();
        let user = user.map(|u| json!(u));
        sessions.stop_window(resources, &json!(window), user.as_ref()).map(|_| ()).map_err(|e| Fail::new(super::kind_static(e.kind()), e.message.clone()))
    }
    fn stop_all(&self) -> Res<()> {
        let (sessions, resources) = self.controller();
        sessions.stop_all(resources).map_err(|e| Fail::new(super::kind_static(e.kind()), e.message.clone()))
    }
    fn handle_control<'a>(&'a self, host: &'a Arc<Host>, io: ControlIo) -> super::state::LocalFuture<'a, Res<()>> {
        Box::pin(async move {
            let (sessions, resources) = self.controller();
            let adapter = ControlAdapter {
                host: host.clone(),
                handle: handle_of(host)?,
                turns: Mutex::new(Vec::new()),
                admitted: Mutex::new(None),
                sessions,
                resources,
                io: Mutex::new(Some(io)),
            };
            tokio::task::spawn_blocking(move || {
                let headers = lock(&adapter.io).as_ref().map(|io| Value::Object(io.headers.clone())).unwrap_or(Value::Null);
                let (method, route) = lock(&adapter.io).as_ref().map(|io| (io.method.clone(), io.route.clone())).unwrap_or_default();
                let outcome = ds::handle_control(&adapter, &method, &route, &headers);
                lock(&adapter.admitted).take();
                outcome
            })
            .await
            .map_err(|e| Fail::new("RuntimeError", e.to_string()))?
            .map(|_| ())
            .map_err(|e| Fail::new(super::kind_static(e.kind()), e.message.clone()))
        })
    }
}
