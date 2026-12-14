//! The I/O the host leaves share (`resident_model`, `heavy_model`, `runtime_diagnostics`,
//! `chat_context`, `developer_settings`): Python exceptions as values, a loopback HTTP client that
//! behaves like `urllib.request.urlopen`, subprocesses like `subprocess.check_output`/`run`,
//! `flock`, clocks, `uuid4`, `Path.read_text`.
//!
//! Every module reaches its I/O through a small `Env` trait whose default methods are the native
//! implementations here. Production uses the defaults. The test bridge implements the traits with
//! [`Overrides`]: when an unchanged Python test replaced one of those functions (a `patch.object`
//! on `heavy_model.inventory`, on `urllib.request.urlopen`, ...), the Python hook passes the
//! replacement as a handle and the bridge calls it instead of the native code; otherwise the native
//! code runs, behind the bridge guards ([`set_bridge_mode`]): no Ollama port 11434, no host other
//! than loopback, no `docker`, never the founder's real support folder.

use earendel_core::rpc::PyObject;
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

// ----------------------------------------------------------------------------- exceptions

/// A Python exception as a value: its class (with the base classes the callers' `except`
/// clauses test), its `str()`, and what is needed to raise it again in Python: the original
/// object when it came from Python, otherwise the constructor arguments.
#[derive(Debug, Clone, Default)]
pub struct PyExcData {
    pub mro: Vec<String>,
    pub message: String,
    /// The original exception object (a bridge handle), raised again unchanged.
    pub object: Option<Value>,
    pub errno: Option<i64>,
    pub strerror: Option<String>,
    pub filename: Option<String>,
    /// Constructor arguments for kinds without a dedicated rebuild.
    pub args: Vec<Value>,
    /// `HTTPError`: url, code, msg and the body its `fp` holds.
    pub http: Option<(String, u16, String, Vec<u8>)>,
    /// `URLError.reason` when it is an exception.
    pub reason: Option<PyExc>,
}

/// A Python exception (boxed: results stay small).
#[derive(Debug, Clone, Default)]
pub struct PyExc(Box<PyExcData>);

impl std::ops::Deref for PyExc {
    type Target = PyExcData;
    fn deref(&self) -> &PyExcData {
        &self.0
    }
}

impl std::ops::DerefMut for PyExc {
    fn deref_mut(&mut self) -> &mut PyExcData {
        &mut self.0
    }
}

impl From<PyExcData> for PyExc {
    fn from(data: PyExcData) -> PyExc {
        PyExc(Box::new(data))
    }
}

fn mro_of(kind: &str) -> Vec<String> {
    let chain: &[&str] = match kind {
        "HTTPError" => &["HTTPError", "URLError", "OSError", "Exception"],
        "URLError" => &["URLError", "OSError", "Exception"],
        "TimeoutError" => &["TimeoutError", "OSError", "Exception"],
        "ConnectionRefusedError" | "ConnectionResetError" | "ConnectionAbortedError" | "BrokenPipeError" => {
            &["", "ConnectionError", "OSError", "Exception"]
        }
        "RemoteDisconnected" => &[
            "RemoteDisconnected",
            "ConnectionResetError",
            "ConnectionError",
            "OSError",
            "BadStatusLine",
            "HTTPException",
            "Exception",
        ],
        "BadStatusLine" | "IncompleteRead" => &["", "HTTPException", "Exception"],
        "gaierror" | "FileNotFoundError" | "FileExistsError" | "NotADirectoryError" | "IsADirectoryError"
        | "PermissionError" | "BlockingIOError" | "InterruptedError" | "ProcessLookupError" | "ChildProcessError" => {
            &["", "OSError", "Exception"]
        }
        "OSError" => &["OSError", "Exception"],
        "JSONDecodeError" => &["JSONDecodeError", "ValueError", "Exception"],
        "UnicodeDecodeError" => &["UnicodeDecodeError", "UnicodeError", "ValueError", "Exception"],
        "KeyError" | "IndexError" => &["", "LookupError", "Exception"],
        "RecursionError" => &["RecursionError", "RuntimeError", "Exception"],
        "CalledProcessError" | "TimeoutExpired" => &["", "SubprocessError", "Exception"],
        "SystemExit" | "KeyboardInterrupt" => &["", "BaseException"],
        _ => &["", "Exception"],
    };
    chain.iter().map(|k| if k.is_empty() { kind.to_string() } else { k.to_string() }).collect()
}

impl PyExc {
    pub fn new(kind: &str, message: impl Into<String>) -> PyExc {
        let message = message.into();
        PyExcData { mro: mro_of(kind), args: vec![Value::String(message.clone())], message, ..Default::default() }.into()
    }

    pub fn kind(&self) -> &str {
        self.mro.first().map(String::as_str).unwrap_or("Exception")
    }

    /// `isinstance(error, <name>)` for the classes the ported code catches.
    pub fn is(&self, name: &str) -> bool {
        name == "BaseException" || self.mro.iter().any(|k| k == name)
    }

    /// An `OSError` subclass as `OSError(errno, strerror[, filename])` builds it.
    pub fn os(errno: i64, filename: Option<&Path>) -> PyExc {
        let strerror = std::io::Error::from_raw_os_error(errno as i32).to_string();
        let strerror = strerror.split(" (os error").next().unwrap_or("").to_string();
        let kind = match errno as i32 {
            libc::ENOENT => "FileNotFoundError",
            libc::EEXIST => "FileExistsError",
            libc::ENOTDIR => "NotADirectoryError",
            libc::EISDIR => "IsADirectoryError",
            libc::EACCES | libc::EPERM => "PermissionError",
            libc::EAGAIN | libc::EINPROGRESS | libc::EALREADY => "BlockingIOError",
            libc::EINTR => "InterruptedError",
            libc::ECONNREFUSED => "ConnectionRefusedError",
            libc::ECONNRESET => "ConnectionResetError",
            libc::ECONNABORTED => "ConnectionAbortedError",
            libc::EPIPE => "BrokenPipeError",
            libc::ETIMEDOUT => "TimeoutError",
            libc::ESRCH => "ProcessLookupError",
            libc::ECHILD => "ChildProcessError",
            _ => "OSError",
        };
        let filename = filename.map(|p| p.to_string_lossy().into_owned());
        let message = match &filename {
            Some(f) => format!("[Errno {errno}] {strerror}: {}", py_repr_str(f)),
            None => format!("[Errno {errno}] {strerror}"),
        };
        let mut args = vec![json!(errno), json!(strerror)];
        if let Some(f) = &filename {
            args.push(json!(f));
        }
        PyExcData { mro: mro_of(kind), message, errno: Some(errno), strerror: Some(strerror), filename, args, ..Default::default() }.into()
    }

