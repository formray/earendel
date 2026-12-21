//! `check_web`: open the project's web page in the system WebKit as a person would, off screen and
//! offline, and report what it showed.
//!
//! The host owns both ends. It serves a snapshot of the project's admitted sources on a private
//! 127.0.0.1 port (never the project's own server, never a file outside the listing), and runs
//! `developer-support/web_check.swift`, compiled once like the screen fixture, which loads the
//! page with every request outside that origin blocked, runs the scripted steps (click a control
//! by its accessible name, type into a field, press a key), and returns the page text, the
//! controls, the console errors, a screenshot and what each canvas draws (`drawing`, and `seen`:
//! the same facts as sentences, for a model that cannot look at the screenshot). Network denial is measured in `web_tests`:
//! links, forms, scripts, sockets and frames toward another port never reach it.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{json, Map, Value};
use socket2::{Domain, Socket, Type};

use crate::exec::{uuid4_hex, Event};
use crate::host::{self, HostError};
use crate::workspace::{Error, Result, Workspace};
use crate::WorkspaceError;

/// The page fault for a script, module or stylesheet taken from another host: it names the address
/// and a way out that works for any library.
pub const OFFLINE_NOTE_HEAD: &str = "needs ";
pub const OFFLINE_NOTE_TAIL: &str = " from the internet, but the page must work offline: write that code into the page itself \
(Earendel supplies Three.js r187 at vendor/three-r187/three.min.js or vendor/three-r187/three.webgpu.min.js, each with OrbitControls)";

/// Where the screenshot of the last check is written (build/ is the host's output area).
pub const WEB_CHECK_DIR: &str = "build/web-check";
pub const MAX_STEPS: usize = 10;
/// `reload` loads the page again, as ⌘R: what it stored (localStorage) stays (founder 2026-12-10: Hermes
/// reloaded to check a choice persisted).
pub const ACTIONS: [&str; 8] = ["click", "type", "press", "hold", "drag", "wait", "wait_for", "reload"];
/// A held key or a wait lasts at most this long (seconds); one second when not given.
pub const MAX_STEP_SECONDS: f64 = 5.0;
const MAX_TIMED_SECONDS: f64 = MAX_STEPS as f64 * MAX_STEP_SECONDS;
pub const MAX_TARGET_CHARS: usize = 120;
pub const MAX_STEP_TEXT_CHARS: usize = 400;
pub const MAX_PAGE_TEXT_CHARS: usize = 4000;
/// The page's time: load plus the steps, each settling within 2 s in the helper, plus the
/// seconds of held keys and waits.
const BASE_SECONDS: u64 = 20;
const STEP_SECONDS: u64 = 4;

fn base(reason: &str) -> Value {
    json!({"ok": false, "reason": reason, "steps": [], "console": [], "text": ""})
}

/// `resolve(target, files)`: the listed source a request line names, or None. See [`clean`].
pub fn resolve(target: &str, files: &[String]) -> Option<String> {
    clean(target).filter(|path| files.contains(path))
}

/// Validate the file addressed by a project page. Queries and fragments belong
/// to the browser navigation, never to the source name or extension check.
pub fn project_html_path(page: &str) -> Option<String> {
    let target = page.split(['?', '#']).next()?;
    if target.is_empty() || target.ends_with('/') {
        return None;
    }
    let path = clean(&format!("/{page}"))?;
    let (_, ext) = path.rsplit_once('.')?;
    (ext.eq_ignore_ascii_case("htm") || ext.eq_ignore_ascii_case("html")).then_some(path)
}

/// The relative path a request line names, or None. Only absolute paths, no empty, `.` or `..`
/// segment after decoding, nothing hidden (`.env`, `.earendel`); `/dir/` is `dir/index.html`.
fn clean(target: &str) -> Option<String> {
    if !target.starts_with('/') || target.starts_with("//") {
        return None;
    }
    let raw = target.split(['?', '#']).next().unwrap_or("");
    let mut bytes = Vec::with_capacity(raw.len());
    let source = raw.as_bytes();
    let mut i = 0;
    while i < source.len() {
        if source[i] == b'%' {
            let hex = std::str::from_utf8(source.get(i + 1..i + 3)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            bytes.push(source[i]);
            i += 1;
        }
    }
    let mut path = String::from_utf8(bytes).ok()?;
    if path.ends_with('/') {
        path.push_str("index.html");
    }
    let path = path[1..].to_owned();
    if path.split('/').any(|segment| segment.is_empty() || segment.starts_with('.') || segment.contains('\\')) {
        return None;
    }
    Some(path)
}

fn content_type(path: &str) -> &'static str {
    let extension = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        // A live preview serves the project's assets too (`nosniff` needs the right type).
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => "text/plain; charset=utf-8",
    }
}

