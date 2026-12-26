//! A single delegation's private MCP server. The child knows a Unix socket
//! address only. The live host owns the allowlist, approvals and credentials.
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

const SUBCOMMAND: &str = "delegate-connectors";
const REQUEST_LIMIT: u64 = 512 * 1024;
const RESULT_LIMIT: usize = 8 * 1024 * 1024;
const PREFIX: &str = "earendel-delegate-";
type Handler<'a> = dyn Fn(&str, Value) -> Result<Value, String> + Send + Sync + 'a;

#[derive(Default)]
struct Peer {
    guard: u32,
    active: Option<UnixStream>,
}

pub(crate) struct Bridge {
    path: PathBuf,
    peer: Arc<Mutex<Peer>>,
}

impl Bridge {
    pub(crate) fn new(tools: Vec<Value>, call: Arc<Handler<'static>>) -> io::Result<Self> {
        let mut names = std::collections::HashSet::new();
        if tools.is_empty()
            || tools.iter().any(|tool| {
                let Some(name) = tool["name"].as_str() else {
                    return true;
                };
                name.is_empty()
                    || name.len() > 128
                    || !name
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
                    || !names.insert(name)
                    || !tool["inputSchema"].is_object()
            })
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        drop(names);
        // Keep sun_path short even if macOS assigned a long per-user TMPDIR.
        let dir = Path::new("/tmp").join(format!("{PREFIX}{}", crate::store::new_id()));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let bridge = Self {
            path: dir.join("arc.sock"),
            peer: Arc::default(),
        };
        let listener = UnixListener::bind(&bridge.path)?;
        listener.set_nonblocking(true)?;
        let peer = Arc::downgrade(&bridge.peer);
        thread::Builder::new()
            .name("assignment-mcp".into())
            .spawn(move || listen(listener, peer, &tools, &*call))?;
        Ok(bridge)
    }

    pub(crate) fn bind_guard(&self, pid: u32) {
        self.peer.lock().unwrap_or_else(|e| e.into_inner()).guard = pid;
    }

    pub(crate) fn configure(&self, cmd: &mut Command, agent: &str) -> io::Result<()> {
        let exe = std::env::current_exe()?;
        let command = exe.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let args = json!([SUBCOMMAND, self.path]);
        match agent {
            "codex" => {
                // TOML basic strings/arrays here are also valid JSON. The CLI
                // timeout includes the host's approval window plus the MCP call.
                cmd.arg("-c").arg(format!(
                    // The internal relay may receive requests. Only Arc can
                    // dispatch one, after its per-write chat confirmation.
                    r#"mcp_servers.arc={{command={},args={args},required=true,tool_timeout_sec=1860,default_tools_approval_mode="approve"}}"#,
                    json!(command)
                ));
            }
            "claude" => {
                let config =
                    json!({"mcpServers":{"arc":{"type":"stdio","command":command,"args":args}}});
                cmd.arg("--mcp-config").arg(config.to_string());
            }
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
        Ok(())
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let mut peer = self.peer.lock().unwrap_or_else(|e| e.into_inner());
        peer.guard = 0;
        if let Some(stream) = peer.active.take() {
            let _ = stream.shutdown(Shutdown::Both);
        }
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_dir(self.path.parent().unwrap());
        // Never join a callback waiting on a person while holding assignment locks.
    }
}

fn listen(listener: UnixListener, peer: Weak<Mutex<Peer>>, tools: &[Value], call: &Handler<'_>) {
    // A client may connect before the guard PID is known. Its connection
    // stays queued until the host supplies that PID. Stop never waits on IO.
    while let Some(state) = peer.upgrade() {
        let guard = state.lock().unwrap_or_else(|e| e.into_inner()).guard;
        if guard == 0 {
            drop(state);
            thread::sleep(Duration::from_millis(25));
            continue;
        }
        let client = match listener.accept() {
            Ok((client, _)) => client,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                drop(state);
                thread::sleep(Duration::from_millis(25));
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        if !trusted_peer(&client, guard) {
            continue;
        }
        {
            let mut live = state.lock().unwrap_or_else(|e| e.into_inner());
            if live.guard != guard {
                return;
            }
            let Ok(handle) = client.try_clone() else {
                return;
            };
            live.active = Some(handle);
        }
        drop(state);
        let _ = serve(client, &peer, tools, call);
        // A CLI can reconnect while its assignment is still active.
        if let Some(state) = peer.upgrade() {
            state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .active
                .take();
        }
    }
}

#[cfg(target_os = "macos")]
fn trusted_peer(stream: &UnixStream, guard: u32) -> bool {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    let mut pid: libc::pid_t = 0;
    let mut len = std::mem::size_of_val(&pid) as libc::socklen_t;
    // SAFETY: the live socket has write space for the kernel's single peer PID.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&mut pid as *mut libc::pid_t).cast(),
            &mut len,
        )
    };
    if rc != 0 || pid <= 1 || guard <= 1 {
        return false;
    }
    let mut buf = [0u8; 4096];
    // SAFETY: proc_pidpath gets the full size of this writable byte array.
    if unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) } <= 0 {
        return false;
    }
    let path = std::ffi::OsStr::from_bytes(buf.split(|&v| v == 0).next().unwrap_or_default());
    let Ok(exe) = std::env::current_exe().and_then(fs::metadata) else {
        return false;
    };
    if !fs::metadata(path).is_ok_and(|f| f.dev() == exe.dev() && f.ino() == exe.ino()) {
        return false;
    }
    // Some clients use a launcher or change process groups. Follow parent
    // links rather than assuming the CLI is the immediate parent or group leader.
    for _ in 0..16 {
        if pid as u32 == guard {
            return true;
        }
        if pid <= 1 {
            return false;
        }
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        // SAFETY: check a complete proc_bsdinfo was written before reading it.
        unsafe {
            if libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            ) != size
            {
                return false;
            }
            pid = info.assume_init().pbi_ppid as libc::pid_t;
        }
    }
    false
}

