//! Differential driver (test tooling only): JSON lines on stdin, one JSON answer per line.
//! Used by `tests/rust_port/sandbox/differential.py` to compare with the Python implementation.
//!
//! Requests: `{"op": "parts", "relative", "internal"}`, `{"op": "policy", "host", "private",
//! "options"}`, `{"op": "shell_policy", "host", "private", "programs", "test_ports"}`,
//! `{"op": "migration_policy", "host", "directory", "sql"}`, `{"op": "bytes", "root", "relative",
//! "internal", "limit"}`, `{"op": "atomic", "root", "relative", "payload_hex", "internal"}`,
//! `{"op": "local_addresses"}`, `{"op": "execute", "sandbox", "private", "argv", "options" |
//! "shell_programs", "timeout", "sweep", "stdin_hex", "file_limit", "cancel_after", "path", "cwd",
//! "inherit_listener"}`, `{"op": "bench", ... "n"}`, `{"op": "probe", "sandbox", "private",
//! "flags"}`, `{"op": "probe_code", "outside", "target", "compiler"}`, `{"op": "sweep",
//! "sandbox", "programs"}`, `{"op": "shell_command"}` (SHELL_COMMAND). Answers: `{"ok": ...}` or `{"error": "<WorkspaceError code>"}`.
use std::io::{BufRead, Write};

