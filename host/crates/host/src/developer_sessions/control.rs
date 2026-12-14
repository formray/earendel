//! `handle_control`: only exact native control routes; never forward them to the chat server.
//!
//! The task module's request context (`loop`, `reader`, `writer`, `headers`, `rest`) is a
//! [`ControlLoop`]; `sessions()` hands out a [`Controller`]. Python awaits the account exchange,
//! the body, the admission lock and `asyncio.to_thread` calls; here each is a blocking trait call
//! (the host runs `handle_control` on a blocking thread), and [`ControlLoop::cancelled`] reports
//! the caller's cancellation at the points where Python's `await` would raise it. Copied-data
//! mutations keep admission until their worker finishes even when the request is cancelled, as
//! the Python `asyncio.shield` loop does.

use super::{dict_get, keys_are, keys_within, pyobj, Res, SessError};
use serde_json::{json, Value};

/// What `handle_control` did: answered (through [`ControlLoop::reply`]), or the caller was
/// cancelled (Python's `CancelledError`, no answer written). An uncaught exception is the `Err`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Replied,
    Cancelled,
}

/// The task module's side of one control request.
pub trait ControlLoop {
    /// `loop.auth_from(headers)`
    fn auth_from(&self, headers: &Value) -> Res<Value>;
    /// `await loop.exchange('GET', '/api/v1/auths/', auth, None, timeout=3)` → `(status, raw)`.
    fn exchange(&self, auth: &Value) -> Res<(Value, Value)>;
    /// `loop.WINDOW_HEADER`
    fn window_header(&self) -> Res<Value>;
    /// `await loop.read_body(reader, headers, rest)`
    fn read_body(&self) -> Res<Value>;
    /// `loop.developer_runtime.ADMISSION.locked()`
    fn admission_locked(&self) -> Res<Value>;
    /// `loop.ACTIVE.values()`
    fn active_turns(&self) -> Res<Vec<Value>>;
    /// `loop.turn_busy(turn)`
    fn turn_busy(&self, turn: &Value) -> Res<Value>;
    /// `turn.get(key)`
    fn turn_get(&self, turn: &Value, key: &str) -> Res<Value>;
    /// `await ADMISSION.acquire()` / `ADMISSION.release()`
    fn acquire(&self) -> Res<()>;
    fn release(&self) -> Res<()>;
    /// `writer.write(loop.reply(code, body)); await writer.drain()`
    fn reply(&self, code: i64, body: &str) -> Res<()>;
    /// The caller was cancelled.
    fn cancelled(&self) -> bool;
    /// `sessions()`
    fn sessions(&self) -> Res<Box<dyn Controller + '_>>;
    /// The local person's id when the request carries the chat's session (chat protocol §2.2): it
    /// stands for both the Open WebUI login and the native key.
    fn chat_person(&self) -> Res<Option<Value>> {
        Ok(None)
    }
    /// A job of Earendel's own chat is running or stopping (`chat_v1::jobs_running`): it writes its
    /// project's files as the Open WebUI chat's jobs do.
    fn chat_jobs_running(&self) -> Res<bool> {
        Ok(false)
    }
}