    pub fn from_io(error: &std::io::Error, filename: Option<&Path>) -> PyExc {
        match error.raw_os_error() {
            Some(code) => PyExc::os(code as i64, filename),
            None if error.kind() == std::io::ErrorKind::TimedOut || error.kind() == std::io::ErrorKind::WouldBlock => {
                PyExc::new("TimeoutError", "timed out")
            }
            None => PyExc::new("OSError", error.to_string()),
        }
    }

    pub fn last_os(filename: Option<&Path>) -> PyExc {
        PyExc::from_io(&std::io::Error::last_os_error(), filename)
    }

    /// `urllib.error.URLError(reason)`: `str()` is `<urlopen error {reason}>`.
    pub fn url_error(reason: PyExc) -> PyExc {
        PyExcData {
            mro: mro_of("URLError"),
            message: format!("<urlopen error {}>", reason.message),
            reason: Some(reason),
            ..Default::default()
        }
        .into()
    }

    pub fn http_error(url: &str, code: u16, msg: &str, body: Vec<u8>) -> PyExc {
        PyExcData {
            mro: mro_of("HTTPError"),
            message: format!("HTTP Error {code}: {msg}"),
            http: Some((url.to_string(), code, msg.to_string(), body)),
            ..Default::default()
        }
        .into()
    }

    /// From a guarded Python callback (`{'raise': exc, 'mro': [...], ...}`).
    fn from_guarded(v: &Value) -> PyExc {
        let mro: Vec<String> =
            v["mro"].as_array().map(|a| a.iter().filter_map(|k| k.as_str().map(str::to_string)).collect()).unwrap_or_default();
        PyExcData {
            mro: if mro.is_empty() { mro_of("Exception") } else { mro },
            message: v["message"].as_str().unwrap_or("").to_string(),
            object: Some(v["raise"].clone()),
            errno: v["errno"].as_i64(),
            ..Default::default()
        }
        .into()
    }

    /// A callback that raised before the guard could catch it (only the type name is known).
    pub fn from_callback(e: earendel_core::rpc::PyErr) -> PyExc {
        PyExc::new(&e.kind, e.message)
    }

    /// The raise specification the Python result converter rebuilds the exception from.
    pub fn to_value(&self) -> Value {
        let mut spec = Map::new();
        spec.insert("kind".into(), json!(self.kind()));
        spec.insert("mro".into(), json!(self.mro));
        spec.insert("message".into(), json!(self.message));
        spec.insert("args".into(), Value::Array(self.args.clone()));
        if let Some(o) = &self.object {
            spec.insert("object".into(), o.clone());
        }
        if let Some(e) = self.errno {
            spec.insert("errno".into(), json!(e));
        }
        if let Some(s) = &self.strerror {
            spec.insert("strerror".into(), json!(s));
        }
        if let Some(f) = &self.filename {
            spec.insert("filename".into(), json!(f));
        }
        if let Some((url, code, msg, body)) = &self.http {
            spec.insert("http".into(), json!({"url": url, "code": code, "msg": msg, "body": hex(body)}));
        }
        if let Some(r) = &self.reason {
            spec.insert("reason".into(), r.to_value());
        }
        Value::Object(spec)
    }
}

/// `repr(str)` for the ASCII-ish file names in OSError messages.
fn py_repr_str(s: &str) -> String {
    if s.contains('\'') && !s.contains('"') {
        format!("\"{s}\"")
    } else {
        format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}

pub type PyResult<T> = Result<T, PyExc>;

/// The bridge reply of a ported function: `{"result": v}` or `{"raise": spec}`.
pub fn reply(outcome: PyResult<Value>) -> Value {
    match outcome {
        Ok(v) => json!({"result": v}),
        Err(e) => json!({"raise": e.to_value()}),
    }
}

// ----------------------------------------------------------------------------- bridge mode

/// Called by every bridge entry point of these modules: from then on this process is test
/// tooling and the guards apply (the flag is `pycompat::isolation`'s, shared by every crate).
pub fn set_bridge_mode() {
    pycompat::isolation::set_bridge_mode();
}

pub fn bridge_mode() -> bool {
    pycompat::isolation::bridge_mode()
}

/// The bridge never opens the engine's live ports: the default and the one the person's engine
/// recorded (other sessions' model jobs use them, earendel-address `live_ports`), unless
/// `EARENDEL_BRIDGE_ALLOW_OLLAMA=1`, the same rule as `earendel_job::ollama`.
fn bridge_refuses(host: &str, port: u16, scheme: &str) -> bool {
    if !bridge_mode() {
        return false;
    }
    let loopback = matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]");
    let allowed = std::env::var("EARENDEL_BRIDGE_ALLOW_OLLAMA").as_deref() == Ok("1");
    scheme != "http" || !loopback || (earendel_address::is_live(port) && !allowed)
}

/// Test isolation: this process is test tooling (the bridge, a Rust unit test of this crate, or
/// a harness that set `EARENDEL_TEST_ISOLATION=1`). Then no path may resolve into the founder's
/// real `~/Library/Application Support/Earendel` (the account's home from the password
/// database, whatever `$HOME` says), whether it came from a default or from an environment
/// variable. `EARENDEL_BRIDGE_ALLOW_HOME=1` lifts it (never set by the app or the harnesses).
/// The checks live in `pycompat::isolation`, shared with the crates below this one.
pub fn test_isolation() -> bool {
    pycompat::isolation::test_isolation() || (cfg!(test) && !pycompat::isolation::allow_home())
}

/// Whether `path` is the real Earendel support folder or inside it.
pub fn in_real_support(path: &Path) -> bool {
    pycompat::isolation::in_real_support(path)
}

/// Under test isolation the live Ollama port is never opened (other sessions' model jobs use it),
/// unless `EARENDEL_BRIDGE_ALLOW_OLLAMA=1`.
pub fn refuse_live_ollama(port: u16) -> bool {
    earendel_address::is_live(port) && test_isolation() && std::env::var("EARENDEL_BRIDGE_ALLOW_OLLAMA").as_deref() != Ok("1")
}

/// Whether `path` is the account's real Desktop or inside it.
pub fn in_real_desktop(path: &Path) -> bool {
    pycompat::isolation::in_real_desktop(path)
}