#[derive(Default)]
struct Log {
    served: Vec<String>,
    missing: Vec<String>,
}

/// Reads one cleaned relative path of a live preview's project when the page asks for it: its bytes,
/// or None (missing, a link, too large, refused). The host's reader opens it without following links.
pub type Reader = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// What a server answers from: `check_web`'s snapshot of listed files, or a live preview's reader.
enum Source {
    Files(HashMap<String, Vec<u8>>, Vec<String>),
    Reader(Reader),
}

impl Source {
    fn read(&self, target: &str) -> Option<(String, std::borrow::Cow<'_, [u8]>)> {
        match self {
            Source::Files(files, names) => resolve(target, names).map(|path| {
                let bytes = std::borrow::Cow::Borrowed(files[&path].as_slice());
                (path, bytes)
            }),
            Source::Reader(read) => {
                let path = clean(target)?;
                let bytes = read(&path)?;
                Some((path, std::borrow::Cow::Owned(bytes)))
            }
        }
    }
}

/// The snapshot server: one thread, one request per connection, GET and HEAD only. Also the
/// app's live preview of a delivered web page (earendel-host `artifacts`), with the same rules,
/// reading each file the page asks for when it asks (node_modules included).
pub struct Server {
    port: u16,
    /// A secret first path segment (live previews); empty for `check_web`.
    prefix: String,
    stop: Arc<AtomicBool>,
    log: Arc<Mutex<Log>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Serves `files` (relative path → bytes) on a new private 127.0.0.1 port.
    pub fn start(files: HashMap<String, Vec<u8>>) -> std::io::Result<Server> {
        let names = files.keys().cloned().collect();
        Server::start_with(Source::Files(files, names), String::new())
    }

    /// A live preview: each path `read` when asked, every path under a random first segment
    /// ([`Server::prefix`]), so another local program that finds the port cannot guess a file's address.
    pub fn start_private(read: Reader) -> std::io::Result<Server> {
        Server::start_with(Source::Reader(read), uuid4_hex())
    }

    fn start_with(source: Source, prefix: String) -> std::io::Result<Server> {
        // socket2 without SO_REUSEADDR (std sets it, LEARNINGS 2026-10-25): nothing else may share
        // the port, and only the loopback address is bound.
        let socket = Socket::new(Domain::IPV4, Type::STREAM, None)?;
        socket.bind(&SocketAddr::from(([127, 0, 0, 1], 0)).into())?;
        socket.listen(32)?;
        let listener: TcpListener = socket.into();
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let (stop, log) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Log::default())));
        let (stopped, record, own) = (stop.clone(), log.clone(), prefix.clone());
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => answer(stream, &source, &record, port, &own),
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Ok(Server { port, prefix, stop, log, thread: Some(thread) })
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Stops serving and closes the port.
    pub fn stop(self) {
        let _ = self.finish();
    }

    fn finish(mut self) -> Log {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        std::mem::take(&mut *self.log.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// The request's Host is exactly this server's address: a page on another name that resolves to
/// 127.0.0.1 (DNS rebinding) is never answered.
fn host_ok(head: &str, port: u16) -> bool {
    let expected = format!("127.0.0.1:{port}");
    head.lines().skip(1).filter_map(|line| line.split_once(':')).any(|(name, value)| name.trim().eq_ignore_ascii_case("host") && value.trim() == expected)
}

/// Where a live page's absolute path (`/assets/app.js`, an importmap's `/node_modules/…`) may be: from the
/// project's root, then from each folder of the file that asked (a build's `dist/`). Only for a request whose
/// Referer is a file under this server's secret segment, which no other program knows.
fn from_page(head: &str, target: &str, port: u16, prefix: &str) -> Vec<String> {
    if prefix.is_empty() || !target.starts_with('/') || target.starts_with("//") {
        return Vec::new();
    }
    let own = format!("http://127.0.0.1:{port}/{prefix}/");
    let referer = head.lines().skip(1).filter_map(|line| line.split_once(':')).find(|(name, _)| name.trim().eq_ignore_ascii_case("referer"));
    let Some(page) = referer.and_then(|(_, value)| value.trim().strip_prefix(own.as_str())) else {
        return Vec::new();
    };
    let folders: Vec<&str> = page.split(['?', '#']).next().unwrap_or("").split('/').collect();
    std::iter::once(target.to_string()).chain((1..folders.len()).map(|depth| format!("/{}{target}", folders[..depth].join("/")))).collect()
}

/// The target without the server's secret first segment; `None` when it does not start with it.
fn unprefixed<'a>(target: &'a str, prefix: &str) -> Option<&'a str> {
    if prefix.is_empty() {
        return Some(target);
    }
    let rest = target.strip_prefix('/')?.strip_prefix(prefix)?;
    rest.starts_with('/').then_some(rest)
}

