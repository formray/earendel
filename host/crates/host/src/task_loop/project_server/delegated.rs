//! A delegated service is an opt-in preview. Only an approved snapshot and
//! the selected system runtime are available, even with an Open terminal.
use super::{write_record, ProjectServer, READY};
use earendel_sandbox::policy::quote;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

pub(super) struct Snapshot(PathBuf);

impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Snapshot {
    fn make(files: BTreeMap<String, String>) -> Option<Self> {
        let dir = std::env::temp_dir().canonicalize().ok()?.join(format!(
            "earendel-preview-{}",
            earendel_chat::store::new_id()
        ));
        fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
        let own = Self(dir);
        for (name, body) in files {
            if name.contains('\\')
                || name.chars().any(char::is_control)
                || name.split('/').any(|s| s.is_empty() || s.starts_with('.'))
            {
                return None;
            }
            let file = own.0.join(name);
            fs::create_dir_all(file.parent()?).ok()?;
            fs::File::create_new(file)
                .ok()?
                .write_all(body.as_bytes())
                .ok()?;
        }
        Some(own)
    }
}

fn safe_path(path: &str) -> bool {
    path == "/"
        || path.len() <= 256
            && path.strip_prefix('/').is_some_and(|tail| {
                tail.split('/').all(|s| {
                    !s.is_empty()
                        && !s.starts_with('.')
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                })
            })
}

/// Never resolve an executable against PATH, the project, npm or a shell.
/// Run the Python framework's interpreter directly, without its launcher.
fn runtime(python: bool) -> Option<(PathBuf, PathBuf)> {
    let paths: &[&str] = if python {
        &[
            "/opt/homebrew/bin/python3",
            "/usr/local/bin/python3",
            "/Applications/Xcode.app/Contents/Developer/usr/bin/python3",
            "/Library/Developer/CommandLineTools/usr/bin/python3",
        ]
    } else {
        &["/opt/homebrew/bin/node", "/usr/local/bin/node"]
    };
    paths.iter().find_map(|name| {
        let program = Path::new(name).canonicalize().ok()?;
        if ![
            "/opt/homebrew/Cellar",
            "/usr/local/Cellar",
            "/usr/local/bin",
            "/Library/Frameworks/Python.framework",
            "/Applications/Xcode.app/Contents/Developer",
            "/Library/Developer/CommandLineTools",
        ]
        .iter()
        .any(|base| program.starts_with(base))
        {
            return None;
        }
        if !python {
            return program.is_file().then(|| (program.clone(), program));
        }
        let framework = program.parent()?.parent()?;
        let binary = framework
            .join("Resources/Python.app/Contents/MacOS/Python")
            .canonicalize()
            .ok()?;
        (binary.starts_with(framework) && binary.is_file()).then(|| (binary, framework.to_owned()))
    })
}

