//! `Backend`: the production backend of the runner. It uses the production completion, context,
//! tool, artifact and cancellation path of the task loop, never a separate inference API.
//!
//! The task loop is reached through [`ChatLoop`] (the Python module `task_loop` today; the Rust
//! task loop when it exists), the backend's own attributes and services through [`BackendEnv`].

use crate::report::{self, normalized, red_png, CHAT_MODELS};
use crate::rt::{Attrs, Raise, Res, Turn};
use crate::runner::{Diagnostics, RunnerRef};
use crate::val::{self, dict, dumps, eq, get, get_or, in_tuple, int, item, iterate, s, truthy_of};
use earendel_data::pyjson::Val;
use earendel_host::resident_model::io::{self, HttpRequest, PyExc, PyResult};
use pycompat::pyre;
use pycompat::re::S;

/// A live reference to a turn of `ACTIVE` or to the forward task (opaque to the backend).
pub type Ref = Val;

/// The task loop as the backend uses it (`self.loop.<name>`).
pub trait ChatLoop: Send + Sync {
    /// `WINDOW_HEADER`.
    fn window_header(&self) -> PyResult<String>;
    /// `upstream()`: (host, port) of the chat service.
    fn upstream(&self) -> PyResult<(String, u16)>;
    /// `await exchange(method, path, headers, body[, timeout])`: (status, payload).
    fn exchange(&self, method: &str, path: &str, headers: &Val, body: Option<Vec<u8>>, timeout: Option<f64>, t: &mut Turn) -> Res<(Val, Vec<u8>)>;
    /// `any(turn_busy(t) for t in ACTIVE.values())`.
    fn any_busy(&self) -> PyResult<bool>;
    /// `[t for t in ACTIVE.values() if t.get('window_id') == window]`.
    fn owned(&self, window: &Val) -> PyResult<Vec<Ref>>;
    /// `turn_busy(turn)`.
    fn turn_busy(&self, turn: &Ref) -> PyResult<bool>;
    /// `turn.get(key)`.
    fn turn_get(&self, turn: &Ref, key: &str) -> PyResult<Val>;
    /// `turn[key]`.
    fn turn_item(&self, turn: &Ref, key: &str) -> PyResult<Val>;
    /// `turn_busy(ACTIVE.get(key))`.
    fn active_busy(&self, key: &Val) -> PyResult<bool>;
    /// `await fetch_message(chat_id, message_id, headers)`.
    fn fetch_message(&self, chat: &Val, message: &Val, headers: &Val, t: &mut Turn) -> Res<Val>;
    /// `await stop_window(window)`.
    fn stop_window(&self, window: &Val, t: &mut Turn) -> Res<()>;
    fn forward_done(&self, forward: &Ref) -> PyResult<bool>;
    /// The finished forward's result: the bytes its sink received (its exception, if it raised).
    fn forward_result(&self, forward: &Ref) -> Res<Vec<u8>>;
    /// `await complete_traced(sink, ...)` (the replay): the sink's bytes.
    fn complete(&self, path: &str, headers: &Val, raw: &[u8], body: &Val, run_id: &Val, t: &mut Turn) -> Res<Vec<u8>>;
    fn requested_file(&self, body: &Val) -> PyResult<Val>;
    /// `await verify_file_message(message, contract, headers)`.
    fn verify_file_message(&self, message: &Val, contract: &Val, headers: &Val, t: &mut Turn) -> Res<Val>;
    fn receipts(&self, message: &Val) -> PyResult<Val>;
    fn prose_of(&self, message: &Val) -> PyResult<Val>;
}

/// The backend's attributes, its own (overridable) methods, the loop and the I/O it does.
pub trait BackendEnv: Send + Sync {
    fn attrs(&self) -> &dyn Attrs;
    fn chat(&self) -> &dyn ChatLoop;
    /// `self` for the methods Python dispatches on the instance (`self.stop()`, ...).
    fn me(&self) -> &dyn crate::runner::Backend;
    /// `await self.request(method, path, body)`.
    fn request(&self, method: &str, path: &str, body: Option<&Val>, t: &mut Turn) -> Res<Val>;
    /// `async with self.stop_lock` (enter / exit).
    fn lock_stop(&self, t: &mut Turn) -> Res<()>;
    fn unlock_stop(&self) -> PyResult<()>;
    fn memory_admission(&self) -> PyResult<Val>;
    fn diagnostics(&self) -> &dyn Diagnostics;
    fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>>;
    fn check_output(&self, argv: &[&str], timeout: f64) -> PyResult<Vec<u8>>;
    /// `self.sid = await wait_for(self.socket.open(upstream, token), 10)` and
    /// `self.poll_task = create_task(self.socket.drain())`: the sid.
    fn socket_open(&self, host: &str, port: u16, token: &str, t: &mut Turn) -> Res<Val>;
    /// `poll_task.cancel(); await gather(...)` and `await socket.close()`.
    fn socket_close(&self, t: &mut Turn) -> PyResult<()>;
    /// A live reference to `self.turn` (None when it is falsy).
    fn turn(&self) -> PyResult<Option<Ref>>;
    /// `self.turn = self.loop.ACTIVE.get(key)`.
    fn set_turn(&self, key: &Val) -> PyResult<()>;
    /// `self.forward` (None when unset).
    fn forward(&self) -> PyResult<Option<Ref>>;
    /// `self.forward = asyncio.create_task(self.loop.complete_traced(sink, path, headers, raw,
    /// diagnostics.Trace(body, validation_run_id=run)))`: the forward and the trace's request id.
    fn start_forward(&self, path: &str, headers: &Val, raw: &[u8], body: &Val, run_id: &Val) -> PyResult<(Ref, Val)>;
    /// `request` sent on its own thread: its answer arrives on the receiver (the check polls for a cancel meanwhile).
    fn urlopen_background(&self, request: HttpRequest) -> std::sync::mpsc::Receiver<PyResult<Vec<u8>>>;
}

/// The attribute values `Backend.__init__` sets (besides `loop` and `stop_lock`).
pub fn initial() -> Vec<(&'static str, Val)> {
    let window = uuid_str();
    vec![
        ("headers", Val::Dict(vec![])),
        ("run_id", Val::Null),
        ("chat_id", Val::Null),
        ("window", s(&window)),
        ("forward", Val::Null),
        ("turn", Val::Null),
        ("poll_task", Val::Null),
        ("engine_sid", Val::Null),
        ("sid", Val::Null),
        ("history", Val::List(vec![])),
        ("parent", Val::Null),
        ("unsafe", Val::Bool(false)),
        ("touched", set_val(vec![])),
        ("defer_lease", Val::Bool(false)),
        ("case_step", Val::Null),
    ]
}

