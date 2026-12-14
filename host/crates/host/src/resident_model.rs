//! Port of `scripts/resident_model.py`: remember selections and release pinned models when
//! Earendel closes.
//!
//! Preloading is exclusively performed by first-launch preparation. Never reload an evicted
//! model from a timer: that can queue behind a user's active generation.
//!
//! The Ollama HTTP calls, the system commands (`sysctl`, `vm_stat`, `pgrep`) and `sleep` go
//! through [`System`]; every module function a Python test may replace goes through
//! [`Resident`], whose [`Overrides`] are empty in production (see [`io`]).

pub mod io;

use io::{HttpRequest, Overrides, PyExc, PyResult, Val};
use serde_json::{json, Value};
use std::path::PathBuf;

/// `CHAT_MODELS`
pub const CHAT_MODELS: [&str; 3] = ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"];
/// `HOLD_SECONDS`: how often `hold` checks the app; two misses end it (~10 s after Quit, as the
/// host and the engine).
pub const HOLD_SECONDS: f64 = 5.0;

/// `TOUCH_PROMPT`: the readiness question `touch` asks.
pub const TOUCH_PROMPT: &str = "What is the capital of France? Answer with one word.";

/// `repr(str)` (CPython's quote choice and escapes).
pub fn py_repr_text(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if pycompat::text::is_printable(c) => out.push(c),
            c if (c as u32) < 0x100 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push(quote);
    out
}

/// `repr(value)` of a decoded JSON value.
pub fn py_repr_val(v: &Val) -> String {
    match v {
        Val::Null => "None".into(),
        Val::Bool(true) => "True".into(),
        Val::Bool(false) => "False".into(),
        Val::Int(i) => i.to_string(),
        Val::Float(f) if f.is_nan() => "nan".into(),
        Val::Float(f) if f.is_infinite() => if *f > 0.0 { "inf".into() } else { "-inf".into() },
        Val::Float(f) => pycompat::json::float_repr(*f, true),
        Val::Str(s) => py_repr_text(s),
        Val::List(items) => format!("[{}]", items.iter().map(py_repr_val).collect::<Vec<_>>().join(", ")),
        Val::Dict(pairs) => {
            format!("{{{}}}", pairs.iter().map(|(k, v)| format!("{}: {}", py_repr_text(k), py_repr_val(v))).collect::<Vec<_>>().join(", "))
        }
    }
}

/// `str(value)` of a decoded JSON value.
pub fn py_str_val(v: &Val) -> String {
    match v {
        Val::Str(s) => s.clone(),
        other => py_repr_val(other),
    }
}

/// The module globals: `OLLAMA_URL`, `CHAT_MODELS`, `DEFAULT_MODEL`, `NUM_CTX`, `HOLD_SECONDS`.
#[derive(Debug, Clone)]
pub struct Config {
    pub ollama_url: String,
    pub chat_models: Vec<String>,
    pub default_model: String,
    /// `NUM_CTX = CHAT_NUM_CTX` (kept as the Python value it is).
    pub num_ctx: Value,
    /// `MODEL_NUM_CTX` from chat_context: a model whose chat asks for another window is warmed at it.
    pub model_num_ctx: Vec<(String, i128)>,
    pub hold_seconds: f64,
}

impl Config {
    /// As the module computes them at import.
    pub fn from_env() -> PyResult<Config> {
        let url = std::env::var("OLLAMA_URL").unwrap_or_else(|_| earendel_address::url());
        let profile = crate::chat_context::Profile::from_env()?;
        Ok(Config {
            ollama_url: url.trim_end_matches('/').to_string(),
            chat_models: CHAT_MODELS.iter().map(|s| s.to_string()).collect(),
            default_model: CHAT_MODELS[0].to_string(),
            // `NUM_CTX = MINIMUM_NUM_CTX`: a model outside the table gets 256K like every service.
            num_ctx: json!(crate::chat_context::MINIMUM_NUM_CTX as i64),
            model_num_ctx: profile.model_num_ctx.clone(),
            hold_seconds: HOLD_SECONDS,
        })
    }