/// Under test isolation, refuse the founder's real Earendel state: tests must point every path
/// at a scratch directory (run them with `HOME=<scratch>/home`).
pub fn guard_path(path: &Path) -> PyResult<()> {
    if test_isolation() && in_real_support(path) {
        return Err(PyExc::os(libc::EPERM as i64, Some(path)));
    }
    Ok(())
}

/// The same for resolvers that cannot fail (constructors, path getters): a test that would
/// reach the real support folder stops here instead of touching it.
pub fn guard_support(path: &Path) {
    if test_isolation() && in_real_support(path) {
        panic!("test isolation: refusing the real Earendel support folder ({}); set HOME and the EARENDEL_* paths to a scratch directory", path.display());
    }
}

/// Earendel's support folder, the one every file of the person's settings and state is in:
/// `EARENDEL_SUPPORT_DIR` when set (an isolated host: tests and the sessions' debug hosts), else
/// `$HOME/Library/Application Support/Earendel`. The engine (`earendel_address::support_dir`), the
/// chat bundle and the Swift app read the same variable.
pub fn support_dir() -> PathBuf {
    match std::env::var("EARENDEL_SUPPORT_DIR") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home().join("Library/Application Support/Earendel"),
    }
}

/// `Path.home()`: `$HOME`, else the password database.
pub fn home() -> PathBuf {
    match std::env::var_os("HOME") {
        Some(h) => PathBuf::from(h),
        None => pycompat::isolation::account_home().unwrap_or_else(|| PathBuf::from("/")),
    }
}

// ----------------------------------------------------------------------------- overrides

/// Python replacements of seams, by name, as the bridge hook passed them (`params["_over"]`).
/// Each is a guarded callable: it answers `{"ok": value}` or `{"raise": exc, "mro": [...]}`.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    map: Map<String, Value>,
}

impl Overrides {
    pub fn from_params(p: &Value) -> Overrides {
        Overrides { map: p["_over"].as_object().cloned().unwrap_or_default() }
    }

    pub fn none() -> Overrides {
        Overrides::default()
    }

    pub fn has(&self, name: &str) -> bool {
        self.map.get(name).and_then(PyObject::from_value).is_some()
    }

    /// `Some(result)` when `name` is overridden.
    pub fn call(&self, name: &str, args: Vec<Value>) -> Option<PyResult<Value>> {
        let handle = self.map.get(name).and_then(PyObject::from_value)?;
        Some(match handle.invoke(args, Map::new()) {
            Err(e) => Err(PyExc::from_callback(e)),
            Ok(v) if v.get("raise").is_some() => Err(PyExc::from_guarded(&v)),
            Ok(v) => Ok(v.get("ok").cloned().unwrap_or(Value::Null)),
        })
    }
}

// ----------------------------------------------------------------------------- HTTP

/// One `urllib.request.urlopen` call. `as_request`: the Python code passed a `Request` object
/// (rather than a URL string); a Python replacement of `urlopen` receives the same shape.
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub url: String,
    pub method: Option<String>,
    pub data: Option<Vec<u8>>,
    pub headers: Vec<(String, String)>,
    pub timeout: Option<f64>,
    pub as_request: bool,
    /// `response.read(n)` instead of `response.read()`.
    pub read_limit: Option<usize>,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>, timeout: f64) -> HttpRequest {
        HttpRequest { url: url.into(), method: None, data: None, headers: vec![], timeout: Some(timeout), as_request: false, read_limit: None }
    }

    fn to_value(&self) -> Value {
        json!({
            "url": self.url,
            "method": self.method,
            "data": self.data.as_ref().map(|d| hex(d)),
            "headers": self.headers.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
            "timeout": self.timeout,
            "as_request": self.as_request,
            "read_limit": self.read_limit,
        })
    }
}

/// `urlopen`, through a Python replacement when the test patched it, else the native client.
pub fn urlopen(over: &Overrides, request: &HttpRequest) -> PyResult<Vec<u8>> {
    if let Some(result) = over.call("urlopen", vec![request.to_value()]) {
        let v = result?;
        return unhex(v.as_str().unwrap_or("")).ok_or_else(|| PyExc::new("TypeError", "urlopen replacement returned no bytes"));
    }
    native_urlopen(request)
}

struct Url {
    scheme: String,
    host: String,
    port: u16,
    selector: String,
    host_header: String,
}

fn parse_url(url: &str) -> PyResult<Url> {
    let (scheme, rest) = url.split_once("://").ok_or_else(|| PyExc::new("ValueError", format!("unknown url type: {}", py_repr_str(url))))?;
    let scheme = scheme.to_ascii_lowercase();
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let path = path.split('#').next().unwrap_or("");
    let selector = if path.is_empty() { "/".to_string() } else if path.starts_with('?') { format!("/{path}") } else { path.to_string() };
    let default_port = if scheme == "https" { 443 } else { 80 };
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let (h, tail) = stripped.split_once(']').unwrap_or((stripped, ""));
        let port = tail.strip_prefix(':').filter(|p| !p.is_empty()).map(|p| p.parse::<u16>()).transpose();
        (h.to_string(), port.map_err(|_| PyExc::new("InvalidURL", format!("nonnumeric port: '{tail}'")))?.unwrap_or(default_port))
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() => {
                let port = p.parse::<u16>().map_err(|_| PyExc::new("InvalidURL", format!("nonnumeric port: '{p}'")))?;
                (h.to_string(), port)
            }
            Some((h, _)) => (h.to_string(), default_port),
            None => (authority.to_string(), default_port),
        }
    };
    if host.is_empty() {
        return Err(PyExc::url_error(PyExc::new("URLError", "no host given")));
    }
    Ok(Url { scheme, host_header: authority.to_string(), host, port, selector })
}

fn refused() -> PyExc {
    PyExc::url_error(PyExc::os(libc::ECONNREFUSED as i64, None))
}