/// The `ProjectSessions` methods the routes call, with Python's argument values.
pub trait Controller {
    fn authorize(&self, user: &Value, window: &Value, native_key: &Value) -> Res<()>;
    /// `authorize` for the chat's session: a user and a window, no native key.
    fn authorize_chat(&self, _user: &Value, _window: &Value) -> Res<()> {
        Err(SessError::session("native_selection_required"))
    }
    fn project_choices(&self, user: &Value) -> Res<Value>;
    fn list_projects(&self, user: &Value) -> Res<Value>;
    fn import_selected(&self, user: &Value, window: &Value, path: &Value) -> Res<Value>;
    fn start_preview(&self, user: &Value, window: &Value, project_id: &Value) -> Res<Value>;
    fn stop_window(&self, window: &Value, user: &Value) -> Res<Value>;
    fn inspect_selected_data(&self, user: &Value, project_id: &Value) -> Res<Value>;
    fn import_selected_data(&self, user: &Value, window: &Value, project_id: &Value, path: &Value, closed_confirmed: &Value) -> Res<Value>;
    fn rollback_selected_data(&self, user: &Value, window: &Value, project_id: &Value) -> Res<Value>;
    /// Review and undo of the last Arc job (Rust host only: earendel_job::journal).
    fn review_last_job(&self, user: &Value, project_id: &Value) -> Res<Value>;
    fn restore_last_job(&self, user: &Value, window: &Value, project_id: &Value, job_id: &Value) -> Res<Value>;
    /// The undo with its options: `skip_changed` (leave files changed outside Arc), `last_job_id`
    /// (undo `job_id`, an earlier job, with every newer one; the newest the screen showed).
    fn restore_job(&self, _user: &Value, _window: &Value, _project_id: &Value, _body: &Value) -> Res<Value> {
        Err(SessError::session("invalid_project_request"))
    }
    /// Redo the last undo.
    fn redo_job(&self, _user: &Value, _window: &Value, _project_id: &Value, _job_id: &Value) -> Res<Value> {
        Err(SessError::session("invalid_project_request"))
    }
    /// The project recipe.
    fn recipe(&self, _user: &Value, _project_id: &Value) -> Res<Value> {
        Err(SessError::session("invalid_project_request"))
    }
    fn edit_recipe(&self, _user: &Value, _window: &Value, _project_id: &Value, _commands: &Value) -> Res<Value> {
        Err(SessError::session("invalid_project_request"))
    }
}

const ROUTES: [&str; 13] = [
    "/earendel/projects/choices",
    "/earendel/projects",
    "/earendel/projects/import",
    "/earendel/projects/preview",
    "/earendel/projects/preview/stop",
    "/earendel/projects/data/import",
    "/earendel/projects/data/inspect",
    "/earendel/projects/data/rollback",
    "/earendel/projects/review",
    "/earendel/projects/review/restore",
    "/earendel/projects/review/redo",
    "/earendel/projects/recipe",
    "/earendel/projects/recipe/edit",
];

enum Stop {
    Raise(SessError),
    Cancelled,
}

impl From<SessError> for Stop {
    fn from(e: SessError) -> Stop {
        Stop::Raise(e)
    }
}

/// `int(text)` of a `str.isdecimal()` text (any Unicode decimal digits), `None` beyond Python's
/// 4300-digit conversion limit (a `ValueError`).
fn decimal_value(text: &str) -> Option<u128> {
    if text.chars().count() > 4300 {
        return None;
    }
    let mut value: u128 = 0;
    for c in text.chars() {
        value = value.saturating_mul(10).saturating_add(digit(c) as u128);
    }
    Some(value)
}

/// The value of a decimal digit: Unicode `Nd` characters come in runs of ten from zero.
fn digit(c: char) -> u32 {
    let code = c as u32;
    let mut start = code;
    while start > 0 && char::from_u32(start - 1).is_some_and(pycompat::text::is_decimal) && code - (start - 1) < 100 {
        start -= 1;
    }
    (code - start) % 10
}

/// `len(value)` of what `read_body` returned.
fn py_len(value: &Value) -> Res<usize> {
    if let Some(bytes) = pyobj::bytes_of(value) {
        return Ok(bytes.len());
    }
    if let Some(s) = pyobj::py_str(value) {
        return Ok(s.units().len());
    }
    match value {
        Value::Array(items) => Ok(items.len()),
        Value::Object(map) if pyobj::kind(value).is_none() => Ok(map.len()),
        _ => Err(SessError::new("TypeError", format!("object of type '{}' has no len()", pyobj::type_name(value)))),
    }
}

/// `json.loads(value)`
fn loads(value: &Value) -> Res<Value> {
    pyobj::loads(value, &pyobj::Loads::default()).map_err(|e| SessError::new(e.kind, e.msg))
}