    /// The globals a bridge call carries (`state`), each falling back to the import-time value.
    pub fn from_state(state: &Value) -> PyResult<Config> {
        let mut c = Config::from_env()?;
        if let Some(u) = state["OLLAMA_URL"].as_str() {
            c.ollama_url = u.to_string();
        }
        if let Some(models) = state["CHAT_MODELS"].as_array() {
            c.chat_models = models.iter().filter_map(|m| m.as_str().map(str::to_string)).collect();
        }
        if let Some(d) = state["DEFAULT_MODEL"].as_str() {
            c.default_model = d.to_string();
        }
        if !state["NUM_CTX"].is_null() {
            c.num_ctx = state["NUM_CTX"].clone();
        }
        if let Some(h) = state["HOLD_SECONDS"].as_f64() {
            c.hold_seconds = h;
        }
        if let Some(table) = state["MODEL_NUM_CTX"].as_object() {
            c.model_num_ctx = table.iter().filter_map(|(m, n)| n.as_i64().map(|n| (m.clone(), i128::from(n)))).collect();
        }
        Ok(c)
    }

    /// `MODEL_NUM_CTX.get(model, NUM_CTX)`: the window the model's chat asks for, so warming does not reload it.
    pub fn num_ctx_for(&self, model: &str) -> Value {
        match self.model_num_ctx.iter().find(|(m, _)| m == model) {
            Some((_, n)) => json!(*n as i64),
            None => self.num_ctx.clone(),
        }
    }

    fn is_chat_model(&self, model: &str) -> bool {
        self.chat_models.iter().any(|m| m == model)
    }
}

/// The I/O this module does besides files: HTTP (`urllib.request.urlopen`), commands
/// (`subprocess.check_output`, `subprocess.run`) and `time.sleep`.
pub trait System {
    fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>> {
        io::native_urlopen(request)
    }
    /// `text`: the caller asked for `text=True` (the result is still bytes here).
    fn check_output(&self, argv: &[&str], text: bool, timeout: f64) -> PyResult<Vec<u8>> {
        let _ = text;
        io::native_check_output(argv, Some(timeout))
    }
    fn run(&self, argv: &[&str], timeout: f64) -> PyResult<io::Completed> {
        io::native_run(argv, None, true, Some(timeout))
    }
    fn sleep(&self, seconds: f64) -> PyResult<()> {
        io::sleep(seconds);
        Ok(())
    }
}

/// Native I/O (production).
pub struct Native;
impl System for Native {}

/// The test bridge: a Python replacement when the test patched the stdlib function, else native.
pub struct Bridged<'a>(pub &'a Overrides);

impl System for Bridged<'_> {
    fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>> {
        io::urlopen(self.0, request)
    }
    fn check_output(&self, argv: &[&str], text: bool, timeout: f64) -> PyResult<Vec<u8>> {
        match self.0.call("check_output", vec![json!(argv), json!(text), json!(timeout)]) {
            Some(r) => io::unhex(r?.as_str().unwrap_or("")).ok_or_else(|| PyExc::new("TypeError", "check_output replacement")),
            None => io::native_check_output(argv, Some(timeout)),
        }
    }
    fn run(&self, argv: &[&str], timeout: f64) -> PyResult<io::Completed> {
        match self.0.call("run", vec![json!(argv), Value::Null, json!(timeout)]) {
            Some(r) => completed(&r?),
            None => io::native_run(argv, None, true, Some(timeout)),
        }
    }
    fn sleep(&self, seconds: f64) -> PyResult<()> {
        match self.0.call("sleep", vec![json!(seconds)]) {
            Some(r) => r.map(|_| ()),
            None => {
                io::sleep(seconds);
                Ok(())
            }
        }
    }
}