/// `urllib.request.urlopen(request, timeout=t)` then `response.read()` for plain HTTP: the
/// exceptions are the ones urllib raises (connection failures as `URLError(reason)`, a read
/// timeout as `TimeoutError`, a status outside 2xx as `HTTPError` with the body in `fp`).
/// Redirects are not followed (Ollama and the fixtures never send one): a 3xx is an HTTPError.
/// HTTPS is not available in the Rust host yet (no TLS crate chosen): `URLError`.
pub fn native_urlopen(request: &HttpRequest) -> PyResult<Vec<u8>> {
    let url = parse_url(&request.url)?;
    if bridge_refuses(&url.host, url.port, &url.scheme) {
        return Err(refused());
    }
    if url.scheme != "http" {
        return Err(PyExc::url_error(PyExc::new("OSError", format!("{} is not available in the Rust host", url.scheme))));
    }
    let timeout = request.timeout.filter(|t| *t > 0.0).map(Duration::from_secs_f64);
    let host = url.host.trim_start_matches('[').trim_end_matches(']').to_string();
    let addrs: Vec<_> = (host.as_str(), url.port)
        .to_socket_addrs()
        .map_err(|_| {
            let mut e = PyExc::new("gaierror", "[Errno 8] nodename nor servname provided, or not known");
            e.errno = Some(8);
            PyExc::url_error(e)
        })?
        .collect();
    let mut last = None;
    let mut stream = None;
    for addr in addrs {
        let attempt = match timeout {
            Some(t) => TcpStream::connect_timeout(&addr, t),
            None => TcpStream::connect(addr),
        };
        match attempt {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let mut stream = match stream {
        Some(s) => s,
        None => {
            let e = last.unwrap_or_else(|| std::io::Error::from_raw_os_error(libc::ECONNREFUSED));
            let reason = if e.kind() == std::io::ErrorKind::TimedOut { PyExc::new("TimeoutError", "timed out") } else { PyExc::from_io(&e, None) };
            return Err(PyExc::url_error(reason));
        }
    };
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);
    let method = request.method.clone().unwrap_or_else(|| if request.data.is_some() { "POST".into() } else { "GET".into() });
    let mut head = format!("{method} {} HTTP/1.1\r\nAccept-Encoding: identity\r\nHost: {}\r\nUser-Agent: Python-urllib/3.12\r\n", url.selector, url.host_header);
    if let Some(data) = &request.data {
        if !request.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
            head.push_str("Content-Type: application/x-www-form-urlencoded\r\n");
        }
        head.push_str(&format!("Content-Length: {}\r\n", data.len()));
    }
    for (k, v) in &request.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    let mut out = head.into_bytes();
    if let Some(data) = &request.data {
        out.extend_from_slice(data);
    }
    if let Err(e) = stream.write_all(&out) {
        return Err(PyExc::url_error(socket_error(&e)));
    }
    let mut reader = std::io::BufReader::new(stream);
    let (status, reason, headers) = read_head(&mut reader)?;
    let limit = if !(200..300).contains(&status) {
        Limit::Soft(MAX_ERROR_BODY_BYTES)
    } else {
        match request.read_limit {
            Some(n) => Limit::Soft(n),
            None => Limit::Hard(MAX_BODY_BYTES),
        }
    };
    let body = read_body(&mut reader, &headers, &method, status, limit)?;
    if !(200..300).contains(&status) {
        return Err(PyExc::http_error(&request.url, status, &reason, body));
    }
    Ok(body)
}

fn read_line(reader: &mut impl std::io::BufRead) -> PyResult<Vec<u8>> {
    let mut line = Vec::new();
    reader.read_until(b'\n', &mut line).map_err(|e| socket_error(&e))?;
    Ok(line)
}

/// A socket error as Python's `socket` raises it: a send/receive timeout (`SO_RCVTIMEO`/
/// `SO_SNDTIMEO` give EAGAIN) is `TimeoutError('timed out')`, not BlockingIOError.
fn socket_error(e: &std::io::Error) -> PyExc {
    match e.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => PyExc::new("TimeoutError", "timed out"),
        _ => PyExc::from_io(e, None),
    }
}

type Headers = Vec<(String, String)>;

fn read_head(reader: &mut impl std::io::BufRead) -> PyResult<(u16, String, Headers)> {
    loop {
        let line = read_line(reader)?;
        if line.is_empty() {
            return Err(PyExc::new("RemoteDisconnected", "Remote end closed connection without response"));
        }
        let text = String::from_utf8_lossy(&line).trim_end_matches(['\r', '\n']).to_string();
        let mut parts = text.splitn(3, ' ');
        let version = parts.next().unwrap_or("");
        let code = parts.next().unwrap_or("");
        let reason = parts.next().unwrap_or("").to_string();
        if !version.starts_with("HTTP/") {
            return Err(PyExc::new("BadStatusLine", format!("'{text}'")));
        }
        let status: u16 = code.parse().map_err(|_| PyExc::new("BadStatusLine", format!("'{text}'")))?;
        let mut headers = Vec::new();
        loop {
            let h = read_line(reader)?;
            let h = String::from_utf8_lossy(&h).trim_end_matches(['\r', '\n']).to_string();
            if h.is_empty() {
                break;
            }
            if let Some((k, v)) = h.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
        if status == 100 {
            continue; // http.client skips 100 Continue
        }
        return Ok((status, reason, headers));
    }
}

fn header<'a>(headers: &'a Headers, name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// The most a response body may hold when the caller set no `read_limit` (D9: Python's
/// `json.load(response)` reads without bound; a local server must not make the host allocate
/// whatever it announces).
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;
/// The most an error response's body may hold (`HTTPError` keeps it for the caller).
pub const MAX_ERROR_BODY_BYTES: usize = 1024 * 1024;
const STEP: usize = 64 * 1024;

/// How much of the body to read: `Soft(n)` stops after n bytes like `response.read(n)`,
/// `Hard(n)` fails beyond n.
#[derive(Clone, Copy)]
enum Limit {
    Soft(usize),
    Hard(usize),
}

impl Limit {
    fn bytes(self) -> usize {
        match self {
            Limit::Soft(n) | Limit::Hard(n) => n,
        }
    }
}

fn too_large() -> PyExc {
    PyExc::new("ValueError", "response body too large")
}

/// Read up to `want` more bytes into `body` in bounded steps; `Ok(false)` at end of stream.
fn read_some(reader: &mut impl std::io::BufRead, body: &mut Vec<u8>, want: usize) -> PyResult<usize> {
    let mut got = 0;
    let mut step = [0u8; STEP];
    while got < want {
        let n = (want - got).min(STEP);
        match reader.read(&mut step[..n]) {
            Ok(0) => break,
            Ok(k) => {
                body.extend_from_slice(&step[..k]);
                got += k;
            }
            Err(e) => return Err(socket_error(&e)),
        }
    }
    Ok(got)
}

fn read_body(reader: &mut impl std::io::BufRead, headers: &Headers, method: &str, status: u16, limit: Limit) -> PyResult<Vec<u8>> {
    let mut body = Vec::new();
    if method == "HEAD" || status == 204 || status == 304 || (100..200).contains(&status) {
        return Ok(body);
    }
    let cap = limit.bytes();
    // Room left before the limit; `None` means stop reading (soft limit reached).
    let room = |body: &Vec<u8>, wanted: usize| -> PyResult<Option<usize>> {
        let left = cap - body.len();
        if wanted <= left {
            return Ok(Some(wanted));
        }
        match limit {
            Limit::Soft(_) => Ok(if left == 0 { None } else { Some(left) }),
            Limit::Hard(_) => Err(too_large()),
        }
    };
    if header(headers, "transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked")) {
        loop {
            let line = read_line(reader)?;
            let text = String::from_utf8_lossy(&line);
            let size = text.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size, 16).map_err(|_| PyExc::new("IncompleteRead", "IncompleteRead(0 bytes read)"))?;
            if size == 0 {
                // trailers until the empty line
                loop {
                    let t = read_line(reader)?;
                    if t.is_empty() || t == b"\r\n" || t == b"\n" {
                        break;
                    }
                }
                return Ok(body);
            }
            let Some(want) = room(&body, size)? else { return Ok(body) };
            let got = read_some(reader, &mut body, want)?;
            if got < want {
                return Err(PyExc::new("IncompleteRead", format!("IncompleteRead({} bytes read)", body.len())));
            }
            if want < size {
                return Ok(body); // soft limit reached inside the chunk
            }
            read_line(reader)?;
        }
    }
    if let Some(n) = header(headers, "content-length").and_then(|v| v.parse::<usize>().ok()) {
        let Some(want) = room(&body, n)? else { return Ok(body) };
        let got = read_some(reader, &mut body, want)?;
        if got < want {
            return Err(PyExc::new("IncompleteRead", format!("IncompleteRead({got} bytes read, {} more expected)", n - got)));
        }
        return Ok(body);
    }
    loop {
        let Some(want) = room(&body, STEP.min(cap - body.len()).max(1))? else { return Ok(body) };
        if read_some(reader, &mut body, want)? == 0 {
            return Ok(body);
        }
    }
}