/// `status == 200`
fn is_200(status: &Value) -> bool {
    match status {
        Value::Number(n) => n.as_f64() == Some(200.0),
        _ => false,
    }
}

fn get_str(headers: &Value, key: &Value, default: &str) -> Value {
    match key.as_str().and_then(|k| dict_get(headers, k)) {
        Some(v) => v.clone(),
        None => Value::String(default.into()),
    }
}

fn body_get(body: &Value, key: &str) -> Value {
    dict_get(body, key).cloned().unwrap_or(Value::Null)
}

/// `handle_control(loop, reader, writer, method, route, headers, rest)`
pub fn handle_control(cl: &dyn ControlLoop, method: &str, route: &str, headers: &Value) -> Res<Outcome> {
    if !ROUTES.contains(&route) {
        cl.reply(404, "{}")?;
        return Ok(if cl.cancelled() { Outcome::Cancelled } else { Outcome::Replied });
    }
    let (code, result) = match routes(cl, method, route, headers) {
        Ok(result) => (200, result),
        Err(Stop::Cancelled) => return Ok(Outcome::Cancelled),
        Err(Stop::Raise(error)) => failure(error)?,
    };
    let body = pycompat::json::Dumps::new().ascii(false).dumps(&result);
    cl.reply(code, &body)?;
    Ok(if cl.cancelled() { Outcome::Cancelled } else { Outcome::Replied })
}

/// The `except` clauses: closed product errors; no provider exception, absolute path or secret.
fn failure(error: SessError) -> Res<(i64, Value)> {
    let reason = error.message.clone();
    if error.is("OwnedAPIError") {
        return Ok((400, json!({"reason": reason,
            "detail": crate::language::tr("API locale non avviata. Controlla server.mjs e le dipendenze locali, poi riprova.")})));
    }
    if error.is("ProjectSessionError") {
        let code = match reason.as_str() {
            "native_selection_required" => 403,
            "project_busy" => 409,
            _ => 400,
        };
        return Ok((code, json!({"reason": reason,
            "detail": crate::language::tr("Operazione non completata. Seleziona un progetto locale valido e riprova.")})));
    }
    if error.is("RestoreRefused") {
        // The message is {"reason", "paths"}: the files that block the restore.
        let mut body = serde_json::from_str::<Value>(&reason).unwrap_or_else(|_| json!({"reason": "restore_refused", "paths": []}));
        body["detail"] = json!(crate::language::tr("Ripristino non eseguito: nessun file è stato toccato."));
        return Ok((409, body));
    }
    if error.is("DataError") || error.is("WorkspaceError") {
        let code = if reason == "data_busy" || reason == "workspace_busy" { 409 } else { 400 };
        return Ok((code, json!({"reason": reason,
            "detail": crate::language::tr("Operazione sui dati non completata. Seleziona un database locale chiuso e riprova.")})));
    }
    if error.is("ProjectImportError") {
        // The import's closed reasons, so the panel can say what stopped it (audit 2026-11-29: they
        // all became `project_operation_failed`). Codes only, no path. What is not source is left
        // out by name instead of refusing the folder; what remains are races and an empty folder (a
        // file that grows past one source's size while it is copied is `file_too_large`).
        let reason = match reason.as_str() {
            "file_too_large" | "no_sources" | "source_changed" | "not_a_project_folder" => reason.as_str(),
            "unsafe_path" => "unsafe_project",
            _ => "project_operation_failed",
        };
        return Ok((400, json!({"reason": reason,
            "detail": crate::language::tr("Operazione non completata. Seleziona un progetto locale valido e riprova.")})));
    }
    if error.is("ValueError") || error.is("OSError") {
        return Ok((400, json!({"reason": "project_operation_failed",
            "detail": crate::language::tr("Operazione non completata. Seleziona un progetto locale valido e riprova.")})));
    }
    Err(error)
}