fn answer(mut stream: TcpStream, source: &Source, log: &Mutex<Log>, port: u16, prefix: &str) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut head = Vec::new();
    let mut buffer = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 16 * 1024 {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => head.extend_from_slice(&buffer[..count]),
        }
    }
    let text = String::from_utf8_lossy(&head).into_owned();
    let line = text.lines().next().unwrap_or("").to_owned();
    let mut parts = line.split(' ');
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let inside = unprefixed(target, prefix);
    // A live page's absolute path goes back under the secret segment, so what that file loads in turn
    // (a module's `./chunk.js`, a stylesheet's `url(…)`) keeps it.
    let moved = match inside {
        None if (method == "GET" || method == "HEAD") && host_ok(&text, port) => {
            from_page(&text, target, port, prefix).into_iter().find(|candidate| source.read(candidate).is_some()).map(|candidate| format!("/{prefix}{candidate}"))
        }
        _ => None,
    };
    let empty = std::borrow::Cow::Borrowed(&b""[..]);
    let (status, kind, body): (&str, &str, std::borrow::Cow<'_, [u8]>) = if method != "GET" && method != "HEAD" {
        ("405 Method Not Allowed", "text/plain; charset=utf-8", empty)
    } else if !host_ok(&text, port) {
        ("403 Forbidden", "text/plain; charset=utf-8", empty)
    } else if moved.is_some() {
        ("307 Temporary Redirect", "text/plain; charset=utf-8", empty)
    } else if let Some((path, bytes)) = inside.and_then(|target| source.read(target)) {
        let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
        if log.served.len() < 40 && !log.served.contains(&format!("/{path}")) {
            log.served.push(format!("/{path}"));
        }
        ("200 OK", content_type(&path), bytes)
    } else {
        let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
        let shown: String = target.split(['?', '#']).next().unwrap_or("").chars().take(200).collect();
        if shown != "/favicon.ico" && log.missing.len() < 20 && !log.missing.contains(&shown) {
            log.missing.push(shown);
        }
        ("404 Not Found", "text/plain; charset=utf-8", empty)
    };
    let location = moved.map(|to| format!("Location: {to}\r\n")).unwrap_or_default();
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{location}Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    if method != "HEAD" {
        let _ = stream.write_all(&body);
    }
}

/// The steps as the helper takes them, or None when one cannot be run as given.
#[cfg(test)]
pub fn valid_steps_for_test(steps: &Value) -> Option<Vec<Value>> {
    valid_steps(steps).ok()
}

pub fn refusal_for_test(steps: &Value) -> String {
    valid_steps(steps).err().unwrap_or_default()
}