// ----------------------------------------------------------------------------- processes

/// What `subprocess.run(..., capture_output=True)` returns.
#[derive(Debug, Clone, Default)]
pub struct Completed {
    pub returncode: i64,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// `shutil.which`-like lookup subprocess does for a bare program name (execvp over PATH).
fn resolve_program(name: &str) -> Option<std::path::PathBuf> {
    if name.contains('/') {
        return Some(std::path::PathBuf::from(name));
    }
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    std::env::split_paths(&path).map(|dir| dir.join(name)).find(|candidate| {
        use std::os::unix::fs::PermissionsExt;
        candidate.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
    })
}

fn not_found(name: &str) -> PyExc {
    PyExc::from_io(&std::io::Error::from_raw_os_error(libc::ENOENT), Some(Path::new(name)))
}

/// (finished exit code or None on timeout, exit code, stdout, stderr).
type ChildOutput = (Option<i32>, i32, Vec<u8>, Vec<u8>);

/// Wait until the pipe is ready or the direct child has exited. Closing the write end of
/// `ended` wakes every reader and writer, even if a descendant inherited a standard stream.
fn pipe_ready(fd: &std::fs::File, ended: &std::os::fd::OwnedFd, events: rustix::event::PollFlags) -> bool {
    use rustix::event::{poll, PollFd, PollFlags};
    let mut fds = [PollFd::new(fd, events), PollFd::new(ended, PollFlags::IN)];
    loop {
        match poll(&mut fds, None) {
            Ok(_) => return fds[1].revents().is_empty(),
            Err(rustix::io::Errno::INTR) => continue,
            Err(_) => return false,
        }
    }
}

/// One child through `earendel_sandbox::ffi::spawn` (POSIX_SPAWN_CLOEXEC_DEFAULT): every host
/// descriptor except the three standard ones is closed in the child, as Python's
/// `close_fds=True` does. `std::process::Command` leaks descriptors other threads create
/// concurrently (measured by the sandbox agent; security review L1).
fn spawn_child(
    argv: &[&str],
    input: Option<&[u8]>,
    capture_out: bool,
    capture_err: bool,
    timeout: Option<f64>,
) -> PyResult<ChildOutput> {
    use earendel_sandbox::ffi;
    use std::ffi::CString;
    use std::os::fd::{AsFd, BorrowedFd};
    let program = resolve_program(argv[0]).ok_or_else(|| not_found(argv[0]))?;
    let path = CString::new(program.as_os_str().as_encoded_bytes()).map_err(|_| not_found(argv[0]))?;
    let args: Vec<CString> = argv.iter().map(|a| CString::new(*a)).collect::<Result<_, _>>()
        .map_err(|_| PyExc::new("ValueError", "embedded null byte"))?;
    let envp: Vec<CString> = std::env::vars_os()
        .filter_map(|(k, v)| {
            let mut entry = k.as_encoded_bytes().to_vec();
            entry.push(b'=');
            entry.extend_from_slice(v.as_encoded_bytes());
            CString::new(entry).ok()
        })
        .collect();
    let pipe = || -> PyResult<(rustix::fd::OwnedFd, rustix::fd::OwnedFd)> {
        let (r, w) = rustix::pipe::pipe().map_err(|e| PyExc::from_io(&e.into(), None))?;
        for fd in [&r, &w] {
            rustix::io::fcntl_setfd(fd, rustix::io::FdFlags::CLOEXEC).map_err(|e| PyExc::from_io(&e.into(), None))?;
        }
        Ok((r, w))
    };
    let stdin_pipe = if input.is_some() { Some(pipe()?) } else { None };
    if let Some((_, w)) = &stdin_pipe {
        rustix::fs::fcntl_setfl(w, rustix::fs::OFlags::NONBLOCK).map_err(|e| PyExc::from_io(&e.into(), None))?;
    }
    let (ended, signal_end) = pipe()?;
    let ended = std::sync::Arc::new(ended);
    let out_pipe = if capture_out { Some(pipe()?) } else { None };
    let err_pipe = if capture_err { Some(pipe()?) } else { None };
    // SAFETY-free borrows of the host's own standard descriptors for inherited streams.
    let host_in = std::io::stdin();
    let host_out = std::io::stdout();
    let host_err = std::io::stderr();
    let stdin = match &stdin_pipe {
        Some((r, _)) => ffi::Stdin::Fd(r.as_fd()),
        None => ffi::Stdin::Fd(host_in.as_fd()),
    };
    let stdout: BorrowedFd<'_> = out_pipe.as_ref().map(|(_, w)| w.as_fd()).unwrap_or_else(|| host_out.as_fd());
    let stderr: BorrowedFd<'_> = err_pipe.as_ref().map(|(_, w)| w.as_fd()).unwrap_or_else(|| host_err.as_fd());
    let pid = ffi::spawn(&ffi::Spawn {
        path: &path, argv: &args, envp: &envp, cwd: None, stdin, stdout, stderr,
        inherit: &[], new_session: false, limits: None,
    })
    .map_err(|e| PyExc::from_io(&e, Some(Path::new(argv[0]))))?;
    // Close the child's ends here; read and write ours on threads.
    let writer = stdin_pipe.map(|(r, w)| {
        drop(r);
        let data = input.unwrap_or_default().to_vec();
        let ended = ended.clone();
        std::thread::spawn(move || {
            let mut file = std::fs::File::from(w);
            let mut rest = data.as_slice();
            while !rest.is_empty() && pipe_ready(&file, &ended, rustix::event::PollFlags::OUT) {
                match file.write(rest) {
                    Ok(0) => break,
                    Ok(n) => rest = &rest[n..],
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => continue,
                    Err(_) => break,
                }
            }
        })
    });
    let reader = |p: Option<(rustix::fd::OwnedFd, rustix::fd::OwnedFd)>| {
        p.map(|(r, w)| {
            drop(w);
            let ended = ended.clone();
            std::thread::spawn(move || {
                let mut file = std::fs::File::from(r);
                let mut bytes = Vec::new();
                let mut buffer = [0; 16384];
                while pipe_ready(&file, &ended, rustix::event::PollFlags::IN) {
                    match file.read(&mut buffer) {
                        Ok(0) => return bytes,
                        Ok(n) => bytes.extend_from_slice(&buffer[..n]),
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => return bytes,
                    }
                }
                // Capture every buffered byte the child left, without reading future
                // output of unrelated, longer-lived descendants.
                let left = rustix::io::ioctl_fionread(&file).unwrap_or(0);
                let _ = file.take(left).read_to_end(&mut bytes);
                bytes
            })
        })
    };
    let out = reader(out_pipe);
    let err = reader(err_pipe);
    let child = rustix::process::Pid::from_raw(pid).expect("spawned pid");
    let deadline = timeout.map(|t| std::time::Instant::now() + Duration::from_secs_f64(t.max(0.0)));
    let status = loop {
        match rustix::process::waitpid(Some(child), rustix::process::WaitOptions::NOHANG) {
            Ok(Some((_, status))) => break Some(status),
            Ok(None) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(PyExc::from_io(&e.into(), None)),
        }
        if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
            let _ = rustix::process::kill_process(child, rustix::process::Signal::KILL);
            while let Err(rustix::io::Errno::INTR) = rustix::process::waitpid(Some(child), rustix::process::WaitOptions::empty()) {}
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    drop(signal_end);
    if let Some(w) = writer {
        let _ = w.join();
    }
    let stdout = out.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr = err.and_then(|h| h.join().ok()).unwrap_or_default();
    let Some(status) = status else {
        return Ok((None, 0, stdout, stderr));
    };
    let code = if let Some(code) = status.exit_status() {
        code
    } else {
        -status.terminating_signal().unwrap_or(0)
    };
    Ok((Some(code), code, stdout, stderr))
}

/// `subprocess.run(argv, input=…, capture_output=capture, timeout=…)`.
pub fn native_run(argv: &[&str], input: Option<&[u8]>, capture: bool, timeout: Option<f64>) -> PyResult<Completed> {
    if bridge_mode() && argv.first().is_some_and(|a| *a == "docker" || a.ends_with("/docker")) {
        return Err(PyExc::new("RuntimeError", "the test bridge never runs docker"));
    }
    let (finished, code, stdout, stderr) = spawn_child(argv, input, capture, capture, timeout)?;
    if finished.is_none() {
        let mut e = PyExc::new("TimeoutExpired", format!("Command '{argv:?}' timed out after {} seconds", timeout.unwrap_or(0.0)));
        e.args = vec![json!(argv), json!(timeout)];
        return Err(e);
    }
    Ok(Completed { returncode: i64::from(code), stdout, stderr })
}

/// `subprocess.check_output(argv, timeout=…)` (stdout only; stderr inherited).
pub fn native_check_output(argv: &[&str], timeout: Option<f64>) -> PyResult<Vec<u8>> {
    let (finished, code, stdout, _) = spawn_child(argv, None, true, false, timeout)?;
    if finished.is_none() {
        return Err(PyExc::new("TimeoutExpired", format!("Command '{argv:?}' timed out after {} seconds", timeout.unwrap_or(0.0))));
    }
    if code != 0 {
        return Err(PyExc::new("CalledProcessError", format!("Command '{argv:?}' returned non-zero exit status {code}.")));
    }
    Ok(stdout)
}

// ----------------------------------------------------------------------------- files, clocks

/// `fcntl.flock(fd, LOCK_EX | LOCK_NB)`: `Ok(false)` when another holder has it.
pub fn flock_try(file: &std::fs::File) -> PyResult<bool> {
    use std::os::fd::AsRawFd;
    // SAFETY: flock on a valid open descriptor.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(true);
    }
    let e = std::io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
        return Ok(false);
    }
    Err(PyExc::from_io(&e, None))
}