/// A `CompletedProcess` as the guarded Python wrapper reports it.
pub fn completed(v: &Value) -> PyResult<io::Completed> {
    Ok(io::Completed {
        returncode: v["returncode"].as_i64().unwrap_or(0),
        stdout: io::unhex(v["stdout"].as_str().unwrap_or("")).unwrap_or_default(),
        stderr: io::unhex(v["stderr"].as_str().unwrap_or("")).unwrap_or_default(),
    })
}

/// The module: its globals, its I/O and the functions a test replaced.
pub struct Resident<'a> {
    pub cfg: Config,
    pub sys: &'a dyn System,
    pub over: &'a Overrides,
}

fn as_path(v: Value) -> PyResult<PathBuf> {
    io::path_param(&v).ok_or_else(|| PyExc::new("TypeError", "expected a path"))
}

/// `set(names)`: lists and dicts are unhashable (TypeError), as in Python.
fn as_set(names: Vec<Value>) -> PyResult<Vec<Value>> {
    for name in &names {
        let kind = match name {
            Value::Array(_) => "list",
            Value::Object(_) => "dict",
            _ => continue,
        };
        return Err(PyExc::new("TypeError", format!("unhashable type: '{kind}'")));
    }
    Ok(names)
}

/// `item in container` for JSON values compared as Python compares them (1 == 1.0 == True).
fn py_in(item: &Value, items: &[Value]) -> bool {
    items.iter().any(|v| py_eq(v, item))
}

pub fn py_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_) | Value::Bool(_), Value::Number(_) | Value::Bool(_)) => num(a) == num(b),
        _ => a == b,
    }
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

