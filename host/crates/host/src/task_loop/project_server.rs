//! A delivered page's own server, for its live preview (coordinator, rc.5: Giuseppe's rc.4 game ran its
//! own server on 8123 while the job did; «Apri» then showed the page alone, and what it asked its server
//! for failed). When the page calls its own server (`fetch`, `XMLHttpRequest`, `WebSocket` or
//! `EventSource` to a path of its own origin) and the project has one (package.json's `start`, or a
//! main.js, server.js, server.py or app.py that listens), «Apri» and the automatic opening start it on a
//! free 127.0.0.1 port with `PORT` and `HOST`, in the person's own environment as the open terminal has
//! it, and open that address; a server that ignores `PORT` opens on the port its process group listens
//! on. A server that does not answer within [`READY`] gives way to the static preview, said in the host
//! log only. The caller keeps one at a time and stops it ([`ProjectServer::stop`]) as it stops the static
//! preview. Its process group and start time are recorded in the support folder ([`RECORD`]): a host
//! killed with SIGKILL cannot stop it, and the next host does ([`stop_leftover`]).

use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

mod delegated;

/// Explicitly opened services from applied files never run in the real project.
pub(super) fn start_delegated(
    files: std::collections::BTreeMap<String, String>,
    entry: &str,
    path: &str,
) -> Option<(ProjectServer, String)> {
    if !terminal_open() {
        return None;
    }
    delegated::launch(files, entry, path, record_file().as_deref())
}

/// How long a project's server has to answer on its port before the static preview is used instead.
pub const READY: Duration = Duration::from_secs(6);

/// The record of the running server's process group, in the support folder.
pub const RECORD: &str = "live-server.json";

/// The largest page or script read to see whether it calls its server.
const SCRIPT_BYTES: u64 = 1024 * 1024;

/// A project's server started for its live preview: its process group ends with [`ProjectServer::stop`].
pub struct ProjectServer {
    child: Child,
    record: Option<PathBuf>,
    // Kept until the process group stops, then removed by its Drop.
    snapshot: Option<delegated::Snapshot>,
}

impl ProjectServer {
    pub(super) fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Ends the server's process group (npm and the node it started): SIGTERM, then SIGKILL; its record
    /// goes with it.
    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for ProjectServer {
    fn drop(&mut self) {
        end_group(&mut self.child, self.record.as_deref());
        drop(self.snapshot.take());
    }
}

fn end_group(child: &mut Child, record: Option<&Path>) {
    let group = child.id() as i32;
    // EPERM for a group that holds only zombies is not an error here (LEARNINGS 2026-10-27).
    unsafe { libc::killpg(group, libc::SIGTERM) };
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(50));
    }
    unsafe { libc::killpg(group, libc::SIGKILL) };
    let _ = child.wait();
    if let Some(record) = record {
        if recorded(record).is_some_and(|(pgid, _)| pgid == group) {
            let _ = std::fs::remove_file(record);
        }
    }
}

/// Where the running server is recorded: [`RECORD`] in the support folder; none under test isolation
/// when that folder is the person's real one.
pub fn record_file() -> Option<PathBuf> {
    let support = crate::connectors::support_dir();
    let isolated = crate::resident_model::io::test_isolation() && crate::resident_model::io::in_real_support(&support);
    (!isolated).then(|| support.join(RECORD))
}

/// A process's start time in microseconds since 1970.
fn started_us(pid: i32) -> Option<u128> {
    earendel_sandbox::ffi::process_start(pid)?.duration_since(std::time::UNIX_EPOCH).ok().map(|t| t.as_micros())
}

/// The recorded process group and its leader's start time.
fn recorded(record: &Path) -> Option<(i32, u128)> {
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(record).ok()?).ok()?;
    let pgid = i32::try_from(value["pgid"].as_i64()?).ok().filter(|pgid| *pgid > 1)?;
    Some((pgid, u128::from(value["started_us"].as_u64()?)))
}