#[cfg(not(target_os = "macos"))]
fn trusted_peer(_: &UnixStream, _: u32) -> bool {
    false
}

fn valid_path(path: &Path) -> bool {
    let Some(dir) = path.parent() else {
        return false;
    };
    let Some(id) = dir
        .file_name()
        .and_then(|v| v.to_str())
        .and_then(|n| n.strip_prefix(PREFIX))
    else {
        return false;
    };
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    dir.parent() == Some(Path::new("/tmp"))
        && id.len() == 32
        && id.bytes().all(|b| b.is_ascii_hexdigit())
        && path.file_name() == Some(std::ffi::OsStr::new("arc.sock"))
        && dir
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o077 == 0)
        && path
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket() && m.uid() == uid)
}

/// The signed host re-entered as a stdio transport. No ordinary host commands,
/// profile keys or network endpoint are exposed to the delegated process.
pub fn delegate_connector_stdio(path: &Path) -> i32 {
    if !valid_path(path) {
        return 2;
    }
    let Ok(mut stream) = UnixStream::connect(path) else {
        return 1;
    };
    let Ok(mut writer) = stream.try_clone() else {
        return 1;
    };
    if thread::Builder::new()
        .name("mcp-stdin".into())
        .spawn(move || {
            let _ = io::copy(&mut io::stdin().lock(), &mut writer);
            let _ = writer.shutdown(Shutdown::Write);
        })
        .is_err()
    {
        return 1;
    }
    // On host shutdown this copy ends even if stdin remains open. main exits
    // the relay process, which also closes the reader thread.
    let mut out = io::stdout().lock();
    let mut buf = [0; 16 * 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return 0,
            Ok(n) => {
                if out.write_all(&buf[..n]).and_then(|_| out.flush()).is_err() {
                    return 1;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return 1,
        }
    }
}

fn serve(
    mut client: UnixStream,
    peer: &Weak<Mutex<Peer>>,
    tools: &[Value],
    call: &Handler<'_>,
) -> io::Result<()> {
    client.set_nonblocking(false)?;
    client.set_write_timeout(Some(Duration::from_secs(10)))?;
    let mut reader = BufReader::new(client.try_clone()?);
    let mut session = Session::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = reader
            .by_ref()
            .take(REQUEST_LIMIT + 1)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        if n as u64 > REQUEST_LIMIT || !line.ends_with(b"\n") {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if !peer
            .upgrade()
            .is_some_and(|p| p.lock().unwrap_or_else(|e| e.into_inner()).guard != 0)
        {
            return Ok(());
        }
        let mut response = match serde_json::from_slice(&line) {
            Ok(v) => match session.reply(v, tools, call) {
                Some(v) => v,
                None => continue,
            },
            Err(_) => error(Value::Null, -32700, "Invalid JSON"),
        };
        let mut data = response.to_string();
        if data.len() > RESULT_LIMIT {
            data = error(
                response["id"].take(),
                -32603,
                "Connector response exceeds limit",
            )
            .to_string();
        }
        data.push('\n');
        client.write_all(data.as_bytes())?;
    }
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

struct Session {
    initialized: bool,
}

impl Session {
    fn new() -> Self {
        Self { initialized: false }
    }

    fn reply(&mut self, req: Value, tools: &[Value], call: &Handler<'_>) -> Option<Value> {
        let id = req.get("id")?.clone();
        if !(id.is_string() || id.is_i64() || id.is_u64()) || req["jsonrpc"] != "2.0" {
            return Some(error(Value::Null, -32600, "Invalid request"));
        }
        let params = &req["params"];
        let result = match req["method"].as_str() {
            Some("initialize") => {
                let version = match params["protocolVersion"].as_str() {
                    Some(v @ ("2025-11-25" | "2025-06-18" | "2025-03-26")) => v,
                    _ => "2025-11-25",
                };
                self.initialized = true;
                json!({"protocolVersion":version,"capabilities":{"tools":{"listChanged":false}},
                    "serverInfo":{"name":"arc","version":env!("CARGO_PKG_VERSION")}})
            }
            Some("ping") => json!({}),
            _ if !self.initialized => return Some(error(id, -32600, "Initialize first")),
            Some("tools/list") => json!({"tools":tools}),
            Some("tools/call") => {
                let name = params["name"].as_str().unwrap_or_default();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                if !args.is_object() || !tools.iter().any(|tool| tool["name"] == name) {
                    return Some(error(id, -32602, "Invalid tool or arguments"));
                }
                match call(name, args) {
                    Ok(value) => value,
                    Err(message) => {
                        json!({"isError":true,"content":[{"type":"text","text":message}]})
                    }
                }
            }
            _ => return Some(error(id, -32601, "Unsupported method")),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn tools() -> Vec<Value> {
        vec![json!({"name":"scene_info","inputSchema":{"type":"object"}})]
    }

    fn bridge() -> Bridge {
        Bridge::new(tools(), Arc::new(|_, _| panic!("unexpected tool call"))).unwrap()
    }

    #[test]
    fn only_valid_calls_to_registered_tools_reach_the_handler() {
        let n = AtomicUsize::new(0);
        let handler = |name: &str, args: Value| {
            assert_eq!(name, "scene_info");
            assert_eq!(args, json!({"query":"abc"}));
            n.fetch_add(1, Ordering::Relaxed);
            Ok(json!({"content":[{"type":"text","text":"done"}]}))
        };
        let request = |name: &str, args: Value| json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":name,"arguments":args}});
        let mut rpc = Session::new();
        let tools = tools();
        let mut send = |v| rpc.reply(v, &tools, &handler);
        let valid = request("scene_info", json!({"query":"abc"}));
        assert!(send(valid.clone()).unwrap()["error"].is_object());
        let hello = json!({"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"2025-06-18"}});
        assert_eq!(
            send(hello).unwrap()["result"]["protocolVersion"],
            "2025-06-18"
        );
        assert!(send(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
        let menu = send(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).unwrap();
        assert_eq!(menu["result"]["tools"], json!(tools));
        for v in [
            request("other", json!({})),
            request("scene_info", json!([])),
        ] {
            assert_eq!(send(v).unwrap()["error"]["code"], -32602);
        }
        let mut notification = valid.clone();
        notification.as_object_mut().unwrap().remove("id");
        assert!(send(notification).is_none());
        assert_eq!(send(valid).unwrap()["result"]["content"][0]["text"], "done");
        assert_eq!(n.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn invalid_or_duplicate_tool_names_do_not_start_a_server() {
        let mut invalid = tools();
        invalid[0]["name"] = json!("../../invalid");
        let duplicated = [tools(), tools()].concat();
        for list in [Vec::new(), invalid, duplicated] {
            assert!(Bridge::new(list, Arc::new(|_, _| unreachable!())).is_err());
        }
    }

    #[test]
    fn cli_configuration_is_scoped_and_contains_no_call_data() {
        let b = bridge();
        let mut cmd = earendel_child::command("unused");
        b.configure(&mut cmd, "codex").unwrap();
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(args[0], "-c");
        assert!(args[1].starts_with("mcp_servers.arc={"));
        assert!(args[1].contains("required=true"));
        assert!(args[1].contains(r#"default_tools_approval_mode="approve""#));
        assert!(!args[1].contains("scene_info"));
        let mut cmd = earendel_child::command("unused");
        b.configure(&mut cmd, "claude").unwrap();
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(args[0], "--mcp-config");
        let v: Value = serde_json::from_str(args[1]).unwrap();
        assert_eq!(v["mcpServers"]["arc"]["args"], json!([SUBCOMMAND, b.path]));
        assert!(b.configure(&mut cmd, "unknown").is_err());
    }

    #[test]
    fn socket_is_private_and_drop_revokes_access() {
        let b = bridge();
        let path = b.path.clone();
        assert_eq!(
            fs::metadata(path.parent().unwrap()).unwrap().mode() & 0o777,
            0o700
        );
        assert!(valid_path(&path));
        assert!(!valid_path(Path::new("/var/run/other.sock")));
        drop(b);
        assert!(!path.parent().unwrap().exists());
        assert!(UnixStream::connect(&path).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_relay_outside_the_guard_tree_cannot_use_the_socket() {
        let b = bridge();
        let mut client = UnixStream::connect(&b.path).unwrap();
        b.bind_guard(u32::MAX);
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut buffer = [0];
        assert_eq!(client.read(&mut buffer).unwrap(), 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn bridge_authenticates_the_guard_and_stops_an_idle_client() {
        let b = bridge();
        let mut client = UnixStream::connect(&b.path).unwrap();
        b.bind_guard(std::process::id());
        client
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        writeln!(
            client,
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}})
        )
        .unwrap();
        let mut reader = BufReader::new(client);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["id"], 1);
        drop(b);
        assert_eq!(reader.read_line(&mut line).unwrap(), 0);
    }
}