/// Python truthiness of a tagged value.
pub fn truthy(v: &Value) -> bool {
    if let Some(bytes) = pyobj::bytes_of(v) {
        return !bytes.is_empty();
    }
    if let Some(s) = pyobj::py_str(v) {
        return !s.units().is_empty();
    }
    match pyobj::kind(v) {
        Some("tuple") | Some("set") | Some("dict") => v["items"].as_array().is_some_and(|a| !a.is_empty()),
        Some(_) => true,
        None => earendel_core::py::truthy(v),
    }
}

/// An `await asyncio.to_thread(...)`: a cancelled caller sees `CancelledError`, whatever the
/// worker returned.
fn awaited(cl: &dyn ControlLoop, outcome: Res<Value>) -> Result<Value, Stop> {
    check(cl)?;
    Ok(outcome?)
}

fn check(cl: &dyn ControlLoop) -> Result<(), Stop> {
    if cl.cancelled() {
        Err(Stop::Cancelled)
    } else {
        Ok(())
    }
}

/// `loop.developer_runtime.ADMISSION.locked() or any(loop.turn_busy(turn) and
/// turn.get('developer_contract') for turn in loop.ACTIVE.values())`
fn busy(cl: &dyn ControlLoop) -> Res<bool> {
    if truthy(&cl.admission_locked()?) || cl.chat_jobs_running()? {
        return Ok(true);
    }
    for turn in cl.active_turns()? {
        if truthy(&cl.turn_busy(&turn)?) && truthy(&cl.turn_get(&turn, "developer_contract")?) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn routes(cl: &dyn ControlLoop, method: &str, route: &str, headers: &Value) -> Result<Value, Stop> {
    let chat = cl.chat_person()?;
    let (status, raw) = match &chat {
        Some(_) => (Value::Null, Value::Null),
        None => cl.exchange(&cl.auth_from(headers)?)?,
    };
    check(cl)?;
    let user = if let Some(id) = &chat {
        id.clone()
    } else if is_200(&status) {
        let value = loads(&raw)?;
        if !pyobj::is_dict(&value) {
            return Err(SessError::new("AttributeError", format!("'{}' object has no attribute 'get'", pyobj::type_name(&value))).into());
        }
        body_get(&value, "id")
    } else {
        Value::Null
    };
    let window = get_str(headers, &cl.window_header()?, "");
    let controller = cl.sessions()?;
    if chat.is_some() {
        controller.authorize_chat(&user, &window)?;
    } else {
        controller.authorize(&user, &window, &get_str(headers, &Value::String("x-earendel-native".into()), ""))?;
    }
    let mut body = json!({});
    if method == "POST" {
        let length = get_str(headers, &Value::String("content-length".into()), "0");
        let Some(text) = length.as_str() else {
            return Err(SessError::new("AttributeError", format!("'{}' object has no attribute 'isdecimal'", pyobj::type_name(&length))).into());
        };
        if text.is_empty() || !text.chars().all(pycompat::text::is_decimal) {
            return Err(SessError::session("invalid_project_request").into());
        }
        match decimal_value(text) {
            None => return Err(SessError::new("ValueError", "Exceeds the limit (4300 digits) for integer string conversion").into()),
            Some(n) if n > 8192 => return Err(SessError::session("invalid_project_request").into()),
            Some(_) => {}
        }
        let payload = cl.read_body()?;
        check(cl)?;
        if py_len(&payload)? > 8192 {
            return Err(SessError::session("invalid_project_request").into());
        }
        body = if !truthy(&payload) { loads(&json!({pyobj::PY: "bytes", "hex": "7b7d"}))? } else { loads(&payload)? };
        if !pyobj::is_dict(&body) {
            return Err(SessError::session("invalid_project_request").into());
        }
    }
    let empty_body = body.as_object().is_some_and(|m| m.is_empty());
    let result = if method == "GET" && route == "/earendel/projects" {
        awaited(cl, controller.list_projects(&user))?
    } else if method == "GET" && route == "/earendel/projects/choices" {
        awaited(cl, controller.project_choices(&user))?
    } else if method == "POST" && route == "/earendel/projects/import" && keys_are(&body, &["path"]) {
        awaited(cl, controller.import_selected(&user, &window, &body_get(&body, "path")))?
    } else if method == "POST" && route == "/earendel/projects/preview" && keys_are(&body, &["project_id"]) {
        if busy(cl)? {
            return Err(SessError::session("project_busy").into());
        }
        // Serialize preview startup with admitted edits: the busy check and
        // lock acquisition have no intervening yield. A later developer job
        // stops this completed startup before touching the copied sources.
        cl.acquire()?;
        let outcome = controller.start_preview(&user, &window, &body_get(&body, "project_id"));
        cl.release()?;
        awaited(cl, outcome)?
    } else if method == "POST" && route == "/earendel/projects/preview/stop" && empty_body {
        awaited(cl, controller.stop_window(&window, &user))?
    } else if method == "POST" && route == "/earendel/projects/review" && keys_are(&body, &["project_id"]) {
        awaited(cl, controller.review_last_job(&user, &body_get(&body, "project_id")))?
    } else if method == "POST" && route == "/earendel/projects/review/restore" && keys_are(&body, &["project_id", "job_id"]) {
        if busy(cl)? {
            return Err(SessError::session("project_busy").into());
        }
        // Like a copied-data rollback: no job may start while the files are restored.
        cl.acquire()?;
        let outcome = controller.restore_last_job(&user, &window, &body_get(&body, "project_id"), &body_get(&body, "job_id"));
        cl.release()?;
        awaited(cl, outcome)?
    } else if method == "POST" && route == "/earendel/projects/review/restore" && keys_within(&body, &["project_id", "job_id"], &["skip_changed", "last_job_id"]) {
        if busy(cl)? {
            return Err(SessError::session("project_busy").into());
        }
        cl.acquire()?;
        let outcome = controller.restore_job(&user, &window, &body_get(&body, "project_id"), &body);
        cl.release()?;
        awaited(cl, outcome)?
    } else if method == "POST" && route == "/earendel/projects/review/redo" && keys_are(&body, &["project_id", "job_id"]) {
        if busy(cl)? {
            return Err(SessError::session("project_busy").into());
        }
        cl.acquire()?;
        let outcome = controller.redo_job(&user, &window, &body_get(&body, "project_id"), &body_get(&body, "job_id"));
        cl.release()?;
        awaited(cl, outcome)?
    } else if method == "POST" && route == "/earendel/projects/data/inspect" && keys_are(&body, &["project_id"]) {
        awaited(cl, controller.inspect_selected_data(&user, &body_get(&body, "project_id")))?
    } else if method == "POST"
        && ((route == "/earendel/projects/data/import" && keys_are(&body, &["project_id", "path", "closed_confirmed"]))
            || (route == "/earendel/projects/data/rollback" && keys_are(&body, &["project_id"])))
    {
        if busy(cl)? {
            return Err(SessError::session("project_busy").into());
        }
        cl.acquire()?;
        // A synchronous pointer mutation retains admission until its
        // worker finishes, even if the native request goes away.
        let outcome = if route == "/earendel/projects/data/import" {
            controller.import_selected_data(&user, &window, &body_get(&body, "project_id"), &body_get(&body, "path"), &body_get(&body, "closed_confirmed"))
        } else {
            controller.rollback_selected_data(&user, &window, &body_get(&body, "project_id"))
        };
        cl.release()?;
        awaited(cl, outcome)?
    } else if method == "POST" && route == "/earendel/projects/recipe" && keys_are(&body, &["project_id"]) {
        awaited(cl, controller.recipe(&user, &body_get(&body, "project_id")))?
    } else if method == "POST" && route == "/earendel/projects/recipe/edit" && keys_are(&body, &["project_id", "commands"]) {
        if busy(cl)? {
            return Err(SessError::session("project_busy").into());
        }
        // A running job reads the recipe for its checks: never change it underneath.
        cl.acquire()?;
        let outcome = controller.edit_recipe(&user, &window, &body_get(&body, "project_id"), &body_get(&body, "commands"));
        cl.release()?;
        awaited(cl, outcome)?
    } else {
        return Err(SessError::session("invalid_project_request").into());
    };
    Ok(result)
}

#[cfg(test)]
mod route_list_tests {
    /// Every route `routes()` answers is in `ROUTES`, or `handle_control` replies 404 before it
    /// (Progetti → Ricetta… was unreachable that way, 2026-10-30).
    #[test]
    fn every_handled_route_is_listed() {
        let source = include_str!("control.rs");
        let body = &source[source.find("fn routes(").unwrap()..];
        let mut handled: Vec<&str> = body.split("route == \"").skip(1).filter_map(|rest| rest.split('"').next()).collect();
        handled.dedup();
        assert!(handled.contains(&"/earendel/projects/recipe"), "{handled:?}");
        for route in handled {
            assert!(super::ROUTES.contains(&route), "{route} is handled but not in ROUTES");
        }
    }
}

#[cfg(test)]
mod import_failure_tests {
    use super::*;

    /// Audit 2026-11-29: a refused import answered `project_operation_failed`, so the panel said
    /// only «operation failed (HTTP 400)». The closed reason now reaches the panel.
    #[test]
    fn a_refused_import_answers_its_own_reason() {
        for reason in ["file_too_large", "no_sources", "source_changed", "not_a_project_folder"] {
            let (code, body) = failure(SessError::new("ProjectImportError", reason)).unwrap();
            assert_eq!((code, body["reason"].as_str()), (400, Some(reason)), "{body}");
        }
        // A link swapped in while the folder is read is the panel's «folder not allowed».
        let (_, body) = failure(SessError::new("ProjectImportError", "unsafe_path")).unwrap();
        assert_eq!(body["reason"], "unsafe_project");
        // Anything else stays closed.
        let (_, body) = failure(SessError::new("ProjectImportError", "cleanup_failed")).unwrap();
        assert_eq!(body["reason"], "project_operation_failed");
        let (_, body) = failure(SessError::new("ValueError", "/Users/x/secret")).unwrap();
        assert_eq!(body["reason"], "project_operation_failed");
    }
}

#[cfg(test)]
mod busy_tests {
    use super::*;

    /// No admission held and no Open WebUI turn: only the new chat's job.
    struct Quiet {
        chat_job: bool,
    }

    impl ControlLoop for Quiet {
        fn auth_from(&self, _: &Value) -> Res<Value> { unimplemented!() }
        fn exchange(&self, _: &Value) -> Res<(Value, Value)> { unimplemented!() }
        fn window_header(&self) -> Res<Value> { unimplemented!() }
        fn read_body(&self) -> Res<Value> { unimplemented!() }
        fn admission_locked(&self) -> Res<Value> { Ok(json!(false)) }
        fn active_turns(&self) -> Res<Vec<Value>> { Ok(Vec::new()) }
        fn turn_busy(&self, _: &Value) -> Res<Value> { unimplemented!() }
        fn turn_get(&self, _: &Value, _: &str) -> Res<Value> { unimplemented!() }
        fn acquire(&self) -> Res<()> { unimplemented!() }
        fn release(&self) -> Res<()> { unimplemented!() }
        fn reply(&self, _: i64, _: &str) -> Res<()> { unimplemented!() }
        fn cancelled(&self) -> bool { false }
        fn sessions(&self) -> Res<Box<dyn Controller + '_>> { unimplemented!() }
        fn chat_jobs_running(&self) -> Res<bool> { Ok(self.chat_job) }
    }

    /// A restore, a redo, a data change or a recipe edit never runs under a job of the new chat
    /// (it writes the same project's files): `project_busy`, as for an Open WebUI chat's job.
    #[test]
    fn a_job_of_the_new_chat_makes_the_projects_busy() {
        assert!(!busy(&Quiet { chat_job: false }).unwrap());
        assert!(busy(&Quiet { chat_job: true }).unwrap());
    }
}