fn write_record(record: &Path, group: i32) -> Option<PathBuf> {
    let started = started_us(group)?;
    let _ = std::fs::create_dir_all(record.parent()?);
    std::fs::write(record, serde_json::json!({"pgid": group, "started_us": started as u64}).to_string()).ok()?;
    Some(record.to_path_buf())
}

/// At the host's start: stops the project server an earlier host left running (killed with SIGKILL, it
/// could not), when its process group still exists and its leader's start time is the recorded one;
/// a group whose id now belongs to another program is never touched. The record is removed either way.
pub fn stop_leftover(record: &Path) {
    if let Some((pgid, started)) = recorded(record) {
        if started_us(pgid) == Some(started) {
            unsafe { libc::killpg(pgid, libc::SIGTERM) };
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline && started_us(pgid) == Some(started) {
                std::thread::sleep(Duration::from_millis(50));
            }
            // Only the same group: a leader gone and its id reused in these two seconds is not signalled.
            if started_us(pgid).is_none_or(|now| now == started) {
                unsafe { libc::killpg(pgid, libc::SIGKILL) };
            }
            eprintln!("[earendel-host] live preview: the project's server an earlier host left (group {pgid}) was stopped");
        }
    }
    let _ = std::fs::remove_file(record);
}

/// Starts the project's own server for `page` when the page calls it, and gives the address to open; None
/// for a page that calls no server, a project with no server, or a server that did not answer in time.
pub fn start(root: &Path, page: &str) -> Option<(ProjectServer, String)> {
    start_recorded(root, page, record_file().as_deref())
}

/// [`start`], recording the server's process group in `record`.
pub fn start_recorded(root: &Path, page: &str, record: Option<&Path>) -> Option<(ProjectServer, String)> {
    if !calls_its_server(&page_and_scripts(root, page)) {
        return None;
    }
    launch(root, &served_path(page), record)
}

/// Starts the project's server whose own source holds its page ([`served_page`]) and gives its `/`.
pub fn start_served(root: &Path) -> Option<(ProjectServer, String)> {
    launch(root, "/", record_file().as_deref())
}