/// The steps as the helper runs them, or why they cannot run (the `detail` of `invalid_steps`).
/// A wait or hold longer than MAX_STEP_SECONDS runs for MAX_STEP_SECONDS, and consecutive waits
/// are one wait (final2, 2026-11-25: «wait 90» and «press + ten waits of 5» were refused twice).
fn valid_steps(steps: &Value) -> Result<Vec<Value>, String> {
    let list = steps.as_array().ok_or("steps must be a list of {action, target, text, seconds}")?;
    let mut rows: Vec<Value> = Vec::new();
    for (index, step) in list.iter().enumerate() {
        let n = index + 1;
        // The names models write for the same actions (football on build 23: «press» without a
        // target was refused three times and the game was never seen running).
        let written = step.get("action").and_then(Value::as_str).map(|a| a.trim().to_lowercase()).ok_or(format!("step {n}: no action"))?;
        let action = match written.as_str() {
            "key" | "keypress" | "key_press" | "keydown" | "press_key" => "press",
            "hold_key" | "keyhold" | "long_press" => "hold",
            "sleep" | "pause" | "delay" | "idle" => "wait",
            "tap" | "press_button" => "click",
            "fill" | "input" | "write" => "type",
            "refresh" | "reload_page" => "reload",
            other => ACTIONS.iter().find(|a| **a == other).copied().ok_or(format!("step {n}: unknown action {other:?}; use {}", ACTIONS.join(", ")))?,
        };
        // A press, hold, click or wait without a target acts on the page itself.
        let target = match step.get("target") {
            None | Some(Value::Null) => "",
            Some(value) => value.as_str().filter(|t| t.chars().count() <= MAX_TARGET_CHARS).ok_or(format!("step {n}: target must be text of at most {MAX_TARGET_CHARS} characters"))?,
        };
        let text = match step.get("text").filter(|v| !v.is_null()).or_else(|| step.get("key")) {
            None | Some(Value::Null) => "",
            Some(value) => value.as_str().filter(|t| t.chars().count() <= MAX_STEP_TEXT_CHARS).ok_or(format!("step {n}: text must be at most {MAX_STEP_TEXT_CHARS} characters"))?,
        };
        // A click or drag without a name acts on the page's own drawing (its canvas or SVG).
        if action == "type" && target.trim().is_empty() {
            return Err(format!("step {n}: type needs a target, the field's visible label"));
        }
        let mut row = json!({"action": action, "target": target, "text": text});
        if action == "wait_for" {
            if text.trim().is_empty() {
                return Err(format!("step {n}: wait_for needs text to appear on the page"));
            }
            let seconds = match step.get("seconds") {
                None | Some(Value::Null) => MAX_STEP_SECONDS,
                Some(v) => v.as_f64().filter(|s| *s > 0.0).ok_or(format!("step {n}: wait_for seconds must be positive"))?,
            };
            row["seconds"] = json!(seconds);
        } else if action == "hold" || action == "wait" {
            // 0 is the contract schema's value for «not given»: one second.
            let seconds = match step.get("seconds") {
                None | Some(Value::Null) => 1.0,
                Some(value) => value.as_f64().filter(|s| *s >= 0.0).ok_or(format!("step {n}: seconds must be a number"))?,
            };
            let seconds = if seconds == 0.0 { 1.0 } else { seconds.min(MAX_STEP_SECONDS) };
            if action == "wait" {
                if let Some(last) = rows.last_mut().filter(|r| r["action"] == "wait") {
                    let joined = (last["seconds"].as_f64().unwrap_or(1.0) + seconds).min(MAX_STEP_SECONDS);
                    last["seconds"] = json!(joined);
                    continue;
                }
            }
            row["seconds"] = json!(seconds);
        }
        rows.push(row);
    }
    if rows.len() > MAX_STEPS {
        return Err(format!("{} steps, at most {MAX_STEPS} per call: split them over two calls", rows.len()));
    }
    if rows.iter().filter_map(|row| row["seconds"].as_f64()).sum::<f64>() > MAX_TIMED_SECONDS {
        return Err(format!("each check allows up to {MAX_TIMED_SECONDS} seconds across hold, wait and wait_for"));
    }
    Ok(rows)
}

/// The check's outcome from the helper's answer: a page fault (`page_errors`) only when the page
/// was seen running; a page that rendered no frame was not seen at all (`no_frames`: the screen
/// slept or WebKit stopped drawing), which is never a pass.
fn outcome(helper: &Map<String, Value>, page_faults: bool) -> (bool, Value) {
    let ok = helper.get("ok") == Some(&json!(true));
    let reason = helper.get("reason").cloned().unwrap_or(Value::Null);
    if ok && helper.get("frames").and_then(Value::as_u64).unwrap_or(0) == 0 {
        return (false, json!("no_frames"));
    }
    if ok && page_faults {
        return (false, json!("page_errors"));
    }
    (ok, reason)
}

/// The port of a `http://127.0.0.1:PORT/…` or `http://localhost:PORT/…` address (`check_web`'s path for
/// a page the job's background command serves); `None` for a project path.
pub fn loopback_port(path: &str) -> Option<u16> {
    let rest = path.strip_prefix("http://")?;
    let host_port = rest.split('/').next()?;
    let (host, port) = host_port.rsplit_once(':')?;
    matches!(host, "127.0.0.1" | "localhost").then_some(())?;
    port.parse::<u16>().ok().filter(|p| *p > 0)
}