/// `fcntl.flock(fd, LOCK_EX)` (blocking).
pub fn flock_wait(fd: i32) -> PyResult<()> {
    loop {
        // SAFETY: flock on a descriptor the caller owns.
        if unsafe { libc::flock(fd, libc::LOCK_EX) } == 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() != Some(libc::EINTR) {
            return Err(PyExc::from_io(&e, None));
        }
    }
}

pub fn flock_release(file: &std::fs::File) {
    use std::os::fd::AsRawFd;
    // SAFETY: flock on a valid open descriptor.
    unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
}

/// `open(path, 'a')` (create, append, mode 0o666 & umask).
pub fn open_append(path: &Path) -> PyResult<std::fs::File> {
    std::fs::OpenOptions::new().append(true).create(true).open(path).map_err(|e| PyExc::from_io(&e, Some(path)))
}

/// `time.time()`.
pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// `time.monotonic()` (mach absolute time, as CPython on macOS).
pub fn monotonic() -> f64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the timespec.
    unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut ts) };
    ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
}

/// `time.sleep(seconds)`.
pub fn sleep(seconds: f64) {
    if seconds > 0.0 {
        std::thread::sleep(Duration::from_secs_f64(seconds));
    }
}

/// `time.strftime(format, time.gmtime(t))` for the `%Y-%m-%dT%H:%M:%SZ ` stamps.
pub fn utc_stamp(t: f64) -> String {
    let secs = t.floor() as libc::time_t;
    // SAFETY: gmtime_r fills the tm struct.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::gmtime_r(&secs, &mut tm);
        tm
    };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z ", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// `time.localtime(t)[:6]`.