/// The project's server on a free port, once it answers `path`; None when it does not in time.
fn launch(root: &Path, path: &str, record: Option<&Path>) -> Option<(ProjectServer, String)> {
    let (program, args) = server_command(root)?;
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).and_then(|l| l.local_addr()).ok()?.port();
    let path = path.to_string();
    let mut command = earendel_child::command(program);
    command
        .args(&args)
        .current_dir(root)
        .env_clear()
        .envs(earendel_sandbox::terminal::open_environment())
        .env("PORT", port.to_string())
        .env("HOST", "127.0.0.1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            eprintln!("[earendel-host] live preview: `{program}` could not start in {} ({error}); the static preview is used", root.display());
            return None;
        }
    };
    let group = child.id() as i32;
    let record = record.and_then(|record| write_record(record, group));
    let deadline = Instant::now() + READY;
    let mut looked = Instant::now();
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            eprintln!("[earendel-host] live preview: the project's server ({program} {}) ended ({status}) before answering; the static preview is used", args.join(" "));
            end_group(&mut child, record.as_deref());
            return None;
        }
        if answers(port, &path, deadline) {
            return Some((ProjectServer { child, record, snapshot: None }, format!("http://127.0.0.1:{port}{path}")));
        }
        // A server that ignores PORT: the ports its process group listens on, twice a second.
        if looked.elapsed() >= Duration::from_millis(500) {
            looked = Instant::now();
            if let Some(own) = listening_ports(group).into_iter().filter(|p| *p != port).find(|p| answers(*p, &path, deadline)) {
                return Some((ProjectServer { child, record, snapshot: None }, format!("http://127.0.0.1:{own}{path}")));
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!(
        "[earendel-host] live preview: the project's server ({program} {}) did not answer on port {port} within {} s; the static preview is used",
        args.join(" "),
        READY.as_secs()
    );
    end_group(&mut child, record.as_deref());
    None
}

/// The TCP ports a process group listens on, from `lsof`.
fn listening_ports(group: i32) -> Vec<u16> {
    let output = earendel_child::command("/usr/sbin/lsof")
        .args(["-a", "-g", &group.to_string(), "-iTCP", "-sTCP:LISTEN", "-nP", "-Fn"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else { return Vec::new() };
    let mut ports: Vec<u16> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix('n')?.rsplit_once(':')?.1.parse().ok())
        .collect();
    ports.sort_unstable();
    ports.dedup();
    ports
}

/// The server's source that holds the page it serves (rc.5 walk, 2026-12-06: a counter's page kept in
/// main.js as a template string, served on / as text/html, no .html file): the file the project's server
/// runs ([`server_command`]: `node <file>` in package.json's `start`, else its main.js, server.js,
/// server.py or app.py), when it writes an HTML page (`<!doctype html`, `<html` or `text/html`). None for
/// a project with no server the host can start, or a server with no page (a JSON API is a service).
pub fn served_page(root: &Path) -> Option<String> {
    let (program, args) = server_command(root)?;
    let read = |name: &str| super::artifacts::project_source_bytes(root, name, SCRIPT_BYTES).map(|b| String::from_utf8_lossy(&b).to_ascii_lowercase());
    let source = if program == "npm" {
        let package: serde_json::Value = serde_json::from_slice(&super::artifacts::project_source_bytes(root, "package.json", SCRIPT_BYTES)?).ok()?;
        let start = package["scripts"]["start"].as_str()?.to_string();
        let mut words = start.split_whitespace();
        words.find(|w| *w == "node")?;
        words.find(|w| !w.starts_with('-'))?.trim_start_matches("./").to_string()
    } else {
        args.first()?.clone()
    };
    let text = read(&source)?;
    ["<!doctype html", "<html", "text/html"].iter().any(|mark| text.contains(mark)).then_some(source)
}

/// Whether the job's terminal is the Mac's own («open»): only then does the host start a project's own
/// server for a page; at Protected and Ask that program runs in the fence, never outside it. The
/// person's level in Arc's settings (what the Open WebUI chat's jobs run at), unless the bench names one.
pub fn terminal_open() -> bool {
    terminal_level() == "open"
}

/// The job's terminal level: the bench's (EARENDEL_TERMINAL) when it names one, else the person's in
/// Arc's settings. What a chat's job runs at and what «Apri» follows.
pub fn terminal_level() -> String {
    terminal_level_in(std::env::var("EARENDEL_TERMINAL").ok().as_deref(), &crate::arc_settings::ArcSettings::current())
}

pub(crate) fn terminal_level_in(bench: Option<&str>, settings: &crate::arc_settings::ArcSettings) -> String {
    bench.filter(|level| !level.is_empty()).unwrap_or(&settings.terminal_level).to_string()
}

#[cfg(test)]
fn terminal_open_in(bench: Option<&str>, settings: &crate::arc_settings::ArcSettings) -> bool {
    terminal_level_in(bench, settings) == "open"
}

/// The command that starts the project's server ([`server_command`]): `npm start`, `node main.js`,
/// `python3 server.py`…
pub fn served_command(root: &Path) -> Option<String> {
    let (program, args) = server_command(root)?;
    Some(std::iter::once(program.to_string()).chain(args).collect::<Vec<_>>().join(" "))
}

/// Whether something on `port` answers `path` with HTTP before `deadline` (two seconds at most).
fn answers(port: u16, path: &str, deadline: Instant) -> bool {
    use std::io::{Read, Write};
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(300)) else {
        return false;
    };
    let left = deadline.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(200), Duration::from_secs(2));
    let _ = stream.set_read_timeout(Some(left));
    let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    let mut head = [0u8; 8];
    stream.write_all(request.as_bytes()).is_ok() && stream.read_exact(&mut head).is_ok() && head.starts_with(b"HTTP/1.")
}