fn head(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

impl Workspace {
    /// The host's browser (developer-support/web_check.swift), compiled once into
    /// `~/Library/Caches/Earendel`.
    pub fn web_check_tool(&self) -> Result<PathBuf> {
        self.swift_tool("web_check", WorkspaceError::WebCheckUnavailable)
    }

    /// `check_web(path, steps, cancel)`: serve the project's page (`path`, default index.html),
    /// open it, run `steps` and report. Never fails for the page's own faults: those are
    /// `ok: false` with a reason (`step_failed`, `page_errors`, `load_failed`, `http_404`,
    /// `timeout`); refusals are `no_page`, `invalid_steps`, `workspace_busy`, `web_check_unavailable`.
    pub fn check_web(&mut self, path: &str, steps: &Value, cancel: Option<&Event>) -> Result<Value> {
        self.check_web_with_print(path, steps, cancel, false)
    }

    pub fn check_web_with_print(&mut self, path: &str, steps: &Value, cancel: Option<&Event>, print: bool) -> Result<Value> {
        let steps = match valid_steps(steps) {
            Ok(steps) => steps,
            Err(detail) => {
                let mut refused = base("invalid_steps");
                refused["detail"] = json!(detail);
                return Ok(refused);
            }
        };
        if cancel.is_some_and(Event::is_set) {
            return Ok(base("cancelled"));
        }
        let name = uuid4_hex();
        let private = PathBuf::from(self.path_of(&format!(".earendel-tmp/{name}")));
        let result = if let Some(port) = loopback_port(path) {
            // A page the job's own background command serves on one of its leased ports: opened where
            // it is, while that command runs (review 2026-11-29: check_web served only the project's
            // files and was refused beside a background command). Any other port is not this job's.
            let leased = self.state().background_ports().unwrap_or_default();
            // The open terminal leases no port: there the page is the job's when a server its background
            // command started listens on it (rc.4, job e7e91c21: refused, the model ran `open`).
            let open = self.terminal == crate::terminal::Terminal::Open;
            if open && !leased.contains(&port) && !self.state().background_listens_on(port) {
                let mut refused = base("not_a_leased_port");
                refused["detail"] = json!(format!("check_web opens a http://127.0.0.1:PORT/ or http://localhost:PORT/ address only while your background command (run_command background=\"true\") runs and a server it started listens on that port; nothing of yours listens on {port} now. A project page opens with its project-relative path."));
                return Ok(refused);
            }
            if !open && !leased.contains(&port) {
                let mut refused = base("not_a_leased_port");
                refused["detail"] = json!(if leased.is_empty() {
                    "check_web opens a http://127.0.0.1:PORT/ address only while your background command (run_command background=\"true\") runs and listens on one of its ports; none runs now.".to_owned()
                } else {
                    format!("check_web opens a http://127.0.0.1:PORT/ address only on the ports of your background command: {}.", leased.iter().map(u16::to_string).collect::<Vec<_>>().join(", "))
                });
                return Ok(refused);
            }
            let rest = path.splitn(4, '/').nth(3).unwrap_or("");
            self.drive(&name, &private, &format!("http://127.0.0.1:{port}/{rest}"), path, &steps, print, Vec::new(), || Log::default())
        } else {
            let page = if path.is_empty() { "index.html".to_owned() } else { path.trim_start_matches('/').to_owned() };
            if self.begin(true).is_none() {
                return Ok(base("workspace_busy"));
            }
            let browsed = self.browse(&name, &private, &page, &steps, print);
            self.end();
            browsed
        };
        let _ = std::fs::remove_dir_all(&private);
        let (mut answer, shot) = match result {
            Ok(pair) => pair,
            Err(Error::Workspace(error)) => return Ok(base(error.code())),
            Err(Error::Os(_)) => return Ok(base("workspace_io_error")),
            Err(error) => return Err(error),
        };
        let relative = format!("{WEB_CHECK_DIR}/screenshot.png");
        let _ = self.remove_output(&relative);
        // Beside a background command (a page it serves) the workspace is running but its files are
        // not held ([`Workspace::writes_held`]): the screenshot, a host output under build/, is written.
        let written = |ws: &mut Workspace, png: &[u8]| {
            if ws.busy() && !ws.writes_held() && png.len() <= 1024 * 1024 {
                ws.root.atomic(&relative, png, true, 0o600).is_ok()
            } else {
                ws.write_output(&relative, Some(png)).is_ok()
            }
        };
        answer["screenshot"] = match shot {
            Some(png) if written(self, &png) => json!(relative),
            _ => Value::Null,
        };
        Ok(answer)
    }

    fn browse(&mut self, name: &str, private: &std::path::Path, page: &str, steps: &[Value], print: bool) -> Result<(Value, Option<Vec<u8>>)> {
        let mut files = HashMap::new();
        let mut remaining = crate::MAX_ARCHIVE_BYTES;
        for row in self.sources()? {
            let source = self.source_bytes(&row.path)?;
            let delivered = crate::offline_html::package(&row.path, source, remaining)?;
            remaining -= delivered.len();
            files.insert(row.path, delivered);
        }
        let Some(html) = project_html_path(page).and_then(|path| files.get(&path)) else {
            return Ok((base("no_page"), None));
        };
        // What the page would fetch from the internet: blocked here as for the person offline.
        let internet = crate::offline_html::internet_resources(html);
        let server = Server::start(files)?;
        let url = format!("http://127.0.0.1:{}/{page}", server.port);
        self.drive(name, private, &url, page, steps, print, internet, move || server.finish())
    }

    /// Opens `url` (http://127.0.0.1:PORT/…) in the host's browser, runs `steps` and reports; `page`
    /// names it in the answer, `finish` gives what the snapshot server served and missed (nothing for
    /// a page the job's own program serves).
    #[allow(clippy::too_many_arguments)]
    fn drive(&mut self, name: &str, private: &std::path::Path, url: &str, page: &str, steps: &[Value], print: bool, internet: Vec<String>, finish: impl FnOnce() -> Log) -> Result<(Value, Option<Vec<u8>>)> {
        let tool = self.web_check_tool()?;
        self.root.mkdir(&format!(".earendel-tmp/{name}"))?;
        let held: f64 = steps.iter().filter_map(|s| s["seconds"].as_f64()).sum();
        let seconds = BASE_SECONDS + STEP_SECONDS * steps.len() as u64 + held.ceil() as u64;
        let shot_path = private.join("screenshot.png");
        let mut request = json!({"url": url, "steps": steps, "print": print,
                             "screenshot": shot_path.to_string_lossy(), "width": 1024, "height": 768, "timeout": seconds});
        // Tests only: the window is not shown, as with the display off or the screen locked.
        if std::env::var("EARENDEL_WEB_CHECK_HIDDEN").as_deref() == Ok("1") {
            request["hidden"] = json!(true);
        }
        let request_path = private.join("request.json");
        std::fs::write(&request_path, request.to_string())?;
        let ran = host::run(&[&tool.to_string_lossy(), &request_path.to_string_lossy()], None, Duration::from_secs(seconds + 15));
        let log = finish();
        let output = match ran {
            Ok(output) => output,
            Err(HostError::Timeout) => return Ok((base("timeout"), None)),
            Err(HostError::Os(errno)) => return Err(Error::Os(errno)),
            Err(HostError::Value) => return Err(Error::Value),
        };
        let Ok(Value::Object(mut helper)) = serde_json::from_slice::<Value>(&output.stdout) else {
            let mut failed = base("web_check_failed");
            failed["stderr"] = json!(pycompat::text::tail(&String::from_utf8_lossy(&output.stderr), 1000));
            return Ok((failed, None));
        };
        let text = head(helper.get("text").and_then(Value::as_str).unwrap_or(""), MAX_PAGE_TEXT_CHARS);
        let mut console = helper.remove("console").unwrap_or_else(|| json!([]));
        if let Some(rows) = console.as_array_mut() {
            for url in &internet {
                rows.insert(0, json!({"kind": "offline", "text": format!("{OFFLINE_NOTE_HEAD}{url}{OFFLINE_NOTE_TAIL}")}));
            }
        }
        let errors = console.as_array().is_some_and(|c| c.iter().any(|e| e["kind"] != "alert"));
        let mut answer = Map::new();
        let (ok, reason) = outcome(&helper, errors || !log.missing.is_empty());
        answer.insert("ok".into(), json!(ok));
        answer.insert("reason".into(), reason);
        answer.insert("page".into(), json!(page));
        for key in ["status", "title", "steps", "controls", "blocked", "text_before", "frames", "frames_source", "drawing", "seen", "flat_colour", "print"] {
            answer.insert(key.into(), helper.remove(key).unwrap_or(Value::Null));
        }
        answer.insert("text".into(), json!(text));
        answer.insert("console".into(), console);
        // Device diagnostics and file receipts are independent of page_errors.
        for key in ["webgpu", "downloads"] {
            if let Some(value) = helper.remove(key) {
                answer.insert(key.into(), value);
            }
        }
        answer.insert("missing".into(), json!(log.missing));
        answer.insert("internet".into(), json!(internet));
        answer.insert("served".into(), json!(log.served));
        let shot = std::fs::read(&shot_path).ok().filter(|png| png.starts_with(b"\x89PNG"));
        Ok((Value::Object(answer), shot))
    }
}

#[cfg(test)]
mod server_tests {
    use super::*;

    #[test]
    fn timed_steps_take_their_seconds_and_zero_means_one() {
        let steps = valid_steps(&json!([{"action": "hold", "target": "", "text": "ArrowUp", "seconds": 0},
                                         {"action": "wait", "target": "", "text": "", "seconds": 2.5},
                                         {"action": "drag", "target": "", "text": "10,0", "seconds": 0}])).unwrap();
        assert_eq!((steps[0]["seconds"].clone(), steps[1]["seconds"].clone()), (json!(1.0), json!(2.5)));
        assert!(steps[2].get("seconds").is_none());
        // Longer than MAX_STEP_SECONDS: runs for MAX_STEP_SECONDS (final2, 2026-11-25).
        assert_eq!(valid_steps(&json!([{"action": "hold", "target": "", "text": "ArrowUp", "seconds": 6}])).unwrap()[0]["seconds"], json!(MAX_STEP_SECONDS));
        assert!(valid_steps(&json!([{"action": "type", "target": "", "text": "x"}])).is_err());
    }

    #[test]
    fn a_page_that_rendered_no_frame_was_not_seen() {
        let answer = |v: Value| v.as_object().unwrap().clone();
        assert_eq!(outcome(&answer(json!({"ok": true, "frames": 0})), false), (false, json!("no_frames")));
        assert_eq!(outcome(&answer(json!({"ok": true})), true), (false, json!("no_frames")));
        assert_eq!(outcome(&answer(json!({"ok": true, "frames": 40})), true), (false, json!("page_errors")));
        assert_eq!(outcome(&answer(json!({"ok": true, "frames": 40})), false), (true, Value::Null));
        assert_eq!(outcome(&answer(json!({"ok": false, "reason": "step_failed", "frames": 0})), false), (false, json!("step_failed")));
    }

    fn get(port: u16, target: &str, host: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    fn get_from(port: u16, target: &str, referer: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let head = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nReferer: {referer}\r\n\r\n");
        stream.write_all(head.as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    /// A page under the secret segment that names a file by an absolute path (an importmap's `/node_modules/…`,
    /// a build's `/assets/…`) is sent back under the segment: the browser's Referer carries it, which no other
    /// program knows, and what the moved file loads in turn keeps it (a module's base is its final address).
    #[test]
    fn a_live_pages_absolute_paths_go_back_under_its_secret_segment() {
        let reader: Reader = Arc::new(|path: &str| match path {
            "index.html" => Some(b"<h1>ok</h1>".to_vec()),
            "node_modules/three/build/three.module.js" => Some(b"export const REVISION = '170';".to_vec()),
            "dist/index.html" => Some(b"<script type=module src=/assets/app.js></script>".to_vec()),
            "dist/assets/app.js" => Some(b"import('/assets/chunk.js')".to_vec()),
            "dist/assets/chunk.js" => Some(b"console.log(1)".to_vec()),
            _ => None,
        });
        let server = Server::start_private(reader).unwrap();
        let (port, prefix) = (server.port(), server.prefix().to_string());
        let at = |path: &str| format!("http://127.0.0.1:{port}/{prefix}/{path}");
        let moved = |answer: String| answer.lines().find_map(|l| l.strip_prefix("Location: ").map(str::to_string)).filter(|_| answer.starts_with("HTTP/1.1 307"));
        assert_eq!(moved(get_from(port, "/node_modules/three/build/three.module.js", &at("index.html"))), Some(format!("/{prefix}/node_modules/three/build/three.module.js")));
        assert_eq!(moved(get_from(port, "/assets/app.js", &at("dist/index.html"))), Some(format!("/{prefix}/dist/assets/app.js")));
        // The moved module's own absolute import, asked from its final address.
        assert_eq!(moved(get_from(port, "/assets/chunk.js?v=1", &at("dist/assets/app.js"))), Some(format!("/{prefix}/dist/assets/chunk.js?v=1")));
        let own = format!("127.0.0.1:{port}");
        assert!(get(port, &format!("/{prefix}/dist/assets/chunk.js"), &own).ends_with("console.log(1)"));
        // Without the page's own address the secret segment is still required; nothing hidden is offered.
        assert!(get(port, "/index.html", &own).starts_with("HTTP/1.1 404"));
        for other in [format!("http://127.0.0.1:{port}/guess/index.html"), format!("http://rebound.example:{port}/{prefix}/index.html"), format!("http://127.0.0.1:{port}/assets/app.js")] {
            assert!(get_from(port, "/index.html", &other).starts_with("HTTP/1.1 404"), "{other}");
        }
        assert!(get_from(port, "/.env", &at("index.html")).starts_with("HTTP/1.1 404"));
        assert!(get_from(port, "/missing.js", &at("dist/index.html")).starts_with("HTTP/1.1 404"));
        server.stop();
    }

    #[test]
    fn a_live_preview_reads_each_asked_file_when_asked_node_modules_included() {
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = asked.clone();
        let reader: Reader = Arc::new(move |path: &str| {
            seen.lock().unwrap().push(path.to_string());
            match path {
                "index.html" => Some(b"<h1>ok</h1>".to_vec()),
                "node_modules/three/build/three.module.js" => Some(b"export const REVISION = '170';".to_vec()),
                "assets/ship.glb" => Some(vec![0x67, 0x6c, 0x54, 0x46]),
                _ => None,
            }
        });
        let server = Server::start_private(reader).unwrap();
        let (port, prefix) = (server.port(), server.prefix().to_string());
        let own = format!("127.0.0.1:{port}");
        let module = get(port, &format!("/{prefix}/node_modules/three/build/three.module.js"), &own);
        assert!(module.starts_with("HTTP/1.1 200") && module.contains("text/javascript") && module.ends_with("REVISION = '170';"), "{module}");
        assert!(get(port, &format!("/{prefix}/assets/ship.glb"), &own).contains("Content-Type: model/gltf-binary"));
        assert!(get(port, &format!("/{prefix}/missing.js"), &own).starts_with("HTTP/1.1 404"));
        // Hidden files and parent folders never reach the reader.
        for target in ["/.env", "/.earendel/plan.json", "/a/../index.html", "/%2e%2e/index.html", "//etc/passwd"] {
            assert!(get(port, &format!("/{prefix}{target}"), &own).starts_with("HTTP/1.1 404"), "{target}");
        }
        assert!(get(port, &format!("/{prefix}/index.html"), &format!("rebound.example:{port}")).starts_with("HTTP/1.1 403"));
        assert!(get(port, "/index.html", &own).starts_with("HTTP/1.1 404"), "the prefix is required");
        server.stop();
        assert_eq!(*asked.lock().unwrap(), ["node_modules/three/build/three.module.js", "assets/ship.glb", "missing.js"]);
    }

    #[test]
    fn only_this_servers_own_host_and_secret_prefix_are_answered() {
        let reader: Reader = Arc::new(|path: &str| (path == "index.html").then(|| b"<h1>ok</h1>".to_vec()));
        let server = Server::start_private(reader).unwrap();
        let (port, prefix) = (server.port(), server.prefix().to_string());
        assert_eq!(prefix.len(), 32);
        let own = format!("127.0.0.1:{port}");
        assert!(get(port, &format!("/{prefix}/index.html"), &own).starts_with("HTTP/1.1 200"));
        assert!(get(port, &format!("/{prefix}/index.html"), &format!("rebound.example:{port}")).starts_with("HTTP/1.1 403"), "DNS rebinding");
        assert!(get(port, "/index.html", &own).starts_with("HTTP/1.1 404"), "the prefix is required");
        assert!(get(port, &format!("/{prefix}index.html"), &own).starts_with("HTTP/1.1 404"));
        server.stop();
        // Another test may bind the freed port at once (seen under the parallel workspace run):
        // what proves the stop is that nothing answers this server's secret address any more.
        let after = TcpStream::connect(("127.0.0.1", port)).ok().map(|_| get_lossy(port, &format!("/{prefix}/index.html"), &own));
        assert!(after.as_deref().is_none_or(|answer| !answer.starts_with("HTTP/1.1 200")), "stopped: {after:?}");
    }

    /// As [`get`], an empty answer when the port closes in between or the listener is not ours.
    fn get_lossy(port: u16, target: &str, host: &str) -> String {
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else { return String::new() };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5))); // another program may never answer
        let _ = stream.write_all(format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes());
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    #[test]
    fn the_host_header_must_match_exactly() {
        assert!(host_ok("GET / HTTP/1.1\r\nHost: 127.0.0.1:4000\r\n", 4000));
        assert!(host_ok("GET / HTTP/1.1\r\nhost:127.0.0.1:4000\r\n", 4000));
        assert!(!host_ok("GET / HTTP/1.1\r\nHost: localhost:4000\r\n", 4000));
        assert!(!host_ok("GET / HTTP/1.1\r\n\r\n", 4000));
        assert_eq!(unprefixed("/abc/x.js", "abc"), Some("/x.js"));
        assert_eq!(unprefixed("/abcx.js", "abc"), None);
        assert_eq!(unprefixed("/x.js", ""), Some("/x.js"));
    }
}