use std::collections::BTreeSet;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use earendel_sandbox::exec::{Event, ExecError, Outcome, Request, Sandbox, Sweep};
use earendel_sandbox::fsops::{FsError, Root};
use earendel_sandbox::policy::{self, Host, Options, Tools, Writes};
use earendel_sandbox::ports::{local_addresses, LocalAddress};
use earendel_sandbox::probe;
use earendel_sandbox::{paths, WorkspaceError};
use serde_json::{json, Value};

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn optional(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn host(value: &Value) -> Host {
    let tools = &value["tools"];
    Host {
        root: text(&value["root"]),
        tools: Tools {
            python: text(&tools["python"]),
            rustc: optional(&tools["rustc"]),
            cargo: optional(&tools["cargo"]),
            node: optional(&tools["node"]),
            sandbox_exec: optional(&tools["sandbox-exec"]),
            clang: optional(&tools["clang"]),
            ffmpeg: optional(&tools["ffmpeg"]),
            ffprobe: optional(&tools["ffprobe"]),
        },
        lease_ports: value["lease_ports"]
            .as_array()
            .map(|ports| {
                ports
                    .iter()
                    .filter_map(|p| p.as_u64())
                    .map(|p| p as u16)
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn ports(value: &Value) -> Vec<i64> {
    value
        .as_array()
        .map(|ports| ports.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

fn options(value: &Value) -> Options {
    let flag = |name: &str| value[name].as_bool().unwrap_or(false);
    Options {
        loopback: flag("loopback"),
        gui: flag("gui"),
        compiler: flag("compiler"),
        children: flag("children"),
        writes: match value["writes"].as_str().unwrap_or("workspace") {
            "workspace" => Writes::Workspace,
            "private" => Writes::Private,
            _ => Writes::Build,
        },
        screen_capture: flag("screen_capture"),
        test_ports: ports(&value["test_ports"]),
    }
}

fn answer<T: Into<Value>>(result: Result<T, WorkspaceError>) -> Value {
    match result {
        Ok(value) => json!({"ok": value.into()}),
        Err(error) => json!({"error": error.code()}),
    }
}

fn fs_answer<T: Into<Value>>(result: Result<T, FsError>) -> Value {
    match result {
        Ok(value) => json!({"ok": value.into()}),
        Err(FsError::Workspace(error)) => json!({"error": error.code()}),
        Err(FsError::Os(errno)) => json!({"os_error": errno.raw_os_error()}),
        Err(FsError::UnsafeRoot) => json!({"error": "unsafe_root"}),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap_or(0))
        .collect()
}

fn handle(request: &Value) -> Value {
    match request["op"].as_str().unwrap_or_default() {
        "parts" => answer(
            paths::parts(
                request["relative"].as_str().unwrap_or_default(),
                request["internal"].as_bool().unwrap_or(false),
            )
            .map(|pieces| Value::from(pieces.into_iter().map(Value::from).collect::<Vec<_>>())),
        ),
        "policy" => answer(policy::policy(
            &host(&request["host"]),
            &text(&request["private"]),
            &options(&request["options"]),
        )),
        "shell_policy" => {
            let programs: Vec<String> = request["programs"]
                .as_array()
                .map(|p| p.iter().map(text).collect())
                .unwrap_or_default();
            answer(policy::shell_policy(
                &host(&request["host"]),
                &text(&request["private"]),
                &programs,
                &ports(&request["test_ports"]),
            ))
        }
        "migration_policy" => answer(policy::migration_policy(
            &host(&request["host"]),
            &text(&request["directory"]),
            &text(&request["sql"]),
        )),
        "bytes" => {
            let root = Root::from_resolved(text(&request["root"]).into());
            fs_answer(
                root.bytes(
                    &text(&request["relative"]),
                    request["internal"].as_bool().unwrap_or(false),
                    request["limit"].as_u64().unwrap_or(131072) as usize,
                )
                .map(|payload| hex(&payload)),
            )
        }
        "atomic" => {
            let root = Root::from_resolved(text(&request["root"]).into());
            fs_answer(
                root.atomic(
                    &text(&request["relative"]),
                    &unhex(&text(&request["payload_hex"])),
                    request["internal"].as_bool().unwrap_or(false),
                    0o600,
                )
                .map(|()| Value::Null),
            )
        }
        "local_addresses" => match local_addresses() {
            Ok(found) => json!({"ok": found.iter().map(|address| match address {
                LocalAddress::V4(ip) => json!([libc_af_inet(), ip.to_string(), 0]),
                LocalAddress::V6(ip, scope) => json!([libc_af_inet6(), ip.to_string(), scope]),
            }).collect::<Vec<_>>()}),
            Err(error) => json!({"os_error": error.raw_os_error()}),
        },
        "execute" => execute(request),
        "bench" => bench(request),
        "probe" => {
            let sandbox = sandbox(&request["sandbox"]);
            let flags = &request["flags"];
            let flag = |name: &str| flags[name].as_bool().unwrap_or(false);
            match probe::probe(
                &sandbox,
                std::path::Path::new(&text(&request["private"])),
                flag("loopback"),
                flag("gui"),
                flag("compiler"),
                flag("children"),
                &[],
            ) {
                Ok(verified) => json!({"ok": verified}),
                Err(error) => json!({"error": format!("{error:?}")}),
            }
        }
        "shell_command" => json!({"ok": earendel_sandbox::workspace::SHELL_COMMAND}),
        "probe_code" => {
            json!({"ok": probe::probe_code(&text(&request["outside"]), &text(&request["target"]), request["compiler"].as_bool().unwrap_or(false))})
        }
        "sweep" => {
            let sandbox = sandbox(&request["sandbox"]);
            let programs: BTreeSet<String> = request["programs"]
                .as_array()
                .map(|p| p.iter().map(text).collect())
                .unwrap_or_default();
            json!({"ok": sandbox.sweep(&programs)})
        }
        other => json!({"error": format!("unknown op {other}")}),
    }
}

fn sandbox(value: &Value) -> Sandbox {
    let host = host(value);
    Sandbox {
        root: Root::from_resolved(host.root.clone().into()),
        host,
        sdk: optional(&value["sdk"]),
        arm64: value["arm64"].as_bool().unwrap_or(false),
    }
}

fn outcome(result: &Outcome) -> Value {
    let mut value = json!({"ok": result.ok, "exit_code": result.exit_code, "stdout": result.stdout, "stderr": result.stderr,
                           "timed_out": result.timed_out, "cancelled": result.cancelled});
    if let Some(reason) = result.reason {
        value["reason"] = json!(reason);
    }
    value
}

/// One `_execute` call as the Python side makes it (the policy is computed here for this side's
/// own private directory).
fn run_once(request: &Value, sandbox: &Sandbox) -> Result<Outcome, ExecError> {
    let private = std::path::PathBuf::from(text(&request["private"]));
    let policy = match request["shell_programs"].as_array() {
        Some(programs) => {
            let programs: Vec<String> = programs.iter().map(text).collect();
            policy::shell_policy(&sandbox.host, &text(&request["private"]), &programs, &[])
                .expect("shell policy")
        }
        None => sandbox
            .policy(&private, &options(&request["options"]))
            .expect("policy"),
    };
    let argv: Vec<String> = request["argv"]
        .as_array()
        .map(|a| a.iter().map(text).collect())
        .unwrap_or_default();
    let mut call = Request::new(
        argv,
        policy,
        private,
        request["timeout"].as_f64().unwrap_or(30.0),
    );
    call.sweep = match &request["sweep"] {
        Value::Bool(true) => Sweep::Homes,
        Value::Array(programs) => Sweep::Programs(programs.iter().map(text).collect()),
        _ => Sweep::No,
    };
    if let Some(hex) = request["stdin_hex"].as_str() {
        call.stdin = Some(unhex(hex));
    }
    if let Some(limit) = request["file_limit"].as_u64() {
        call.file_limit = limit;
    }
    call.path = optional(&request["path"]);
    call.cwd = optional(&request["cwd"]).map(Into::into);
    // A listener passed from host descriptor 100 (the child has it as 3, `ffi::INHERITED_BASE`;
    // the Python side kept 100) and a host descriptor above the child's RLIMIT_NOFILE (400) that
    // is never passed.
    let listener = request["inherit_listener"]
        .as_bool()
        .unwrap_or(false)
        .then(|| std::net::TcpListener::bind("127.0.0.1:0").expect("listener"));
    let passed = listener
        .as_ref()
        .map(|l| rustix::io::fcntl_dupfd_cloexec(l, 100).expect("dup"));
    let high = listener
        .as_ref()
        .map(|l| rustix::io::fcntl_dupfd_cloexec(l, 400).expect("dup"));
    if let Some(passed) = &passed {
        call.inherited_fds = vec![passed.as_raw_fd()];
    }
    let event = Event::new();
    let setter = request["cancel_after"].as_f64().map(|seconds| {
        let event = event.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(seconds));
            event.set();
        })
    });
    if setter.is_some() {
        call.cancel = vec![event];
    }
    let result = sandbox.execute(call);
    if let Some(setter) = setter {
        let _ = setter.join();
    }
    drop((high, passed, listener));
    result
}

fn execute(request: &Value) -> Value {
    let sandbox = sandbox(&request["sandbox"]);
    match run_once(request, &sandbox) {
        Ok(result) => json!({"ok": outcome(&result)}),
        Err(error) => json!({"error": format!("{error:?}")}),
    }
}

/// Host overhead: `n` runs of the same request, each timed around `Sandbox::execute`; each run
/// gets a fresh private directory `<private>/<i>`.
fn bench(request: &Value) -> Value {
    let sandbox = sandbox(&request["sandbox"]);
    let base = text(&request["private"]);
    let mut seconds = Vec::new();
    for index in 0..request["n"].as_u64().unwrap_or(20) {
        let private = format!("{base}/{index}");
        std::fs::create_dir(&private).expect("private");
        let mut one = request.clone();
        one["private"] = json!(private);
        let started = Instant::now();
        let result = run_once(&one, &sandbox).expect("execute");
        seconds.push(started.elapsed().as_secs_f64());
        assert!(result.ok, "{result:?}");
    }
    json!({"ok": seconds})
}

fn libc_af_inet() -> i32 {
    2
}

fn libc_af_inet6() -> i32 {
    30
}

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.expect("stdin");
        let request: Value = serde_json::from_str(&line).expect("one JSON request per line");
        writeln!(stdout, "{}", handle(&request)).expect("stdout");
        stdout.flush().expect("stdout");
    }
}