/// The address the project's server gives the page: its folder in public/ or static/ is the server's
/// root, and an index.html is its folder.
fn served_path(page: &str) -> String {
    let inside = crate::developer_runtime::answer::PAGE_FOLDERS
        .iter()
        .find_map(|folder| page.strip_prefix(folder).and_then(|rest| rest.strip_prefix('/')))
        .unwrap_or(page);
    let shown = match inside.rsplit_once('/') {
        Some((folder, name)) if name.eq_ignore_ascii_case("index.html") => format!("{folder}/"),
        None if inside.eq_ignore_ascii_case("index.html") => String::new(),
        _ => inside.to_string(),
    };
    let encoded: Vec<String> = shown.split('/').map(|part| url::form_urlencoded::byte_serialize(part.as_bytes()).collect::<String>().replace('+', "%20")).collect();
    format!("/{}", encoded.join("/"))
}

/// What starts the project's server: package.json's `start` script, else a main.js, server.js,
/// server.py or app.py that listens.
fn server_command(root: &Path) -> Option<(&'static str, Vec<String>)> {
    let read = |name: &str| super::artifacts::project_source_bytes(root, name, SCRIPT_BYTES).map(|b| String::from_utf8_lossy(&b).into_owned());
    let start = read("package.json")
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|package| package["scripts"]["start"].as_str().is_some_and(|s| !s.trim().is_empty()));
    if start {
        return Some(("npm", vec!["start".into()]));
    }
    let servers: [(&str, &'static str, &[&str]); 4] = [
        ("server.js", "node", &["listen("]),
        ("main.js", "node", &["listen("]),
        ("server.py", "python3", &["serve_forever", "HTTPServer", ".run(", "uvicorn"]),
        ("app.py", "python3", &["serve_forever", "HTTPServer", ".run(", "uvicorn"]),
    ];
    servers.into_iter().find_map(|(name, program, marks)| {
        read(name).filter(|text| marks.iter().any(|mark| text.contains(mark))).map(|_| (program, vec![name.to_string()]))
    })
}

/// The page's text and the text of the scripts it loads from the project.
fn page_and_scripts(root: &Path, page: &str) -> String {
    let read = |relative: &str| super::artifacts::project_source_bytes(root, relative, SCRIPT_BYTES).map(|b| String::from_utf8_lossy(&b).into_owned());
    let Some(mut text) = read(page) else { return String::new() };
    let folder = page.rsplit_once('/').map_or("", |(folder, _)| folder);
    let served = crate::developer_runtime::answer::PAGE_FOLDERS.iter().find(|f| folder == **f || folder.starts_with(&format!("{f}/"))).map_or("", |f| *f);
    let mut scripts = Vec::new();
    for (at, _) in text.match_indices("<script") {
        let tag = &text[at..text[at..].find('>').map_or(text.len(), |end| at + end)];
        let Some(src) = attribute(tag, "src") else { continue };
        if src.contains(':') || src.starts_with("//") {
            continue;
        }
        let relative = match src.strip_prefix('/') {
            Some(absolute) if served.is_empty() => absolute.to_string(),
            Some(absolute) => format!("{served}/{absolute}"),
            None if folder.is_empty() => src.trim_start_matches("./").to_string(),
            None => format!("{folder}/{}", src.trim_start_matches("./")),
        };
        if relative.split('/').all(|part| !part.is_empty() && part != "." && part != "..") {
            scripts.push(relative);
        }
    }
    for script in scripts.iter().take(20) {
        if let Some(more) = read(script) {
            text.push('\n');
            text.push_str(&more);
        }
    }
    text
}

/// A tag's attribute value, quoted or not.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.match_indices(name).find(|(i, _)| tag[..*i].ends_with(|c: char| c.is_ascii_whitespace()))?.0;
    let rest = tag[at + name.len()..].trim_start().strip_prefix('=')?.trim_start();
    match rest.chars().next()? {
        quote @ ('"' | '\'') => rest[1..].split(quote).next(),
        _ => rest.split(|c: char| c.is_ascii_whitespace() || c == '>').next(),
    }
}