pub fn local_time(t: f64) -> [i32; 6] {
    let secs = t.floor() as libc::time_t;
    // SAFETY: localtime_r fills the tm struct.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut tm);
        tm
    };
    [tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec]
}

/// `uuid.uuid4().hex`.
pub fn uuid4_hex() -> String {
    let mut bytes = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut bytes);
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    hex(&bytes)
}

/// `shutil.disk_usage(path).free`.
pub fn disk_free(path: &Path) -> PyResult<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| PyExc::new("ValueError", "embedded null byte"))?;
    // SAFETY: statvfs writes into the zeroed struct.
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return Err(PyExc::last_os(Some(path)));
    }
    Ok(st.f_bavail as u64 * st.f_frsize)
}

/// `bytes.decode('utf-8')` (strict).
pub fn decode_utf8(data: &[u8]) -> PyResult<String> {
    String::from_utf8(data.to_vec()).map_err(|e| {
        let at = e.utf8_error().valid_up_to();
        PyExc::new("UnicodeDecodeError", format!("'utf-8' codec can't decode byte 0x{:02x} in position {at}: invalid start byte", data[at]))
    })
}

/// `Path.read_text()`: UTF-8 (the locale encoding on macOS), strict, universal newlines.
pub fn read_text(path: &Path) -> PyResult<String> {
    let data = std::fs::read(path).map_err(|e| PyExc::from_io(&e, Some(path)))?;
    let text = decode_utf8(&data)?;
    Ok(universal_newlines(&text))
}

pub fn universal_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `Path.write_text(text)` (create or truncate, mode 0o666 & umask).
pub fn write_text(path: &Path, text: &str) -> PyResult<()> {
    std::fs::write(path, text.as_bytes()).map_err(|e| PyExc::from_io(&e, Some(path)))
}

/// `Path.chmod(mode)`.
pub fn chmod(path: &Path, mode: u32) -> PyResult<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| PyExc::from_io(&e, Some(path)))
}

/// `Path.mkdir(parents=True, exist_ok=True)` with the leaf `mode`.
pub fn mkdir_parents(path: &Path, mode: u32) -> PyResult<()> {
    use std::os::unix::fs::DirBuilderExt;
    match std::fs::DirBuilder::new().mode(mode).create(path) {
        Ok(()) => Ok(()),
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                mkdir_parents(parent, 0o777)?;
            }
            match std::fs::DirBuilder::new().mode(mode).create(path) {
                Ok(()) => Ok(()),
                Err(e) if e.raw_os_error() == Some(libc::EEXIST) && path.is_dir() => Ok(()),
                Err(e) => Err(PyExc::from_io(&e, Some(path))),
            }
        }
        Err(e) if e.raw_os_error() == Some(libc::EEXIST) && path.is_dir() => Ok(()),
        Err(e) => Err(PyExc::from_io(&e, Some(path))),
    }
}

pub fn hex(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len() * 2);
    for b in data {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// A path parameter from the bridge (`str(path)`).
pub fn path_param(v: &Value) -> Option<PathBuf> {
    v.as_str().map(PathBuf::from)
}

// ----------------------------------------------------------------------------- JSON, int

pub use earendel_data::pyjson::Val;

fn load_error(e: earendel_data::pyjson::LoadError) -> PyExc {
    match e {
        earendel_data::pyjson::LoadError::Recursion => PyExc::new("RecursionError", "maximum recursion depth exceeded while decoding a JSON document"),
        earendel_data::pyjson::LoadError::Value => PyExc::new("JSONDecodeError", "Expecting value"),
    }
}

/// `json.loads(bytes)` / `json.load(binary_file)`.
pub fn loads_bytes(data: &[u8]) -> PyResult<Val> {
    earendel_data::pyjson::loads_bytes(data).map_err(load_error)
}

/// `json.loads(str)`.
pub fn loads_str(text: &str) -> PyResult<Val> {
    earendel_data::pyjson::loads_str(text).map_err(load_error)
}

/// A Python value for the bridge: plain JSON, with non-finite floats tagged as the shared codec
/// (`tests/rust_port/specs/developer_context.py`) reads them.
pub fn val_to_value(v: &Val) -> Value {
    match v {
        Val::Null => Value::Null,
        Val::Bool(b) => Value::Bool(*b),
        Val::Int(i) => i.to_string().parse::<serde_json::Number>().map(Value::Number).unwrap_or(Value::Null),
        Val::Float(f) if f.is_finite() => pycompat::json::float(*f),
        Val::Float(f) => json!({"\u{0}py": "float", "repr": if f.is_nan() { "nan" } else if *f > 0.0 { "inf" } else { "-inf" }}),
        Val::Str(s) => Value::String(s.clone()),
        Val::List(items) => Value::Array(items.iter().map(val_to_value).collect()),
        Val::Dict(pairs) => {
            let mut map = Map::new();
            for (k, item) in pairs {
                map.insert(k.clone(), val_to_value(item));
            }
            Value::Object(map)
        }
    }
}

/// A bridge value as the Python value it encodes (the codec's tagged floats and dicts included).
pub fn value_to_val(v: &Value) -> Val {
    match v {
        Value::Null => Val::Null,
        Value::Bool(b) => Val::Bool(*b),
        Value::Number(n) => {
            let text = n.to_string();
            if text.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
                match earendel_data::pyjson::loads_str(&text) {
                    Ok(v) => v,
                    Err(_) => Val::Float(n.as_f64().unwrap_or(0.0)),
                }
            } else {
                Val::Float(text.parse::<f64>().unwrap_or(0.0))
            }
        }
        Value::String(s) => Val::Str(s.clone()),
        Value::Array(items) => Val::List(items.iter().map(value_to_val).collect()),
        Value::Object(map) => match map.get("\u{0}py").and_then(Value::as_str) {
            Some("float") => Val::Float(match map["repr"].as_str().unwrap_or("nan") {
                "inf" => f64::INFINITY,
                "-inf" => f64::NEG_INFINITY,
                _ => f64::NAN,
            }),
            Some("dict") => Val::Dict(
                map["items"]
                    .as_array()
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|pair| Some((py_key(&pair[0])?, value_to_val(&pair[1]))))
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            _ => Val::Dict(map.iter().map(|(k, item)| (k.clone(), value_to_val(item))).collect()),
        },
    }
}