/// `str(uuid.uuid4())`.
pub fn uuid_str() -> String {
    let h = io::uuid4_hex();
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

/// A Python `set` attribute: `{"__set__": [...]}` (insertion order in Rust).
pub fn set_val(items: Vec<Val>) -> Val {
    Val::dict(vec![("__set__", Val::List(items))])
}

pub fn set_items(v: &Val) -> Vec<Val> {
    match v {
        Val::Dict(_) => report::list_of(v.get("__set__").unwrap_or(&Val::Null)),
        Val::List(items) => items.clone(),
        _ => vec![],
    }
}

fn truthy(v: &Val) -> bool {
    truthy_of(v)
}

/// `busy()`.
pub fn busy(env: &dyn BackendEnv) -> PyResult<bool> {
    Ok(truthy(&env.attrs().get("unsafe")?) || env.chat().any_busy()?)
}

fn machine() -> String {
    // SAFETY: uname fills the zeroed struct; machine is NUL-terminated.
    unsafe {
        let mut u: libc::utsname = std::mem::zeroed();
        libc::uname(&mut u);
        std::ffi::CStr::from_ptr(u.machine.as_ptr()).to_string_lossy().into_owned()
    }
}

/// `comparison()` (static).
pub fn comparison(env: &dyn BackendEnv) -> PyResult<Val> {
    comparison_with(&|r| env.urlopen(r), &|argv, timeout| env.check_output(argv, timeout))
}

type Urlopen<'a> = &'a dyn Fn(&HttpRequest) -> PyResult<Vec<u8>>;
type CheckOutput<'a> = &'a dyn Fn(&[&str], f64) -> PyResult<Vec<u8>>;

/// `comparison()` with explicit I/O.
pub fn comparison_with(urlopen: Urlopen, check_output: CheckOutput) -> PyResult<Val> {
    // SAFETY: sysconf has no preconditions.
    let cpus = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
    let mut result = dict(vec![
        ("architecture", s(&machine())),
        ("cpu_count", if cpus > 0 { int(cpus as i64) } else { Val::Null }),
        ("model_digests", Val::Dict(vec![])),
    ]);
    match check_output(&["sysctl", "-n", "hw.memsize"], 2.0) {
        Ok(out) => {
            if let Some(n) = io::py_int_bytes(&out) {
                result.set("physical_memory_bytes", Val::Int(n.into()));
            }
        }
        Err(e) if e.is("OSError") || e.is("SubprocessError") || e.is("ValueError") => {}
        Err(e) => return Err(e),
    }
    for endpoint in ["version", "tags"] {
        let outcome = (|| -> PyResult<()> {
            let data = io::loads_bytes(&urlopen(&HttpRequest::get(format!("{}/api/{endpoint}", earendel_address::url()), 2.0))?)?;
            if endpoint == "version" {
                match &get_or(&data, "version", s(""))? {
                    Val::Str(v) if pyre!(r"\d+(?:\.\d+){1,3}").is_fullmatch(v) => result.set("ollama_version", Val::Str(v.clone())),
                    Val::Str(_) => {}
                    _ => return Err(PyExc::new("TypeError", "expected string or bytes-like object")),
                }
            } else {
                let mut digests: Vec<(String, Val)> = Vec::new();
                for m in iterate(&get_or(&data, "models", Val::List(vec![]))?)? {
                    let name = get(&m, "name")?;
                    if !in_tuple(&name, &CHAT_MODELS[..2]) {
                        continue;
                    }
                    let digest = get_or(&m, "digest", s(""))?;
                    let Val::Str(digest) = &digest else {
                        return Err(PyExc::new("TypeError", "expected string or bytes-like object"));
                    };
                    if pyre!(r"(?:sha256:)?[a-f0-9]{64}").is_fullmatch(digest) {
                        let key = report::py_str(&item(&m, "name")?);
                        let value = item(&m, "digest")?;
                        match digests.iter_mut().find(|(k, _)| *k == key) {
                            Some(slot) => slot.1 = value,
                            None => digests.push((key, value)),
                        }
                    }
                }
                result.set("model_digests", Val::Dict(digests));
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => {}
            Err(e) if e.is("OSError") || e.is("ValueError") || e.is("KeyError") || e.is("TypeError") => {}
            Err(e) => return Err(e),
        }
    }
    Ok(result)
}

/// `await request(method, path, body)`.
pub fn request(env: &dyn BackendEnv, method: &str, path: &str, body: Option<&Val>, t: &mut Turn) -> Res<Val> {
    let headers = env.attrs().get("headers")?;
    let raw = body.map(|b| dumps(b).into_bytes());
    let (status, data) = env.chat().exchange(method, path, &headers, raw, None, t)?;
    if !eq(&status, &int(200)) {
        return Err(PyExc::new("RuntimeError", "backend").into());
    }
    if data.is_empty() {
        return Ok(Val::Dict(vec![]));
    }
    Ok(io::loads_bytes(&data)?)
}

/// `await available(auth)`.
pub fn available(env: &dyn BackendEnv, auth: &Val, t: &mut Turn) -> Res<Val> {
    let (status, raw) = env.chat().exchange("GET", "/api/tasks", auth, None, Some(3.0), t)?;
    if !eq(&status, &int(200)) {
        return Ok(Val::Bool(false));
    }
    match io::loads_bytes(&raw) {
        Ok(v) => Ok(Val::Bool(eq(&get(&v, "tasks")?, &Val::List(vec![])))),
        Err(e) if e.is("ValueError") => Ok(Val::Bool(false)),
        Err(e) => Err(e.into()),
    }
}

/// `{**mapping}`.
fn mapping_copy(v: &Val) -> PyResult<Val> {
    match v {
        Val::Dict(_) => Ok(v.clone()),
        other => Err(PyExc::new("TypeError", format!("'{}' object is not a mapping", val::type_name(other)))),
    }
}

/// `await open(auth, run_id)`.
pub fn open(env: &dyn BackendEnv, auth: &Val, run_id: &str, t: &mut Turn) -> Res<()> {
    let a = env.attrs();
    let mut headers = mapping_copy(auth)?;
    headers.set("content-type", s("application/json"));
    headers.set(&env.chat().window_header()?, a.get("window")?);
    a.set("headers", headers)?;
    a.set("run_id", s(run_id))?;
    a.set("chat_id", Val::Null)?;
    a.set("history", Val::List(vec![]))?;
    a.set("parent", Val::Null)?;
    a.set("touched", set_val(vec![]))?;
    a.set("turn", Val::Null)?;
    a.set("forward", Val::Null)?;
    let token = match &get_or(auth, "authorization", s(""))? {
        Val::Str(t) => t.strip_prefix("Bearer ").unwrap_or(t).to_string(),
        other => return Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'removeprefix'", val::type_name(other))).into()),
    };
    let (host, port) = env.chat().upstream()?;
    let sid = t.wait_for(10.0, |t| env.socket_open(&host, port, &token, t))?;
    a.set("sid", sid)?;
    // A dedicated archived synthetic chat: no personal chat/document reads.
    let prefix: String = run_id.chars().take(8).collect();
    let chat = dict(vec![(
        "chat",
        dict(vec![
            ("title", s(&format!("Verifica Earendel \u{2014} {prefix}"))),
            ("models", Val::List(vec![s(CHAT_MODELS[0])])),
            ("messages", Val::List(vec![])),
            ("history", dict(vec![("currentId", Val::Null), ("messages", Val::Dict(vec![]))])),
            ("tags", Val::List(vec![])),
            ("timestamp", int((io::now() * 1000.0) as i64)),
        ]),
    )]);
    let result = env.request("POST", "/api/v1/chats/new", Some(&chat), t)?;
    a.set("chat_id", item(&result, "id")?)?;
    let chat_id = report::py_str(&a.get("chat_id")?);
    env.request("POST", &format!("/api/v1/chats/{chat_id}/archive"), None, t)?;
    Ok(())
}

/// `await stop()`.
pub fn stop(env: &dyn BackendEnv, t: &mut Turn) -> Res<Val> {
    env.lock_stop(t)?;
    let out = stop_inner(env, t);
    env.unlock_stop()?;
    out
}

fn stop_inner(env: &dyn BackendEnv, t: &mut Turn) -> Res<Val> {
    let a = env.attrs();
    let chat = env.chat();
    if !truthy(&a.get("chat_id")?) {
        return Ok(Val::Bool(true));
    }
    a.set("unsafe", Val::Bool(true))?;
    // An upstream task ID can be returned before its coroutine has opened the response stream.
    // Stopping in that gap can leave cancellation in the provider's initialization path. Wait
    // briefly for an observable response before cancelling; the native control already says
    // stopping.
    let window = a.get("window")?;
    let owned = chat.owned(&window)?;
    let mut pending = false;
    for turn in &owned {
        if truthy(&chat.turn_get(turn, "pending_forward")?) {
            pending = true;
            break;
        }
    }
    if !owned.is_empty() && !pending {
        let until = io::monotonic() + 5.0;
        while io::monotonic() < until {
            let mut any = false;
            for turn in &owned {
                if chat.turn_busy(turn)? {
                    any = true;
                    break;
                }
            }
            if !any {
                break;
            }
            let message = chat.fetch_message(&a.get("chat_id")?, &chat.turn_item(&owned[0], "message_id")?, &a.get("headers")?, t)?;
            if truthy(&message) && (truthy(&get(&message, "content")?) || truthy(&get(&message, "output")?)) {
                break;
            }
            t.sleep(0.1)?;
        }
    }
    chat.stop_window(&window, t)?;
    // A late forward remains shielded so its provider IDs can still be stopped.
    if let Some(forward) = env.forward()? {
        if !chat.forward_done(&forward)? {
            let waited = t.wait_for(8.0, |t| {
                while !chat.forward_done(&forward)? {
                    t.sleep(0.02)?;
                }
                chat.forward_result(&forward).map(|_| ())
            });
            match waited {
                Ok(()) => {}
                Err(e) if e.is_exception() => {
                    a.set("unsafe", Val::Bool(true))?;
                    return Ok(Val::Bool(false));
                }
                Err(e) => return Err(e),
            }
        }
    }
    let settled = (|| -> Res<bool> {
        let path = || -> PyResult<String> { Ok(format!("/api/tasks/chat/{}", report::py_str(&a.get("chat_id")?))) };
        let tasks = env.request("GET", &path()?, None, t)?;
        if truthy(&get(&tasks, "task_ids")?) {
            env.request("POST", &format!("{}/stop", path()?), Some(&Val::Dict(vec![])), t)?;
        }
        for _ in 0..50 {
            let tasks = env.request("GET", &path()?, None, t)?;
            if !truthy(&get(&tasks, "task_ids")?) {
                a.set("unsafe", Val::Bool(false))?;
                return Ok(true);
            }
            t.sleep(0.1)?;
        }
        Ok(false)
    })();
    match settled {
        Ok(true) => return Ok(Val::Bool(true)),
        Ok(false) => {}
        Err(e) if e.is_exception() => {}
        Err(e) => return Err(e),
    }
    a.set("unsafe", Val::Bool(true))?;
    Ok(Val::Bool(false))
}

/// `await release_resources()`.
pub fn release_resources(env: &dyn BackendEnv, t: &mut Turn) -> Res<Val> {
    env.lock_stop(t)?;
    let out = release_inner(env, t);
    env.unlock_stop()?;
    out
}

/// `datetime.fromisoformat(text).timestamp()` for the RFC 3339 forms Ollama writes
/// (`YYYY-MM-DD[T ]HH:MM[:SS[.fff…]][+HH:MM|-HH:MM]`, fractions cut to microseconds; a naive
/// time is local). Other ISO forms Python accepts (week dates, basic format) are a ValueError
/// here: the lease check then fails closed.
pub fn iso_timestamp(text: &str) -> PyResult<f64> {
    let invalid = || PyExc::new("ValueError", format!("Invalid isoformat string: '{text}'"));
    let b = text.as_bytes();
    let num = |from: usize, len: usize| -> PyResult<i64> {
        let part = b.get(from..from + len).ok_or_else(invalid)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return Err(invalid());
        }
        Ok(std::str::from_utf8(part).unwrap().parse().unwrap())
    };
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return Err(invalid());
    }
    let (year, month, day) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    let (mut hour, mut minute, mut second, mut micro) = (0, 0, 0, 0i64);
    let mut i = 10;
    let mut offset: Option<i64> = None;
    if i < b.len() {
        if b[i] != b'T' && b[i] != b' ' {
            return Err(invalid());
        }
        i += 1;
        hour = num(i, 2)?;
        i += 2;
        if b.get(i) == Some(&b':') {
            minute = num(i + 1, 2)?;
            i += 3;
            if b.get(i) == Some(&b':') {
                second = num(i + 1, 2)?;
                i += 3;
                if matches!(b.get(i), Some(b'.' | b',')) {
                    i += 1;
                    let n = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
                    if n == 0 {
                        return Err(invalid());
                    }
                    let digits: String = text[i..i + n.min(6)].chars().chain(std::iter::repeat('0')).take(6).collect();
                    micro = digits.parse().unwrap();
                    i += n;
                }
            }
        }
        if i < b.len() {
            let sign = match b[i] {
                b'+' => 1,
                b'-' => -1,
                _ => return Err(invalid()),
            };
            let oh = num(i + 1, 2)?;
            let om = if b.get(i + 3) == Some(&b':') { num(i + 4, 2)? } else { num(i + 3, 2)? };
            let end = if b.get(i + 3) == Some(&b':') { i + 6 } else { i + 5 };
            if end != b.len() || oh > 23 || om > 59 {
                return Err(invalid());
            }
            offset = Some(sign * (oh * 3600 + om * 60));
        }
    }
    let leap = |y: i64| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let dim = [31, if leap(year) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&month) || day < 1 || day > dim[(month - 1) as usize] || hour > 23 || minute > 59 || second > 59 || year < 1 {
        return Err(invalid());
    }
    match offset {
        Some(off) => {
            // days from civil (Howard Hinnant), proleptic Gregorian
            let y = if month <= 2 { year - 1 } else { year };
            let era = y.div_euclid(400);
            let yoe = y - era * 400;
            let mp = (month + 9) % 12;
            let doy = (153 * mp + 2) / 5 + day - 1;
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            let days = era * 146097 + doe - 719468;
            let micros = ((days * 86400 + hour * 3600 + minute * 60 + second - off) as i128) * 1_000_000 + micro as i128;
            Ok(micros as f64 / 1e6)
        }
        None => {
            // SAFETY: mktime reads and normalizes the zeroed tm.
            let t = unsafe {
                let mut tm: libc::tm = std::mem::zeroed();
                tm.tm_year = (year - 1900) as i32;
                tm.tm_mon = (month - 1) as i32;
                tm.tm_mday = day as i32;
                tm.tm_hour = hour as i32;
                tm.tm_min = minute as i32;
                tm.tm_sec = second as i32;
                tm.tm_isdst = -1;
                libc::mktime(&mut tm)
            };
            Ok(t as f64 + micro as f64 / 1e6)
        }
    }
}

fn release_inner(env: &dyn BackendEnv, t: &mut Turn) -> Res<Val> {
    // Open WebUI's installed Ollama adapter overrides per-request keep_alive with the saved model
    // policy. Use the same empty-request lease operation as Earendel's resident manager, only
    // after owned tasks have stopped.
    let a = env.attrs();
    if truthy(&a.get("unsafe")?) {
        return Ok(Val::Bool(false));
    }
    let touched = set_items(&a.get("touched")?);
    if touched.is_empty() || truthy(&a.get("defer_lease")?) {
        return Ok(Val::Bool(true));
    }
    if !truthy(&env.me().available(&a.get("headers")?, t)?) {
        return Ok(Val::Bool(false));
    }
    let adjust = || -> PyResult<bool> {
        let engine = earendel_address::url();
        let ps = HttpRequest::get(format!("{engine}/api/ps"), 2.0);
        let listed = io::loads_bytes(&env.urlopen(&ps)?)?;
        let mut resident = Vec::new();
        for m in iterate(&get_or(&listed, "models", Val::List(vec![]))?)? {
            resident.push(item(&m, "name")?);
        }
        for model in touched.iter().filter(|m| resident.iter().any(|r| eq(r, m))) {
            let request = HttpRequest {
                url: format!("{engine}/api/generate"),
                method: None,
                data: Some(dumps(&dict(vec![("model", model.clone()), ("keep_alive", s("5s")), ("stream", Val::Bool(false))])).into_bytes()),
                headers: vec![("Content-Type".into(), "application/json".into())],
                timeout: Some(3.0),
                as_request: true,
                read_limit: None,
            };
            if !matches!(get(&io::loads_bytes(&env.urlopen(&request)?)?, "done")?, Val::Bool(true)) {
                return Ok(false);
            }
        }
        let models = get_or(&io::loads_bytes(&env.urlopen(&ps)?)?, "models", Val::List(vec![]))?;
        for model in iterate(&models)? {
            let name = get(&model, "name")?;
            if touched.iter().any(|m| eq(m, &name)) {
                let expires = item(&model, "expires_at")?;
                let Val::Str(expires) = &expires else {
                    return Err(PyExc::new("AttributeError", "object has no attribute 'replace'"));
                };
                let expiry = iso_timestamp(&expires.replace('Z', "+00:00"))?;
                if expiry > io::now() + 15.0 {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    };
    match t.awaited(|| adjust().map_err(Raise::from)) {
        Ok(v) => Ok(Val::Bool(v)),
        Err(e) if e.is_any(&["OSError", "ValueError", "KeyError"]) => Ok(Val::Bool(false)),
        Err(e) => Err(e),
    }
}

/// `await close()`.
pub fn close(env: &dyn BackendEnv, t: &mut Turn) -> Res<Val> {
    let mut ok = env.me().stop(t)?;
    if truthy(&ok) {
        ok = env.me().release_resources(t)?;
    }
    env.socket_close(t)?;
    if truthy(&ok) {
        env.attrs().set("headers", Val::Dict(vec![]))?;
    }
    Ok(ok)
}

fn cancelled(runner: &dyn RunnerRef) -> Res<()> {
    let reason = runner.stop_reason()?;
    if truthy(&reason) {
        return Err(Raise::Case("cancelled".into(), reason));
    }
    Ok(())
}

fn user_activity(runner: &dyn RunnerRef) -> Raise {
    match runner.set_stop_reason(s("user_activity")) {
        Ok(()) => Raise::case("cancelled", "user_activity"),
        Err(e) => e.into(),
    }
}

fn py_len(v: &Val) -> PyResult<usize> {
    match v {
        Val::List(items) => Ok(items.len()),
        Val::Dict(pairs) => Ok(pairs.len()),
        Val::Str(t) => Ok(t.chars().count()),
        other => Err(PyExc::new("TypeError", format!("object of type '{}' has no len()", val::type_name(other)))),
    }
}

fn concat(a: &Val, b: Vec<Val>) -> PyResult<Val> {
    match a {
        Val::List(items) => {
            let mut out = items.clone();
            out.extend(b);
            Ok(Val::List(out))
        }
        other => Err(PyExc::new("TypeError", format!("can only concatenate list (not \"{}\") to list", val::type_name(other)))),
    }
}

fn str_of(v: &Val) -> PyResult<String> {
    match v {
        Val::Str(t) => Ok(t.clone()),
        other => Err(PyExc::new("TypeError", format!("can only concatenate str (not \"{}\") to str", val::type_name(other)))),
    }
}

/// `str * n`.
fn repeat(text: &str, n: &Val) -> PyResult<String> {
    let count = match n {
        Val::Bool(b) => *b as i64,
        Val::Int(i) => num_traits::ToPrimitive::to_i64(i).unwrap_or(i64::MAX),
        other => return Err(PyExc::new("TypeError", format!("can't multiply sequence by non-int of type '{}'", val::type_name(other)))),
    };
    Ok(text.repeat(count.clamp(0, 1 << 20) as usize))
}

/// The artifact checks of `execute` inside `try: ... except (ValueError, KeyError, UnicodeError)`.
fn artifact_valid(case: &Val, contract: &Val, payload: &[u8]) -> Res<bool> {
    let kind = item(case, "artifact")?;
    if eq(&kind, &s(".pdf")) {
        let expected = iterate(&item(case, "expected")?)?;
        if expected.is_empty() {
            return Ok(true);
        }
        let text = match crate::pdf::pdf_text(payload) {
            Ok(t) => t,
            Err(_) => return Err(PyExc::new("ValueError", "pdf").into()),
        };
        if text.trim().is_empty() {
            return Err(Raise::case("failed", "pdf_without_text"));
        }
        for wanted in expected {
            let Val::Str(w) = &wanted else { return Err(PyExc::new("TypeError", "'in <string>' requires string as left operand").into()) };
            if !text.contains(w.as_str()) {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    if eq(&kind, &s(".csv")) {
        let text = std::str::from_utf8(payload).map_err(|_| PyExc::new("UnicodeDecodeError", "utf-8-sig"))?;
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let rows = pycompat::csv::read_all(text, &pycompat::csv::Dialect::default()).map_err(|e| PyExc::new("Error", e.to_string()))?;
        let rows = Val::List(rows.into_iter().map(|r| Val::List(r.into_iter().map(Val::Str).collect())).collect());
        return Ok(eq(&rows, &item(case, "expected")?));
    }
    let skill = truthy(&get(case, "skill")?);
    if skill && eq(&get(contract, "skill_id")?, &s("frontend.prototype.create")) {
        let decoded = std::str::from_utf8(payload).map_err(|_| PyExc::new("UnicodeDecodeError", "utf-8"))?;
        let stripped = pyre!(r"<script.*?</script>|<style.*?</style>|<[^>]*>", S).sub(" ", decoded, 0);
        let visible = crate::html::unescape(&stripped).map_err(|_| PyExc::new("ValueError", "Exceeds the limit (4300 digits) for integer string conversion"))?;
        let contract_json = io::val_to_value(contract);
        if !report::prototype_fixture_matches(Some(payload), &contract_json, &get(case, "prototype_expect")?) {
            return Ok(false);
        }
        for wanted in iterate(&item(case, "expected")?)? {
            let Val::Str(w) = &wanted else { return Err(PyExc::new("TypeError", "'in <string>' requires string as left operand").into()) };
            if !visible.contains(w.as_str()) {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    if skill {
        let expected = item(case, "expected")?;
        let Val::Str(expected) = &expected else {
            return Err(PyExc::new("AttributeError", "object has no attribute 'encode'").into());
        };
        return Ok(payload == expected.as_bytes());
    }
    let decoded = std::str::from_utf8(payload).map_err(|_| PyExc::new("UnicodeDecodeError", "utf-8"))?;
    Ok(eq(&s(pycompat::text::strip(decoded)), &item(case, "expected")?))
}

/// `await execute(case, runner)`.
pub fn execute(env: &dyn BackendEnv, case: &Val, runner: &dyn RunnerRef, t: &mut Turn) -> Res<Val> {
    let a = env.attrs();
    let chat = env.chat();
    // The check's own step, kept for a case that does not pass (`case_evidence`).
    a.set("case_step", s("prepare"))?;
    cancelled(runner)?;
    let mut memory = t.awaited(|| env.memory_admission().map_err(Raise::from))?;
    // A runner-loaded model has a five-second lease. Give macOS a bounded chance to reclaim it
    // before attempting the next case; never force evict.
    let idle = truthy(&get(case, "idle")?);
    let half = val::to_float(&item(case, "timeout")?)? / 2.0;
    let until = io::monotonic() + if half < 15.0 { half } else { 15.0 };
    while !truthy(&item(&memory, "allowed")?) && !idle && io::monotonic() < until {
        cancelled(runner)?;
        t.sleep(0.5)?;
        memory = t.awaited(|| env.memory_admission().map_err(Raise::from))?;
    }
    if !truthy(&item(&memory, "allowed")?) && !idle {
        return Err(Raise::case("skipped", "memory_unavailable"));
    }
    // Detect user tasks arriving directly at Open WebUI too, before every dispatch.
    if !truthy(&env.me().available(&a.get("headers")?, t)?) {
        return Err(user_activity(runner));
    }
    let model = if truthy(&get(case, "medium")?) { CHAT_MODELS[1] } else { CHAT_MODELS[0] };
    let diagnostics = env.diagnostics();
    let observation = t.awaited(|| diagnostics.sample(model).map_err(Raise::from))?;
    runner.sample(observation.clone())?;
    if idle {
        let idle_seconds = get_or(case, "idle_seconds", int(3))?;
        let interval = val::to_float(&get_or(case, "sample_interval_seconds", int(3))?)?;
        let until = io::monotonic() + val::to_float(&idle_seconds)?;
        let mut after = observation.clone();
        let mut count = 1i64;
        while io::monotonic() < until {
            let next_sample = until.min(io::monotonic() + interval);
            while io::monotonic() < next_sample {
                cancelled(runner)?;
                t.sleep(0.2f64.min((next_sample - io::monotonic()).max(0.0)))?;
            }
            if !truthy(&env.me().available(&a.get("headers")?, t)?) {
                return Err(user_activity(runner));
            }
            after = t.awaited(|| diagnostics.sample(model).map_err(Raise::from))?;
            runner.sample(after.clone())?;
            count += 1;
        }
        for sample in iterate(&runner.samples()?)? {
            if get(&sample, "model_resident")?.is_none() {
                return Err(Raise::case("unobservable", "residency_unavailable"));
            }
        }
        return Ok(dict(vec![
            ("sample_count", int(count)),
            ("resident_before", item(&observation, "model_resident")?),
            ("resident_after", item(&after, "model_resident")?),
            ("idle_seconds", idle_seconds),
        ]));
    }
    if !matches!(get(&observation, "model_downloaded")?, Val::Bool(true)) {
        return Err(Raise::case("skipped", "model_not_downloaded"));
    }
    let artifact = truthy(&get(case, "artifact")?);
    if artifact {
        let tools = env.request("GET", "/api/v1/tools/", None, t)?;
        let mut found = false;
        for tool in iterate(&tools)? {
            if eq(&get(&tool, "id")?, &s("write_file")) {
                found = true;
                break;
            }
        }
        if !found {
            return Err(Raise::case("skipped", "tool_unavailable"));
        }
    }
    let mut prompt = str_of(&item(case, "prompt")?)?;
    let repeats = get(case, "repeat")?;
    if truthy(&repeats) {
        prompt = format!("{prompt}\n{}\nCodice finale: FINE-307.", repeat("Nota sintetica senza dati personali.\n", &repeats)?);
    }
    let (user_id, assistant_id) = (uuid_str(), uuid_str());
    let mut content = s(&prompt);
    let image = truthy(&get(case, "image")?);
    if image {
        content = Val::List(vec![
            dict(vec![("type", s("text")), ("text", s(&prompt))]),
            dict(vec![
                ("type", s("image_url")),
                ("image_url", dict(vec![("url", s(&format!("data:image/png;base64,{}", crate::socket::b64(&red_png()))))])),
            ]),
        ]);
    }
    let followup = truthy(&get(case, "followup")?);
    let prior = if followup { a.get("history")? } else { Val::List(vec![]) };
    let messages = concat(&prior, vec![dict(vec![("role", s("user")), ("content", content.clone())])])?;
    let user = dict(vec![
        ("id", s(&user_id)),
        ("role", s("user")),
        ("content", content),
        ("parentId", if followup { a.get("parent")? } else { Val::Null }),
        ("childrenIds", Val::List(vec![s(&assistant_id)])),
        ("timestamp", int(io::now() as i64)),
    ]);
    let body = dict(vec![
        ("model", s(model)),
        ("messages", messages.clone()),
        ("stream", Val::Bool(true)),
        ("chat_id", a.get("chat_id")?),
        ("id", s(&assistant_id)),
        ("assistant_message_id", s(&assistant_id)),
        ("session_id", a.get("sid")?),
        ("user_message", user),
        (
            "features",
            dict(vec![("web_search", Val::Bool(false)), ("memory", Val::Bool(false)), ("image_generation", Val::Bool(false)), ("code_interpreter", Val::Bool(false))]),
        ),
        ("params", dict(vec![("temperature", int(0))])),
        ("tool_ids", Val::List(if artifact { vec![s("write_file")] } else { vec![] })),
    ]);
    let mut touched = set_items(&a.get("touched")?);
    if !touched.iter().any(|m| eq(m, &s(model))) {
        touched.push(s(model));
    }
    a.set("touched", set_val(touched))?;
    let raw = dumps(&body).into_bytes();
    cancelled(runner)?;
    let headers = a.get("headers")?;
    let run_id = a.get("run_id")?;
    let (forward, request_id) = env.start_forward("/api/chat/completions", &headers, &raw, &body, &run_id)?;
    // Until the host takes the message: its routing included.
    a.set("case_step", s("forward"))?;
    // await asyncio.shield(self.forward)
    while !chat.forward_done(&forward)? {
        t.sleep(0.02)?;
    }
    let sink = chat.forward_result(&forward)?;
    if !sink.starts_with(b"HTTP/1.1 200") {
        return Err(PyExc::new("RuntimeError", &forward_refusal(&sink)).into());
    }
    let assistant = s(&assistant_id);
    env.set_turn(&assistant)?;
    a.set("case_step", s("answer"))?;
    if truthy(&get(case, "cancel")?) {
        let busy = match env.turn()? {
            Some(turn) => chat.turn_busy(&turn)?,
            None => false,
        };
        if !busy {
            return Err(Raise::case("unobservable", "completed_before_stop"));
        }
        let started = io::monotonic();
        if !truthy(&env.me().stop(t)?) {
            return Err(Raise::case("failed", "stop_unacknowledged"));
        }
        let outcome = match env.turn()? {
            Some(turn) => chat.turn_get(&turn, "outcome")?,
            None => return Err(PyExc::new("AttributeError", "'NoneType' object has no attribute 'get'").into()),
        };
        if !eq(&outcome, &s("annullata")) {
            return Err(Raise::case("unobservable", "completed_before_stop"));
        }
        let after = t.awaited(|| diagnostics.sample(model).map_err(Raise::from))?;
        runner.sample(after)?;
        return Ok(dict(vec![
            ("request_id", request_id),
            ("stop_acknowledged", Val::Bool(true)),
            ("stop_ms", Val::Float(val::round_to((io::monotonic() - started) * 1000.0, 3))),
        ]));
    }
    loop {
        let busy = match env.turn()? {
            Some(turn) => chat.turn_busy(&turn)?,
            None => false,
        };
        if !busy {
            break;
        }
        cancelled(runner)?;
        t.sleep(0.15)?;
    }
    cancelled(runner)?;
    a.set("case_step", s("check"))?;
    let chat_id = a.get("chat_id")?;
    let message = chat.fetch_message(&chat_id, &assistant, &headers, t)?;
    if !truthy(&message) {
        return Err(Raise::case("unobservable", "message_unavailable"));
    }
    let succeeded = match env.turn()? {
        Some(turn) => eq(&chat.turn_get(&turn, "outcome")?, &s("risposta")),
        None => false,
    };
    if !succeeded {
        return Err(Raise::case("failed", "backend_not_succeeded"));
    }
    let prose = chat.prose_of(&message)?;
    let text = match &prose {
        Val::List(items) if !items.is_empty() => items[0].clone(),
        _ => return Err(PyExc::new("IndexError", "tuple index out of range").into()),
    };
    a.set("history", concat(&messages, vec![dict(vec![("role", s("assistant")), ("content", text.clone())])])?)?;
    a.set("parent", assistant.clone())?;
    let mut evidence = dict(vec![("request_id", request_id), ("model", s(model))]);
    for (key, value) in val::items(&usage_evidence(&message))? {
        evidence.set(&key, value);
    }
    if let Val::Dict(seen) = &case_evidence(env)? {
        for (key, value) in seen.iter().filter(|(k, _)| k == "route") {
            evidence.set(key, value.clone());
        }
    }
    if image {
        let png = red_png();
        evidence.set("fixture_sha256", s(&pycompat::text::sha256_hex(&png)));
        evidence.set("fixture_bytes", int(png.len() as i64));
    }
    if artifact {
        let contract = if truthy(&get(case, "skill")?) { chat.requested_file(&body)? } else { dict(vec![("suffix", item(case, "artifact")?)]) };
        let cards = chat.verify_file_message(&message, &contract, &headers, t)?;
        if !truthy(&cards) || py_len(&cards)? != 1 {
            return Err(Raise::case("failed", "artifact_receipt_or_bytes"));
        }
        let card = iterate(&cards)?.remove(0);
        let path = format!("/api/v1/files/{}/content", report::py_str(&item(&card, "id")?));
        let (status, payload) = chat.exchange("GET", &path, &headers, None, None, t)?;
        if !eq(&status, &int(200)) {
            return Err(Raise::case("failed", "artifact_retrieval"));
        }
        // Verify the second retrieval too, not merely the earlier verifier result.
        let proofs = chat.receipts(&message)?;
        let proof = match &proofs {
            Val::List(items) if !items.is_empty() => items[0].clone(),
            _ => return Err(PyExc::new("IndexError", "list index out of range").into()),
        };
        let digest = pycompat::text::sha256_hex(&payload);
        if !eq(&int(payload.len() as i64), &item(&card, "size")?) || !eq(&s(&digest), &item(&proof, "sha256")?) {
            return Err(Raise::case("failed", "artifact_changed"));
        }
        let valid = match artifact_valid(case, &contract, &payload) {
            Ok(v) => v,
            Err(e) if e.is_any(&["ValueError", "KeyError", "UnicodeError"]) => false,
            Err(e) => return Err(e),
        };
        if !valid {
            return Err(Raise::case("failed", "artifact_content"));
        }
        let name = format!("fixture-{}{}", str_of(&item(case, "id")?)?, str_of(&item(case, "artifact")?)?);
        report::atomic(&runner.root()?.join(report::py_str(&run_id)).join(name), &payload)?;
        // Replay identical action through production idempotency path.
        let replay = chat.complete("/api/chat/completions", &headers, &raw, &body, &run_id, t)?;
        let after = chat.fetch_message(&chat_id, &assistant, &headers, t)?;
        if !replay.starts_with(b"HTTP/1.1 200") || !eq(&chat.receipts(&after)?, &chat.receipts(&message)?) || chat.active_busy(&assistant)? {
            return Err(Raise::case("failed", "duplicate_replay"));
        }
        evidence.set("bytes", int(payload.len() as i64));
        evidence.set("sha256", s(&digest));
        evidence.set("artifacts", int(1));
        evidence.set("duplicate_replay", Val::Bool(true));
    } else {
        let expected = item(case, "expected")?;
        let text = match &text {
            Val::Str(t) => t.clone(),
            other => return Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'strip'", val::type_name(other))).into()),
        };
        let actual = if matches!(expected, Val::Dict(_)) {
            io::loads_str(&normalized(&text)).unwrap_or(Val::Null)
        } else {
            s(&normalized(&text))
        };
        if !eq(&actual, &expected) {
            return Err(Raise::case("failed", "deterministic_mismatch"));
        }
        evidence.set("matched", Val::Bool(true));
    }
    let after = t.awaited(|| diagnostics.sample(model).map_err(Raise::from))?;
    runner.sample(after)?;
    Ok(evidence)
}

/// The case's model loaded before the case's time starts (founder, 2026-12-09): run12's Inkling 2 Mini took 13.5 s
/// of «medium»'s 65 s to load cold from the external disk. `bound` is the run's remaining time. Nothing here
/// fails the case: a check that cannot load (memory, a person's task, a model not downloaded, a stop) leaves
/// it to `execute`, which says why. Evidence: `model_ready` («resident», «loaded», «not_loaded»), `load_ms`, and the
/// disk the model's file is on (`load_disk` «internal» or «external»; `load_volume` names it, kept out of exports).
pub fn load_case_model(env: &dyn BackendEnv, case: &Val, runner: &dyn RunnerRef, bound: f64, t: &mut Turn) -> Res<Val> {
    let mut found = Val::Dict(vec![]);
    if truthy(&get(case, "idle")?) || bound <= 0.0 || truthy(&runner.stop_reason()?) {
        return Ok(found);
    }
    // Memory first, with the same bounded wait as `execute` (else that wait, and the load after it, fall
    // inside the case's limit).
    let mut memory = t.awaited(|| env.memory_admission().map_err(Raise::from))?;
    let half = val::to_float(&item(case, "timeout")?)? / 2.0;
    let until = io::monotonic() + half.min(15.0).min(bound);
    while !truthy(&item(&memory, "allowed")?) && io::monotonic() < until && !truthy(&runner.stop_reason()?) {
        t.sleep(0.5)?;
        memory = t.awaited(|| env.memory_admission().map_err(Raise::from))?;
    }
    if !truthy(&item(&memory, "allowed")?) || !truthy(&env.me().available(&env.attrs().get("headers")?, t)?) {
        return Ok(found);
    }
    let model = if truthy(&get(case, "medium")?) { CHAT_MODELS[1] } else { CHAT_MODELS[0] };
    let diagnostics = env.diagnostics();
    let before = t.awaited(|| diagnostics.sample(model).map_err(Raise::from))?;
    if !matches!(get(&before, "model_downloaded")?, Val::Bool(true)) {
        return Ok(found);
    }
    if matches!(get(&before, "model_resident")?, Val::Bool(true)) {
        found.set("model_ready", s("resident"));
        return Ok(found);
    }
    let engine = earendel_address::url();
    if let Some(path) = model_file(env, &engine, model) {
        let path = std::fs::canonicalize(&path).map(|p| p.to_string_lossy().into_owned()).unwrap_or(path);
        let (disk, volume) = disk_of(&path);
        found.set("load_disk", s(disk));
        found.set("load_volume", s(&volume));
    }
    // A one-token chat, not an empty preload: the engine defers an empty preload of a level its one-model
    // plan does not hold (run14: «it yields its room to Heavy»), while a chat that names the model is the
    // person's pick and loads it, as the case's own message would. No `think`: the model's default level
    // with a one-token bound (at «off» Inkling's reasoning floor would be added to it).
    let request = |left: f64| HttpRequest {
        url: format!("{engine}/api/chat"),
        method: None,
        data: Some(
            dumps(&dict(vec![
                ("model", s(model)),
                ("messages", Val::List(vec![dict(vec![("role", s("user")), ("content", s("ok"))])])),
                ("stream", Val::Bool(false)),
                ("options", dict(vec![("num_predict", int(1))])),
            ]))
            .into_bytes(),
        ),
        headers: vec![("Content-Type".into(), "application/json".into())],
        timeout: Some(left.max(1.0)),
        as_request: true,
        read_limit: None,
    };
    // The run's release gives it the five-second lease, whatever the case does next.
    let a = env.attrs();
    let mut touched = set_items(&a.get("touched")?);
    if !touched.iter().any(|m| eq(m, &s(model))) {
        touched.push(s(model));
    }
    a.set("touched", set_val(touched))?;
    let started = io::monotonic();
    let attempts = std::cell::Cell::new(0i64);
    let ready = until_loaded(
        t,
        bound,
        1.0,
        &|| Ok(truthy(&runner.stop_reason()?)),
        &mut || {
            attempts.set(attempts.get() + 1);
            env.urlopen_background(request(bound - (io::monotonic() - started)))
        },
        &mut |t| {
            let after = t.awaited(|| diagnostics.sample(model).map_err(Raise::from))?;
            Ok(matches!(get(&after, "model_resident")?, Val::Bool(true)))
        },
    )?;
    found.set("load_ms", int(((io::monotonic() - started) * 1000.0).round() as i64));
    found.set("load_attempts", int(attempts.get()));
    found.set("model_ready", s(if ready { "loaded" } else { "not_loaded" }));
    Ok(found)
}

/// How many times the check sends its load: enough for a passing «model limit reached» (run13: Qwen3-VL still
/// leaving), not the whole run when the engine refuses the model or answers with another in its place.
pub const LOAD_ATTEMPTS: i64 = 3;

/// Sends the load (`start`) and waits for its answer, then looks whether the model is resident; until it is,
/// sends it again after `pause`, at most [`LOAD_ATTEMPTS`] times, while `bound` seconds last and no stop came.
/// True once resident.
pub fn until_loaded(
    t: &mut Turn,
    bound: f64,
    pause: f64,
    stopped: &dyn Fn() -> Res<bool>,
    start: &mut dyn FnMut() -> std::sync::mpsc::Receiver<PyResult<Vec<u8>>>,
    resident: &mut dyn FnMut(&mut Turn) -> Res<bool>,
) -> Res<bool> {
    let began = io::monotonic();
    let left = |now: f64| bound - (now - began);
    let mut sent = 0;
    while sent < LOAD_ATTEMPTS && left(io::monotonic()) > 0.0 && !stopped()? {
        sent += 1;
        let answer = start();
        while matches!(answer.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
            if left(io::monotonic()) <= 0.0 || stopped()? {
                return Ok(false);
            }
            t.sleep(0.05)?;
        }
        if resident(t)? {
            return Ok(true);
        }
        t.sleep(pause.min(left(io::monotonic()).max(0.0)))?;
    }
    Ok(false)
}

/// The file the engine serves `model` from (`/earendel/engine`), when it says.
fn model_file(env: &dyn BackendEnv, engine: &str, model: &str) -> Option<String> {
    let status = io::loads_bytes(&env.urlopen(&HttpRequest::get(format!("{engine}/earendel/engine"), 2.0)).ok()?).ok()?;
    let Some(Val::List(models)) = status.get("models") else { return None };
    let entry = models.iter().find(|m| m.get("name").and_then(Val::as_str) == Some(model))?;
    entry.get("model").and_then(Val::as_str).map(str::to_string)
}

/// Which disk a model file is on: «external» and the volume's name under `/Volumes`, else the Mac's own disk.
pub fn disk_of(path: &str) -> (&'static str, String) {
    match path.strip_prefix("/Volumes/").and_then(|rest| rest.split('/').next()).filter(|v| !v.is_empty()) {
        Some(volume) => ("external", volume.to_string()),
        None => ("internal", "Mac".to_string()),
    }
}

/// What the check saw of the case so far: its own step, and the turn's phase and route when the host
/// has one (a case still routing has none yet).
pub fn case_evidence(env: &dyn BackendEnv) -> Res<Val> {
    let mut found = Val::Dict(vec![]);
    if let Val::Str(step) = &env.attrs().get("case_step")? {
        found.set("step", s(step));
    }
    // The turn is this case's only once the forward returned (`set_turn`): before, it is the previous case's.
    let this_case = matches!(found.get("step").and_then(Val::as_str), Some("answer" | "check"));
    if let Some(turn) = env.turn()?.filter(|_| this_case) {
        for key in ["phase", "route"] {
            if let Val::Str(value) = &env.chat().turn_get(&turn, key)? {
                if !value.is_empty() {
                    found.set(key, s(value));
                }
            }
        }
    }
    Ok(found)
}

/// The answer's size from its saved message: `answer_tokens` (the usage's output tokens, the whole turn's with its
/// tool calls; else the completion or eval count) and
/// `reasoning_chars`, the length of the reasoning it kept (the engine counts no reasoning tokens apart). Earendel's
/// saved replies held no reasoning in 300 chats of a real profile (2026-12-09): a missing `reasoning_chars` proves
/// nothing; a reply that reasoned shows as `answer_tokens` far above its few words.
pub fn usage_evidence(message: &Val) -> Val {
    let mut found = Val::Dict(vec![]);
    let Val::Dict(_) = message else { return found };
    let usage = message.get("usage").cloned().unwrap_or(Val::Null);
    let tokens = ["output_tokens", "completion_tokens", "eval_count"].iter().filter_map(|k| usage.get(k)).find(|v| matches!(v, Val::Int(_))).cloned();
    if let Some(tokens) = tokens {
        found.set("answer_tokens", tokens);
    }
    let mut chars = 0usize;
    let mut reasoned = false;
    if let Some(Val::List(items)) = message.get("output") {
        for item in items.iter().filter(|i| i.get("type").and_then(Val::as_str) == Some("reasoning")) {
            reasoned = true;
            for key in ["content", "summary"] {
                if let Some(Val::List(parts)) = item.get(key) {
                    chars += parts.iter().filter_map(|p| p.get("text").and_then(Val::as_str)).map(|t| t.chars().count()).sum::<usize>();
                }
            }
        }
    }
    if reasoned {
        found.set("reasoning_chars", int(chars as i64));
    }
    found
}

/// What a refused forward said: its status line and the first 200 characters of its body.
fn forward_refusal(sink: &[u8]) -> String {
    if sink.is_empty() {
        return "forward: no answer".into();
    }
    let text = String::from_utf8_lossy(sink);
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.lines().next().unwrap_or("").trim();
    let body: String = body.trim().chars().take(200).collect();
    if body.is_empty() { format!("forward: {status}") } else { format!("forward: {status} {body}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Founder, 2026-12-09: the check wants a real text layer, no OCR. A PDF that only shows the words fails and says why.
    #[test]
    fn a_pdf_without_a_text_layer_fails_saying_so() {
        let case = dict(vec![("artifact", s(".pdf")), ("expected", Val::List(vec![s("VERIFICA-307")]))]);
        let drawn = crate::pdf::test_pdf("0 0 1 rg 72 600 300 100 re f");
        match artifact_valid(&case, &Val::Null, &drawn) {
            Err(Raise::Case(outcome, reason)) => assert_eq!((outcome.as_str(), report::py_str(&reason).as_str()), ("failed", "pdf_without_text")),
            other => panic!("{other:?}"),
        }
        let written = crate::pdf::test_pdf("BT /F1 12 Tf 72 720 Td (Codice VERIFICA-307.) Tj ET");
        assert!(matches!(artifact_valid(&case, &Val::Null, &written), Ok(true)));
    }

    /// The answer's size goes into the evidence: its tokens from the saved message's usage, and how long its
    /// reasoning was (the engine counts no reasoning tokens apart, so the characters it kept).
    #[test]
    fn the_answer_tokens_and_reasoning_length_come_from_the_saved_message() {
        let message = io::loads_str(r#"{"usage": {"output_tokens": 840, "completion_tokens": 9, "eval_count": 9},
            "output": [{"type": "reasoning", "content": [{"type": "output_text", "text": "abcdef"}]},
                       {"type": "message", "content": [{"type": "output_text", "text": "MEDIUM-307"}]}]}"#).unwrap();
        let found = usage_evidence(&message);
        assert_eq!(found.get("answer_tokens").and_then(|v| v.as_exact_int().cloned()), Some(840.into()));
        assert_eq!(found.get("reasoning_chars").and_then(|v| v.as_exact_int().cloned()), Some(6.into()));
        let plain = io::loads_str(r#"{"usage": {"eval_count": 3}, "output": [{"type": "message", "content": [{"type": "output_text", "text": "391"}]}]}"#).unwrap();
        let found = usage_evidence(&plain);
        assert_eq!(found.get("answer_tokens").and_then(|v| v.as_exact_int().cloned()), Some(3.into()));
        assert!(found.get("reasoning_chars").is_none());
        assert!(matches!(&usage_evidence(&Val::Null), Val::Dict(d) if d.is_empty()));
    }

    /// Live, run13/run14 (2026-12-09): the engine answers an empty preload «deferred» (one model: Light yields to Heavy)
    /// or fails it («model limit reached» while another model still leaves), and the case then loaded the model inside
    /// its own limit. The check waits until the model is resident, sending its load again while the run has time.
    #[test]
    fn the_load_waits_until_the_model_is_resident() {
        use std::cell::Cell;
        let mut t = Turn::free(crate::rt::Cancel::none());
        let mut answered = || {
            let (send, answer) = std::sync::mpsc::channel();
            send.send(Ok(b"{}".to_vec())).unwrap();
            answer
        };
        // Resident at the third look: three loads sent, ready.
        let (sent, looks) = (Cell::new(0), Cell::new(0));
        let ready = until_loaded(&mut t, 10.0, 0.01, &|| Ok(false), &mut || { sent.set(sent.get() + 1); answered() }, &mut |_| {
            looks.set(looks.get() + 1);
            Ok(looks.get() >= 3)
        }).unwrap();
        assert!(ready);
        assert_eq!(sent.get(), 3);
        // Never resident though the engine answers (a refusal, another model in its place): three tries, not the
        // whole run's time.
        sent.set(0);
        let ready = until_loaded(&mut t, 10.0, 0.01, &|| Ok(false), &mut || { sent.set(sent.get() + 1); answered() }, &mut |_| Ok(false)).unwrap();
        assert!(!ready);
        assert_eq!(sent.get(), LOAD_ATTEMPTS);
        // An answer that never comes: it gives up at the bound, not before and not long after.
        let (_keep, silent) = std::sync::mpsc::channel::<PyResult<Vec<u8>>>();
        let mut silent = Some(silent);
        let began = io::monotonic();
        let ready = until_loaded(&mut t, 0.3, 0.01, &|| Ok(false), &mut || silent.take().unwrap(), &mut |_| Ok(false)).unwrap();
        let took = io::monotonic() - began;
        assert!(!ready && (0.3..1.0).contains(&took), "{took}");
        // A stop ends the wait at once.
        let began = io::monotonic();
        let ready = until_loaded(&mut t, 10.0, 0.01, &|| Ok(true), &mut answered, &mut |_| Ok(false)).unwrap();
        assert!(!ready && io::monotonic() - began < 0.5);
    }

    /// The disk a model loads from: an external volume by name, else the Mac's own disk.
    #[test]
    fn the_disk_of_a_model_file() {
        assert_eq!(disk_of("/Volumes/M2 990 PRO/Earendel/models/inkling.gguf"), ("external", "M2 990 PRO".to_string()));
        assert_eq!(disk_of("/Users/x/Library/Application Support/Earendel/models/a.gguf"), ("internal", "Mac".to_string()));
        assert_eq!(disk_of("/Volumes/"), ("internal", "Mac".to_string()));
    }

    /// A refused forward says what came back: its status line and the start of its body (rc.12's check kept only
    /// «forward»).
    #[test]
    fn a_refused_forward_says_what_came_back() {
        let sink = b"HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\n\r\n{\"detail\":\"The selected model could not route this message.\"}";
        assert_eq!(super::forward_refusal(sink), "forward: HTTP/1.1 503 Service Unavailable {\"detail\":\"The selected model could not route this message.\"}");
        assert_eq!(super::forward_refusal(b""), "forward: no answer");
    }
}