/// Whether a page's scripts call its own server: `fetch`, `XMLHttpRequest.open`, `WebSocket` or
/// `EventSource` to a path of the page's origin (relative, `/…`, or built from `location`), or to an
/// address in a variable, which may be one.
fn calls_its_server(text: &str) -> bool {
    let calls = ["fetch(", "new WebSocket(", "new EventSource(", ".open("];
    calls.iter().any(|call| {
        text.match_indices(call).any(|(at, _)| {
            let mut argument = text[at + call.len()..].trim_start();
            if *call == ".open(" {
                // XMLHttpRequest's open(method, url): a quoted HTTP method first (window.open has none).
                let Some(rest) = quoted(argument).filter(|(method, _)| method.chars().all(|c| c.is_ascii_alphabetic()) && !method.is_empty()).map(|(_, rest)| rest) else {
                    return false;
                };
                let Some(rest) = rest.trim_start().strip_prefix(',') else { return false };
                argument = rest.trim_start();
            }
            match quoted(argument) {
                Some((address, _)) => own_address(address),
                // An address in a variable or an expression: it may be the page's own server.
                None => !argument.is_empty() && !argument.starts_with(')'),
            }
        })
    })
}

/// A string literal at the start of `text` (', " or `): its contents and what follows it.
fn quoted(text: &str) -> Option<(&str, &str)> {
    let quote = text.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let end = text[1..].find(quote)? + 1;
    Some((&text[1..end], &text[end + 1..]))
}