impl Resident<'_> {
    pub fn support_dir(&self) -> PyResult<PathBuf> {
        if let Some(r) = self.over.call("support_dir", vec![]) {
            return as_path(r?);
        }
        let path = io::support_dir();
        io::guard_path(&path)?;
        io::mkdir_parents(&path, 0o777)?;
        Ok(path)
    }

    pub fn state_path(&self) -> PyResult<PathBuf> {
        if let Some(r) = self.over.call("state_path", vec![]) {
            return as_path(r?);
        }
        Ok(self.support_dir()?.join("resident-model"))
    }

    pub fn log_path(&self) -> PyResult<PathBuf> {
        if let Some(r) = self.over.call("log_path", vec![]) {
            return as_path(r?);
        }
        Ok(self.support_dir()?.join("resident-model.log"))
    }

    pub fn record(&self, line: &str) -> PyResult<()> {
        if let Some(r) = self.over.call("record", vec![json!(line)]) {
            return r.map(|_| ());
        }
        let path = self.log_path()?;
        let fresh = !path.exists();
        let mut handle = io::open_append(&path)?;
        let text = format!("{}{}\n", io::utc_stamp(io::now()), pycompat::text::rstrip(line));
        std::io::Write::write_all(&mut handle, text.as_bytes()).map_err(|e| PyExc::from_io(&e, Some(&path)))?;
        drop(handle);
        if fresh {
            io::chmod(&path, 0o600)?;
        }
        Ok(())
    }

    pub fn remember(&self, model: &str) -> PyResult<()> {
        if let Some(r) = self.over.call("remember", vec![json!(model)]) {
            return r.map(|_| ());
        }
        if !self.cfg.is_chat_model(model) {
            return Ok(());
        }
        let path = self.state_path()?;
        io::write_text(&path, &format!("{model}\n"))?;
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).map_err(|e| PyExc::from_io(&e, Some(&path)))?.permissions().mode();
        if mode & 0o077 != 0 {
            io::chmod(&path, 0o600)?;
        }
        Ok(())
    }

    pub fn remembered(&self) -> PyResult<String> {
        if let Some(r) = self.over.call("remembered", vec![]) {
            return Ok(r?.as_str().unwrap_or("").to_string());
        }
        let path = self.state_path()?;
        if !path.is_file() {
            return Ok(self.cfg.default_model.clone());
        }
        let text = io::read_text(&path)?;
        let text = pycompat::text::strip(&text);
        Ok(if self.cfg.is_chat_model(text) { text.to_string() } else { self.cfg.default_model.clone() })
    }

    pub fn others(&self, active: &str) -> Vec<String> {
        if !self.cfg.is_chat_model(active) {
            return vec![];
        }
        self.cfg.chat_models.iter().filter(|m| *m != active).cloned().collect()
    }

    /// `post(body, timeout=30)`: the decoded JSON reply, `{}` for an empty one.
    pub fn post(&self, body: &Value, timeout: f64) -> PyResult<Value> {
        self.post_waiting(body, Some(timeout))
    }

    /// [`Resident::post`] with `None`: no time limit of its own. Loading and answering wait for the
    /// engine, which ends them with its own error; a dead engine closes the connection at once.
    pub fn post_waiting(&self, body: &Value, timeout: Option<f64>) -> PyResult<Value> {
        if let Some(r) = self.over.call("post", vec![body.clone(), json!(timeout)]) {
            return r;
        }
        let request = HttpRequest {
            url: format!("{}/api/generate", self.cfg.ollama_url),
            method: None,
            data: Some(pycompat::json::dumps(body).into_bytes()),
            headers: vec![("Content-Type".into(), "application/json".into())],
            timeout,
            as_request: true,
            read_limit: None,
        };
        let raw = io::decode_utf8(&self.sys.urlopen(&request)?)?;
        if raw.is_empty() {
            return Ok(json!({}));
        }
        Ok(io::val_to_value(&io::loads_str(&raw)?))
    }

    /// Load the model without generating. Ollama treats an empty request as a preload.
    pub fn warm(&self, model: &str) -> PyResult<()> {
        if let Some(r) = self.over.call("warm", vec![json!(model)]) {
            return r.map(|_| ());
        }
        self.post_waiting(&json!({"model": model, "keep_alive": -1, "options": {"num_ctx": self.cfg.num_ctx_for(model)}}), None)?;
        Ok(())
    }

    /// A loaded model is not a ready model: ask for one short, known answer (Hermes Agent's
    /// readiness rule; the MLX runners of 2026-10-16 loaded and then failed every generation).
    /// Raises RuntimeError with Ollama's reason or what the model wrote instead.
    pub fn touch(&self, model: &str) -> PyResult<String> {
        if let Some(r) = self.over.call("touch", vec![json!(model)]) {
            return Ok(earendel_core::py::py_str(&r?));
        }
        let body = json!({
            "model": model,
            "prompt": TOUCH_PROMPT,
            "stream": false,
            "think": false,
            "keep_alive": -1,
            "options": {"num_ctx": self.cfg.num_ctx_for(model), "temperature": 0, "num_predict": 16, "earendel_internal": true},
        });
        let reply = io::value_to_val(&self.post_waiting(&body, None)?);
        if let Some(error) = io::val_get(&reply, "error")? {
            if error.truthy() {
                return Err(PyExc::new("RuntimeError", py_str_val(error)));
            }
        }
        // `(reply.get("response") or "").strip()`
        let text = match io::val_get(&reply, "response")? {
            Some(Val::Str(s)) => pycompat::text::strip(s).to_string(),
            Some(v) if v.truthy() => {
                return Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'strip'", io::val_type(v))))
            }
            _ => String::new(),
        };
        let lower = pycompat::text::lower(&text);
        if !lower.contains("paris") && !lower.contains("parigi") {
            let message = if text.is_empty() {
                crate::language::tr("nessuna risposta").to_string()
            } else {
                crate::language::trf!("risposta inattesa {}", py_repr_text(pycompat::text::head(&text, 80)))
            };
            return Err(PyExc::new("RuntimeError", message));
        }
        Ok(text)
    }

    /// Hand the model back to the normal five-minute idle timer.
    ///
    /// keep_alive 0 would unload it even if Continue is using the same Ollama.
    pub fn soften(&self, model: &str) -> PyResult<()> {
        if let Some(r) = self.over.call("soften", vec![json!(model)]) {
            return r.map(|_| ());
        }
        self.post(&json!({"model": model, "keep_alive": "5m"}), 30.0)?;
        Ok(())
    }

    /// The names in `/api/ps` (any truthy JSON value, as Python keeps them).
    pub fn loaded_names(&self) -> PyResult<Vec<Value>> {
        if let Some(r) = self.over.call("loaded_names", vec![]) {
            return Ok(r?.as_array().cloned().unwrap_or_default());
        }
        let request = HttpRequest {
            url: format!("{}/api/ps", self.cfg.ollama_url),
            method: None,
            data: None,
            headers: vec![],
            timeout: Some(3.0),
            as_request: true,
            read_limit: None,
        };
        let payload = io::loads_str(&io::decode_utf8(&self.sys.urlopen(&request)?)?)?;
        let empty = Val::List(vec![]);
        let models = match io::val_get(&payload, "models")? {
            Some(m) if m.truthy() => m,
            _ => &empty,
        };
        let mut names = Vec::new();
        let items = io::iter_items(models)?;
        for item in items {
            if let Some(name) = io::val_get(item, "name")? {
                if name.truthy() {
                    names.push(io::val_to_value(name));
                }
            }
        }
        Ok(names)
    }

    pub fn dual_residency(&self) -> PyResult<bool> {
        if let Some(r) = self.over.call("dual_residency", vec![]) {
            return Ok(earendel_core::py::truthy(&r?));
        }
        let caught = |e: &PyExc| e.is("OSError") || e.is("ValueError") || e.is("SubprocessError");
        let memory = match self.sys.check_output(&["sysctl", "-n", "hw.memsize"], false, 5.0) {
            Ok(out) => match io::py_int_bytes(&out) {
                Some(m) => m,
                None => return Ok(false),
            },
            Err(e) if caught(&e) => return Ok(false),
            Err(e) => return Err(e),
        };
        if memory < 64 * 1024_i128.pow(3) || std::env::var("EARENDEL_MODEL_SLOTS").unwrap_or_else(|_| "2".into()) == "1" {
            return Ok(false);
        }
        // Avoid evicting Light to load Medium only to immediately evict Medium again.
        // Free/inactive/speculative pages plus the existing model allocation estimate
        // what startup can reuse. Ollama still makes the final admission decision.
        let caught = |e: &PyExc| e.is("OSError") || e.is("ValueError") || e.is("AttributeError") || e.is("SubprocessError");
        match self.reusable_memory() {
            Ok(enough) => Ok(enough),
            Err(e) if caught(&e) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn reusable_memory(&self) -> PyResult<bool> {
        let stats = io::decode_utf8(&self.sys.check_output(&["vm_stat"], true, 5.0)?)?;
        let stats = io::universal_newlines(&stats);
        let no_match = || PyExc::new("AttributeError", "'NoneType' object has no attribute 'group'");
        let page_size = pycompat::pyre!(r"page size of (\d+) bytes").search(&stats).ok_or_else(no_match)?;
        let page_size = io::py_int(page_size.group(1).unwrap_or("")).ok_or_else(|| PyExc::new("ValueError", "invalid literal for int()"))?;
        let mut pages: i128 = 0;
        for name in ["free", "inactive", "speculative"] {
            let pattern = pycompat::re::Re::compile(&format!(r"Pages {name}:\s+(\d+)"), 0);
            let found = pattern.search(&stats).ok_or_else(no_match)?;
            pages += io::py_int(found.group(1).unwrap_or("")).ok_or_else(|| PyExc::new("ValueError", "invalid literal for int()"))?;
        }
        let request = HttpRequest::get(format!("{}/api/ps", self.cfg.ollama_url), 3.0);
        let payload = io::loads_bytes(&self.sys.urlopen(&request)?)?;
        let empty = Val::List(vec![]);
        let models = io::val_get(&payload, "models")?.unwrap_or(&empty);
        let mut reusable = 0f64;
        let mut reusable_int: i128 = 0;
        let mut float = false;
        let items = io::iter_items(models)?;
        for item in items {
            let name = io::val_get(item, "name")?;
            let wanted = matches!(name, Some(Val::Str(n)) if self.cfg.chat_models.iter().take(2).any(|m| m == n));
            if !wanted {
                continue;
            }
            match io::val_get(item, "size")? {
                None => {}
                Some(Val::Int(i)) => reusable_int += i128::try_from(i).unwrap_or(i128::MAX / 4),
                Some(Val::Bool(b)) => reusable_int += i128::from(*b),
                Some(Val::Float(f)) => {
                    float = true;
                    reusable += f
                }
                Some(other) => {
                    return Err(PyExc::new("TypeError", format!("unsupported operand type(s) for +: 'int' and '{}'", io::val_type(other))))
                }
            }
        }
        let total = pages * page_size + reusable_int;
        let limit = 34 * 1024_i128.pow(3);
        Ok(if float { total as f64 + reusable >= limit as f64 } else { total >= limit })
    }

    pub fn note(&self, model: &str) -> PyResult<()> {
        if !self.cfg.is_chat_model(model) {
            return Ok(());
        }
        self.remember(model)?;
        self.record(&format!("resident {model}"))
    }

    pub fn window_open(&self) -> PyResult<bool> {
        if let Some(r) = self.over.call("window_open", vec![]) {
            return Ok(earendel_core::py::truthy(&r?));
        }
        if std::env::var("EARENDEL_RESIDENT_ASSUME_OPEN").as_deref() == Ok("1") {
            return Ok(true);
        }
        // The app of this monitor's own bundle, not any app named Earendel (live 2026-11-30: a
        // monitor outlived its app by hours beside a newer build).
        Ok(crate::app_watch::app_running("Earendel"))
    }

    fn present(&self) -> PyResult<Vec<Value>> {
        match self.loaded_names() {
            Ok(names) => as_set(names),
            Err(e) if e.is("URLError") || e.is("TimeoutError") || e.is("JSONDecodeError") => Ok(vec![]),
            Err(e) => Err(e),
        }
    }

    pub fn ensure_resident(&self, model: &str) -> PyResult<()> {
        if py_in(&json!(model), &self.present()?) {
            return Ok(());
        }
        self.warm(model)
    }

    pub fn hold(&self) -> PyResult<()> {
        // A second window/setup must not start another lifecycle monitor.
        let path = self.support_dir()?.join("resident.lock");
        let lock = io::open_append(&path)?;
        if !io::flock_try(&lock)? {
            return Ok(());
        }
        let mut missing = 0;
        while missing < 2 {
            self.sys.sleep(self.cfg.hold_seconds)?;
            missing = if self.window_open()? { 0 } else { missing + 1 };
        }
        for model in self.cfg.chat_models.clone() {
            let outcome = self.loaded_names().and_then(|names| {
                let names = as_set(names)?;
                if py_in(&json!(model), &names) {
                    self.soften(&model)?;
                }
                Ok(())
            });
            match outcome {
                Ok(()) => {}
                Err(e) if e.is("URLError") || e.is("TimeoutError") || e.is("JSONDecodeError") => {}
                Err(e) => return Err(e),
            }
        }
        self.record("released")?;
        drop(lock);
        Ok(())
    }

    pub fn check(&self) -> PyResult<()> {
        let ok = self.others("qwen3.5:9b") == ["qwen3.8:27b", "qwen3.6:35b-coding"]
            && self.others("qwen3.8:27b") == ["qwen3.5:9b", "qwen3.6:35b-coding"]
            && self.others("qwen3-vl:8b").is_empty();
        if !ok {
            return Err(PyExc::new("AssertionError", ""));
        }
        Ok(())
    }
}

/// The chat model the person last used (`note`), or the default chat model.
pub fn remembered_model() -> Option<String> {
    let over = Overrides::none();
    let r = Resident { cfg: Config::from_env().ok()?, sys: &Native, over: &over };
    r.remembered().ok().filter(|m| !m.is_empty())
}

/// `python3 resident_model.py hold|warm|note MODEL|check`.
pub fn main(args: &[String]) -> PyResult<()> {
    let over = Overrides::none();
    let r = Resident { cfg: Config::from_env()?, sys: &Native, over: &over };
    let command = args.first().map(String::as_str).unwrap_or("hold");
    match (command, args.get(1)) {
        ("check", _) => {
            r.check()?;
            println!("ok");
            Ok(())
        }
        ("note", Some(model)) => r.note(model),
        ("warm", model) => {
            let model = match model {
                Some(m) => m.clone(),
                None => r.remembered()?,
            };
            r.warm(&model)
        }
        ("hold", _) => r.hold(),
        _ => Err(PyExc::new("SystemExit", "Uso: resident_model.py hold|warm|note MODEL|check")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        Config {
            ollama_url: "http://127.0.0.1:1".into(),
            chat_models: CHAT_MODELS.iter().map(|s| s.to_string()).collect(),
            default_model: CHAT_MODELS[0].into(),
            num_ctx: json!(262144),
            // The app's table: 256K for every chat model (founder decision 2026-10-29).
            model_num_ctx: crate::chat_context::Profile::models_for(32768),
            hold_seconds: 0.0,
        }
    }

    /// resident_model.py `check()`.
    #[test]
    fn others_lists_the_other_chat_models() {
        let over = Overrides::none();
        let r = Resident { cfg: cfg(), sys: &Native, over: &over };
        assert!(r.check().is_ok());
    }

    struct Fixed(&'static [u8], &'static str);
    impl System for Fixed {
        fn urlopen(&self, _: &HttpRequest) -> PyResult<Vec<u8>> {
            Ok(self.1.as_bytes().to_vec())
        }
        fn check_output(&self, argv: &[&str], _: bool, _: f64) -> PyResult<Vec<u8>> {
            Ok(if argv[0] == "sysctl" { self.0.to_vec() } else { b"Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free: 3000000.\nPages inactive: 1000.\nPages speculative: 1000.\n".to_vec() })
        }
    }

    /// test_model_preparation.PreparationTests.test_memory_policy_allows_dual_loading_with_headroom
    #[test]
    fn memory_policy_allows_dual_loading_with_headroom() {
        let over = Overrides::none();
        let sys = Fixed(b"137438953472\n", "{\"models\": []}");
        let r = Resident { cfg: cfg(), sys: &sys, over: &over };
        assert!(r.dual_residency().unwrap());
        let sys = Fixed(b"34359738368\n", "{\"models\": []}");
        let r = Resident { cfg: cfg(), sys: &sys, over: &over };
        assert!(!r.dual_residency().unwrap());
    }

    /// A server that accepts and never answers: Python's urlopen raises `TimeoutError('timed out')`
    /// once the read times out (resident_touch_diff.py, case `timeout`); Rust raised
    /// `BlockingIOError` (EAGAIN) before 2026-10-26, which `ensure_resident`/`hold` do not catch.
    #[test]
    fn a_read_timeout_is_python_timeout_error() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut c = cfg();
        c.ollama_url = format!("http://{}", listener.local_addr().unwrap());
        let silent = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            drop(stream);
        });
        let over = Overrides::none();
        let r = Resident { cfg: c, sys: &Native, over: &over };
        let error = r.post(&json!({"model": "m"}), 0.3).unwrap_err();
        assert_eq!((error.kind(), error.message.as_str()), ("TimeoutError", "timed out"));
        silent.join().unwrap();
    }

    #[test]
    fn touch_accepts_paris_and_parigi_and_reports_the_rest() {
        struct Reply(&'static str);
        impl System for Reply {
            fn urlopen(&self, _: &HttpRequest) -> PyResult<Vec<u8>> {
                Ok(self.0.as_bytes().to_vec())
            }
        }
        let over = Overrides::none();
        let touch = |body: &'static str| Resident { cfg: cfg(), sys: &Reply(body), over: &over }.touch("m").map_err(|e| (e.kind().to_string(), e.message.clone()));
        assert_eq!(touch(r#"{"response": " Paris.\n"}"#), Ok("Paris.".into()));
        assert_eq!(touch(r#"{"response": "PARIGI"}"#), Ok("PARIGI".into()));
        assert_eq!(touch(r#"{"response": "it's Rome"}"#), Err(("RuntimeError".into(), "risposta inattesa \"it's Rome\"".into())));
        assert_eq!(touch(r#"{"response": " "}"#), Err(("RuntimeError".into(), "nessuna risposta".into())));
        assert_eq!(touch(""), Err(("RuntimeError".into(), "nessuna risposta".into())));
        assert_eq!(touch(r#"{"error": {"a": [1.5, null, true]}}"#), Err(("RuntimeError".into(), "{'a': [1.5, None, True]}".into())));
        assert_eq!(touch("[]"), Err(("AttributeError".into(), "'list' object has no attribute 'get'".into())));
    }

    #[test]
    fn a_model_is_warmed_at_the_window_its_chat_asks_for() {
        // Warming and chat use the same window for each slot.
        struct Seen(std::cell::RefCell<Vec<Value>>);
        impl System for Seen {
            fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>> {
                self.0.borrow_mut().push(serde_json::from_slice(request.data.as_deref().unwrap_or(b"null")).unwrap());
                Ok(br#"{"response": "Paris"}"#.to_vec())
            }
        }
        let (over, sys) = (Overrides::none(), Seen(Default::default()));
        let r = Resident { cfg: cfg(), sys: &sys, over: &over };
        r.warm("qwen3.6:35b-coding").unwrap();
        r.touch("qwen3.6:35b-coding").unwrap();
        r.warm("qwen3.5:9b").unwrap();
        let sent: Vec<Value> = sys.0.borrow().iter().map(|b| b["options"]["num_ctx"].clone()).collect();
        assert_eq!(sent, vec![json!(262144), json!(262144), json!(32768)]);
    }

    /// A slow load or a slow answer is never cut by a clock of setup's own (founder decision): warm
    /// and touch wait for the engine's answer with no time limit, and end only with the engine's own
    /// error or a connection a dead engine closed. At 180 s a slow Light ended the first start; at
    /// 960 s a load queued behind another would have ended it too.
    #[test]
    fn warm_and_touch_wait_for_the_engine_without_a_clock_of_their_own() {
        struct Waits(std::cell::RefCell<Vec<Option<f64>>>);
        impl System for Waits {
            fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>> {
                self.0.borrow_mut().push(request.timeout);
                Ok(br#"{"response": "Paris"}"#.to_vec())
            }
        }
        let (over, sys) = (Overrides::none(), Waits(Default::default()));
        let r = Resident { cfg: cfg(), sys: &sys, over: &over };
        r.warm("qwen3.5:9b").unwrap();
        r.touch("qwen3.5:9b").unwrap();
        r.soften("qwen3.5:9b").unwrap();
        let waits = sys.0.borrow().clone();
        assert_eq!(waits, vec![None, None, Some(30.0)], "warm and touch unbounded; soften keeps its short limit");
    }

    #[test]
    fn loaded_names_keep_truthy_names() {
        let over = Overrides::none();
        let sys = Fixed(b"", r#"{"models": [{"name": "a"}, {"name": ""}, {"x": 1}, {"name": 2}]}"#);
        let r = Resident { cfg: cfg(), sys: &sys, over: &over };
        assert_eq!(r.loaded_names().unwrap(), vec![json!("a"), json!(2)]);
    }

    #[test]
    fn the_monitor_checks_the_app_every_five_seconds() {
        // Live check 2026-10-30: at 60 s the monitor outlived Quit by more than half a minute.
        assert_eq!(HOLD_SECONDS, 5.0);
    }
}