fn policy(dir: &Path, binary: &Path, libraries: &Path, port: u16) -> Option<String> {
    let parents = dir
        .ancestors()
        .skip(1)
        .map(|p| Some(format!("(literal {})", quote(p.to_str()?))))
        .collect::<Option<Vec<_>>>()?
        .join(" ");
    let (binary, libraries, dir) = (
        quote(binary.to_str()?),
        quote(libraries.to_str()?),
        quote(dir.to_str()?),
    );
    Some(format!(
        r##"(version 1)
(deny default)
(allow process-exec (literal {binary}))
(allow sysctl-read)
(allow file-read-metadata {parents} (subpath "/opt/homebrew") (subpath "/usr/local")
       (subpath "/System") (subpath "/usr/lib") (subpath "/private/var/db"))
(allow file-read* (literal "/") (literal "/dev/null") (literal "/dev/random")
       (literal "/dev/urandom") (subpath "/private/var/db/timezone"))
(allow file-read* file-map-executable (subpath "/usr/lib") (subpath "/System/Library")
       (subpath "/private/var/db/dyld") (subpath {libraries})
       (regex #"^/(opt/homebrew|usr/local)/Cellar/[^/]+/[^/]+/lib/.*[.]dylib$"))
(allow file-read* file-write* (subpath {dir}))
(allow file-write* (literal "/dev/null"))
(allow network-inbound (local tcp "localhost:{port}"))"##
    ))
}

/// The sandbox limits the port but some macOS versions still permit a
/// wildcard bind. Only an exact IPv4 loopback listener on our PID qualifies.
fn owns_listener(pid: u32, port: u16) -> Option<bool> {
    let result = earendel_child::command("/usr/sbin/lsof")
        .env_clear()
        .args([
            "-nP",
            "-a",
            "-p",
            &pid.to_string(),
            "-iTCP",
            "-sTCP:LISTEN",
            "-Fn",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = std::str::from_utf8(&result.stdout).ok()?;
    let mut names = text.lines().filter_map(|s| s.strip_prefix('n'));
    let addr = names.next()?;
    Some(
        result.status.success()
            && text.lines().next()? == format!("p{pid}")
            && addr == format!("127.0.0.1:{port}")
            && names.next().is_none(),
    )
}

fn ok_status(line: &[u8]) -> bool {
    (line.starts_with(b"HTTP/1.1 ") || line.starts_with(b"HTTP/1.0 "))
        && matches!(
            line.get(9..13),
            Some([b'2', b'0'..=b'9', b'0'..=b'9', b' '])
        )
}

fn responds(port: u16, path: &str, deadline: Instant) -> Option<()> {
    let mut socket =
        TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(300))
            .ok()?;
    socket
        .set_write_timeout(Some(Duration::from_secs(1)))
        .ok()?;
    write!(
        socket,
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    // Bound the complete header, including a server that trickles bytes.
    // A partial status line, redirect or error must not produce an Open link.
    let mut head = [0; 16 * 1024];
    let mut n = 0usize;
    while n < head.len() {
        let remaining = deadline.checked_duration_since(Instant::now())?;
        socket.set_read_timeout(Some(remaining)).ok()?;
        let read = socket.read(&mut head[n..]).ok()?;
        if read == 0 {
            return None;
        }
        let start = n.saturating_sub(3);
        n += read;
        if head[start..n].windows(4).any(|s| s == b"\r\n\r\n") {
            return ok_status(&head[..n]).then_some(());
        }
    }
    None
}

pub(super) fn launch(
    files: BTreeMap<String, String>,
    entry: &str,
    path: &str,
    record: Option<&Path>,
) -> Option<(ProjectServer, String)> {
    if !safe_path(path) {
        return None;
    }
    let python = match entry {
        "server.py" | "app.py" => true,
        "server.js" | "main.js" => false,
        _ => return None,
    };
    let source = files.get(entry)?;
    let port_arg = python && (source.contains("argparse") || source.contains("sys.argv"));
    let named = source.contains("\"--port\"") || source.contains("'--port'");
    let (binary, libraries) = runtime(python)?;
    let snapshot = Snapshot::make(files)?;
    let dir = &snapshot.0;
    let port = TcpListener::bind(("127.0.0.1", 0))
        .ok()?
        .local_addr()
        .ok()?
        .port();
    let mut command = earendel_child::command("/usr/bin/sandbox-exec");
    command
        .arg("-p")
        .arg(policy(dir, &binary, &libraries, port)?)
        .arg(&binary);
    if python {
        command.args(["-B", "-E", "-s", "-S", entry]);
        if port_arg {
            if named {
                command.arg("--port");
            }
            command.arg(port.to_string());
        }
    } else {
        command.args(["--no-addons", entry]);
    }
    let child = command
        .env_clear()
        .env("HOME", dir)
        .env("TMPDIR", dir)
        .env("LANG", "en_US.UTF-8")
        .env("OPENSSL_CONF", "/dev/null")
        .env("PORT", port.to_string())
        .env("HOST", "127.0.0.1")
        .current_dir(dir)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let pid = child.id();
    let mut server = ProjectServer {
        child,
        record: None,
        snapshot: Some(snapshot),
    };
    if let Some(record) = record {
        server.record = Some(write_record(record, pid as i32)?);
    }
    let deadline = Instant::now() + READY;
    while server.alive() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        let Some(own) = owns_listener(pid, port) else {
            continue;
        };
        if !own || !earendel_sandbox::ffi::sandboxed(pid as i32) {
            return None;
        }
        responds(port, path, deadline)?;
        if server.alive() && owns_listener(pid, port) == Some(true) {
            return Some((server, format!("http://127.0.0.1:{port}{path}")));
        }
        return None;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_command_line_or_ambiguous_path_can_select_a_server() {
        for path in [
            "",
            "stats",
            "//other",
            "/..",
            "/a/../b",
            "/%2e",
            "/x?y",
            "/x\r\nHost: other",
        ] {
            assert!(!safe_path(path), "{path:?}");
        }
        for path in ["/", "/health", "/stats", "/api/v1/status"] {
            assert!(safe_path(path));
        }
        for path in ["../bad", "/tmp/bad", "a//b", "a/.env", "a/../b", "a\\b"] {
            assert!(Snapshot::make(BTreeMap::from([(path.into(), "x".into())])).is_none());
        }
        assert!(launch(
            BTreeMap::from([("run.sh".into(), "true".into())]),
            "run.sh",
            "/",
            None
        )
        .is_none());
        assert!(launch(BTreeMap::new(), "server.py", "/", None).is_none());
        assert!(!ok_status(b"HTTP/1.1 404 Not Found\r\n"));
        assert!(!ok_status(b"HTTP/1.1 302 Found\r\n"));
        assert!(!ok_status(b"HTTP/1.1 2000 Not a status\r\n"));
        assert!(ok_status(b"HTTP/1.0 200 OK\r\n"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn python_positional_port_is_local_in_a_disposable_snapshot() {
        let script = r#"import argparse, os, pathlib
from http.server import BaseHTTPRequestHandler, HTTPServer
p = argparse.ArgumentParser()
p.add_argument("port", type=int)
port = p.parse_args().port
assert int(os.environ["PORT"]) == port and os.environ["HOME"] == os.getcwd()
assert "PATH" not in os.environ
assert pathlib.Path("front/client.js").read_text() == "ok"
pathlib.Path("scratch").write_text("local")
class H(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200 if self.path == "/stats" else 404)
        self.end_headers()
HTTPServer(("127.0.0.1", port), H).serve_forever()
"#;
        let files = BTreeMap::from([
            ("app.py".into(), script.into()),
            ("front/client.js".into(), "ok".into()),
        ]);
        let (mut child, address) =
            launch(files, "app.py", "/stats", None).expect("Python test server");
        let dir = child.snapshot.as_ref().unwrap().0.clone();
        assert_eq!(fs::read_to_string(dir.join("scratch")).unwrap(), "local");
        assert!(address.starts_with("http://127.0.0.1:") && address.ends_with("/stats"));
        assert!(child.alive());
        child.stop();
        assert!(!dir.exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn node_environment_port_obeys_the_requested_status_and_ignores_package_scripts() {
        let script = r#"require('node:http').createServer((req, res) => {
    res.writeHead(req.url === '/health' ? 200 : 404); res.end('done');
}).listen(Number(process.env.PORT), process.env.HOST);"#;
        let files = BTreeMap::from([
            ("main.js".into(), script.into()),
            (
                "package.json".into(),
                r#"{"scripts":{"start":"exit 1"}}"#.into(),
            ),
        ]);
        assert!(launch(files.clone(), "main.js", "/stats", None).is_none());
        let (server, address) =
            launch(files, "main.js", "/health", None).expect("Node test server");
        assert!(address.ends_with("/health"));
        server.stop();
    }
}