/// An address of the page's own origin: a path, or one built from `location`.
fn own_address(address: &str) -> bool {
    let lower = address.to_ascii_lowercase();
    if lower.contains("location.host") || lower.contains("location.origin") || lower.contains("location.port") {
        return true;
    }
    !(lower.contains("://") || lower.starts_with("//") || lower.starts_with("data:") || lower.starts_with("blob:") || lower.starts_with("mailto:"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_page_calls_its_server_only_on_its_own_origin() {
        for text in [
            "fetch('/api/count')",
            "fetch(`api/items/${id}`)",
            "fetch(\"./scores.json\")",
            "const ws = new WebSocket(`ws://${location.host}/live`);",
            "new EventSource('/events')",
            "x.open('POST', '/api/save'); x.send()",
            "fetch(API + '/count')",
        ] {
            assert!(calls_its_server(text), "{text}");
        }
        for text in [
            "fetch('https://api.example.com/v1')",
            "new WebSocket('wss://echo.example.org')",
            "window.open('help.html')",
            "b.onclick = () => b.textContent++",
            "fetch()",
        ] {
            assert!(!calls_its_server(text), "{text}");
        }
    }

    #[test]
    fn the_server_gives_the_page_at_its_folder() {
        assert_eq!(served_path("public/index.html"), "/");
        assert_eq!(served_path("index.html"), "/");
        assert_eq!(served_path("static/game/index.html"), "/game/");
        assert_eq!(served_path("public/about me.html"), "/about%20me.html");
        assert_eq!(served_path("site/page.html"), "/site/page.html");
    }

    #[test]
    fn a_script_tags_source_is_read() {
        assert_eq!(attribute("<script type=module src=\"app.js\"", "src"), Some("app.js"));
        assert_eq!(attribute("<script src=/js/main.js defer", "src"), Some("/js/main.js"));
        assert_eq!(attribute("<script data-src='x.js'", "src"), None);
    }

    /// Rc.5 walk (coordinator, 2026-12-06): the counter's page lived in main.js as a template string,
    /// served on / as text/html; no .html file. The page shows in the server's own source.
    pub(crate) const INLINE_NODE: &str = r#"'use strict';
const http = require('node:http');

const PAGE = `<!DOCTYPE html>
<html lang="it">
<head><meta charset="utf-8"><title>Contatore</title></head>
<body><div id="valore">0</div><button id="bottone">Fai clic</button>
<script>let n = 0; bottone.onclick = () => { valore.textContent = ++n; };</script>
</body>
</html>`;

function createServer() {
  return http.createServer((req, res) => {
    if (req.url === '/' || req.url === '/index.html') {
      const body = Buffer.from(PAGE, 'utf8');
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Length': body.length });
      return res.end(body);
    }
    const body = Buffer.from('<h1>404</h1>', 'utf8');
    res.writeHead(404, { 'Content-Type': 'text/html; charset=utf-8', 'Content-Length': body.length });
    res.end(body);
  });
}

module.exports = { createServer };

if (require.main === module) {
  const port = Number.parseInt(process.env.PORT ?? '8080', 10);
  const server = createServer();
  server.listen(port, '127.0.0.1', () => console.log(`http://127.0.0.1:${port}/`));
}
"#;

    fn project(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-served-page-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (path, text) in files {
            std::fs::write(dir.join(path), text).unwrap();
        }
        dir
    }

    /// Coordinator, rc.5: the level the host starts a project's server at is the person's (Arc's
    /// settings, what the Open WebUI chat's jobs run at), unless the bench names one (EARENDEL_TERMINAL).
    #[test]
    fn the_level_is_the_persons_unless_the_bench_names_one() {
        let setting = |level: &str| crate::arc_settings::ArcSettings::from_value(&serde_json::json!({"terminal_level": level}));
        assert!(terminal_open_in(None, &setting("open")));
        assert!(!terminal_open_in(None, &setting("protected")), "Settings › Protected, no bench level");
        assert!(!terminal_open_in(None, &setting("ask")));
        assert!(!terminal_open_in(Some(""), &setting("ask")), "an empty name is none");
        assert!(terminal_open_in(Some("open"), &setting("protected")), "the bench's level");
        assert!(!terminal_open_in(Some("protected"), &setting("open")));
    }

    #[test]
    fn a_server_whose_source_holds_its_page_serves_a_page_and_a_json_api_does_not() {
        let node = project("node", &[("package.json", r#"{"name": "contatore", "scripts": {"start": "node main.js", "test": "node --test"}}"#), ("main.js", INLINE_NODE), ("main.test.js", "require('node:test');")]);
        assert_eq!(served_page(&node).as_deref(), Some("main.js"));
        let python = project("python", &[("server.py", "from http.server import HTTPServer, BaseHTTPRequestHandler\nimport os\nPAGE = b\"\"\"<!doctype html><title>Counter</title><button>0</button>\"\"\"\nclass H(BaseHTTPRequestHandler):\n    def do_GET(self):\n        self.send_response(200)\n        self.send_header('Content-Type', 'text/html')\n        self.end_headers()\n        self.wfile.write(PAGE)\nHTTPServer(('127.0.0.1', int(os.environ.get('PORT', 8000))), H).serve_forever()\n")]);
        assert_eq!(served_page(&python).as_deref(), Some("server.py"));
        let flask = project("flask", &[("app.py", "from flask import Flask, render_template_string\napp = Flask(__name__)\n@app.route('/')\ndef home():\n    return render_template_string('<html><body><h1>Counter</h1></body></html>')\nif __name__ == '__main__':\n    app.run(port=5000)\n")]);
        assert_eq!(served_page(&flask).as_deref(), Some("app.py"));
        let api = project("api", &[("package.json", r#"{"scripts": {"start": "node server.js"}}"#), ("server.js", "const http = require('node:http');\nhttp.createServer((req, res) => {\n  res.writeHead(200, { 'Content-Type': 'application/json' });\n  res.end(JSON.stringify({ items: [] }));\n}).listen(process.env.PORT || 3000);\n")]);
        assert_eq!(served_page(&api), None, "a JSON API is a service");
        let no_server = project("none", &[("page.js", INLINE_NODE.replace("listen(", "nolisten(").as_str())]);
        assert_eq!(served_page(&no_server), None, "no server the host can start");
        for dir in [node, python, flask, api, no_server] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