/// A non-str dict key as `str()` would not be right: only str keys are kept by `value_to_val`;
/// others are spelled with a NUL prefix so they never equal a str key.
fn py_key(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        other => Some(format!("\u{0}{other}")),
    }
}

/// `dict.get(key)` on a JSON value (None for a missing key); `AttributeError` when not a dict.
pub fn val_get<'a>(v: &'a Val, key: &str) -> PyResult<Option<&'a Val>> {
    match v {
        Val::Dict(pairs) => Ok(pairs.iter().find(|(k, _)| k == key).map(|(_, item)| item)),
        _ => Err(PyExc::new("AttributeError", format!("'{}' object has no attribute 'get'", val_type(v)))),
    }
}

/// `for item in value: item.get(...)`: the items of a list; iterating a non-empty dict or str
/// yields str items, whose `.get` raises AttributeError; other values are not iterable.
pub fn iter_items(v: &Val) -> PyResult<Vec<&Val>> {
    match v {
        Val::List(items) => Ok(items.iter().collect()),
        Val::Dict(pairs) if pairs.is_empty() => Ok(vec![]),
        Val::Str(s) if s.is_empty() => Ok(vec![]),
        Val::Dict(_) | Val::Str(_) => Err(PyExc::new("AttributeError", "'str' object has no attribute 'get'")),
        other => Err(PyExc::new("TypeError", format!("'{}' object is not iterable", val_type(other)))),
    }
}

pub fn val_type(v: &Val) -> &'static str {
    match v {
        Val::Null => "NoneType",
        Val::Bool(_) => "bool",
        Val::Int(_) => "int",
        Val::Float(_) => "float",
        Val::Str(_) => "str",
        Val::List(_) => "list",
        Val::Dict(_) => "dict",
    }
}

/// The value of a Unicode decimal digit (every `Nd` run is a contiguous 0..9 sequence).
fn digit_value(c: char) -> Option<u32> {
    if c.is_ascii_digit() {
        return Some(c as u32 - '0' as u32);
    }
    if !pycompat::text::is_decimal(c) {
        return None;
    }
    let mut run = 0u32;
    let mut code = c as u32;
    while code > 0 {
        match char::from_u32(code - 1) {
            Some(p) if pycompat::text::is_decimal(p) => {
                run += 1;
                code -= 1;
            }
            _ => break,
        }
    }
    Some(run % 10)
}

/// `int(text)` for base 10: surrounding whitespace, a sign, Unicode decimal digits, single
/// underscores between digits. `None` is Python's ValueError (and values beyond i128).
pub fn py_int(text: &str) -> Option<i128> {
    let s = pycompat::text::strip(text);
    let (negative, digits) = match s.chars().next() {
        Some('-') => (true, &s[1..]),
        Some('+') => (false, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let mut value: i128 = 0;
    for c in digits.chars() {
        if c == '_' {
            continue;
        }
        value = value.checked_mul(10)?.checked_add(i128::from(digit_value(c)?))?;
    }
    Some(if negative { -value } else { value })
}

/// `int(bytes)`: ASCII only (CPython parses the buffer as Latin-1 text with ASCII digits).
pub fn py_int_bytes(data: &[u8]) -> Option<i128> {
    let text: String = data.iter().map(|&b| b as char).collect();
    if !text.is_ascii() {
        return None;
    }
    py_int(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_pipes_deliver_large_input_and_both_outputs() {
        let input = vec![b'x'; 1 << 20];
        let child = native_run(&["/bin/sh", "-c", "/bin/cat | /usr/bin/tee /dev/stderr"], Some(&input), true, Some(10.0)).unwrap();
        assert_eq!(child.returncode, 0);
        assert_eq!(child.stdout.len(), input.len());
        assert_eq!(child.stderr.len(), input.len());
        assert!(child.stdout == input && child.stderr == input);
    }

    #[test]
    fn a_finished_helper_does_not_wait_for_its_descendants_standard_pipes() {
        let input = vec![b'x'; 1 << 20];
        let start = std::time::Instant::now();
        let out = native_run(&["/bin/sh", "-c", "exec 3<&0; sleep 4 <&3 & printf final; printf reason >&2; exit 7"],
            Some(&input), true, Some(2.0)).unwrap();
        assert_eq!((out.returncode, out.stdout, out.stderr), (7, b"final".to_vec(), b"reason".to_vec()));
        assert!(start.elapsed() < Duration::from_secs(2), "waited for the descendant");
        let start = std::time::Instant::now();
        let error = native_run(&["/bin/sh", "-c", "sleep 4 & wait"], None, true, Some(0.2)).unwrap_err();
        assert!(error.is("TimeoutExpired"));
        assert!(start.elapsed() < Duration::from_secs(2), "the timeout waited for the descendant");
    }

    #[test]
    fn urls_split_like_urllib() {
        let u = parse_url("http://127.0.0.1:8080/api/ps").unwrap();
        assert_eq!((u.host.as_str(), u.port, u.selector.as_str()), ("127.0.0.1", 8080, "/api/ps"));
        let u = parse_url("http://localhost").unwrap();
        assert_eq!((u.port, u.selector.as_str()), (80, "/"));
    }

    #[test]
    fn os_errors_take_python_subclasses_and_messages() {
        let e = PyExc::os(libc::ENOENT as i64, Some(Path::new("/x")));
        assert!(e.is("FileNotFoundError") && e.is("OSError"));
        assert_eq!(e.message, "[Errno 2] No such file or directory: '/x'");
        assert!(PyExc::url_error(PyExc::os(61, None)).is("OSError"));
        assert!(!PyExc::new("SystemExit", "x").is("Exception"));
    }

    #[test]
    fn uuid4_has_version_and_variant() {
        let id = uuid4_hex();
        assert_eq!(id.len(), 32);
        assert_eq!(&id[12..13], "4");
        assert!("89ab".contains(&id[16..17]));
    }

    #[test]
    fn bridge_guard_refuses_ollama_port_and_remote_hosts() {
        set_bridge_mode();
        assert!(bridge_refuses("127.0.0.1", earendel_address::DEFAULT_PORT, "http"));
        assert!(bridge_refuses("registry.ollama.ai", 443, "https"));
        assert!(!bridge_refuses("127.0.0.1", 8080, "http"));
        let e = native_urlopen(&HttpRequest::get("http://127.0.0.1:11434/api/ps", 1.0)).unwrap_err();
        assert!(e.is("URLError"));
    }
}
