//! Rust ports of the `test_developer_api` tests that patch Python internals (`os.pipe`,
//! `os.set_blocking`, `threading.Thread.start`, `Workspace._execute` with `_on_spawn`), and the
//! security review M2 (D10) with a real sandboxed Node program.

use super::*;
use earendel_sandbox::exec::ExecError;
use earendel_sandbox::workspace::HostConfig;
use std::path::Path;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        let path = std::env::temp_dir().join(format!("earendel-api-test-{}", &uuid_hex()[..12]));
        std::fs::create_dir_all(&path).unwrap();
        Temp(path.canonicalize().unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn python() -> String {
    ["/opt/homebrew/bin/python3", "/usr/bin/python3"].iter().find(|p| Path::new(p).exists()).expect("python3").to_string()
}

/// `setUp`: a workspace with the echo server, or `None` when Node or sandbox-exec is missing
/// (Python: `skipTest('installed Node and sandbox required')`).
fn setup(temp: &Temp) -> Option<SharedWorkspace> {
    let mut ws = Workspace::new(&temp.0.join("project"), &HostConfig { python: python(), support_dir: None }).unwrap();
    if ws.tools.node.is_none() || ws.tools.sandbox_exec.is_none() {
        return None;
    }
    ws.write_file("index.html", "<h1>Frontend</h1>").unwrap();
    ws.write_file(
        "server.mjs",
        "export async function handleRequest(req,res) {\n  let text=''; for await(const chunk of req) text+=chunk;\n  res.writeHead(req.url==='/api/error'?422:200,{'content-type':'application/json'});\n  res.end(JSON.stringify({path:req.url,body:text,method:req.method}));\n}",
    )
    .unwrap();
    Some(Arc::new(Mutex::new(ws)))
}

/// `request(lease, path)`: status and body over a real connection.
fn request(lease: &LoopbackLease, path: &str) -> (u16, Vec<u8>) {
    let (host, port) = lease.endpoint();
    let socket = client::connect(&host, port, Duration::from_secs(4)).unwrap();
    client::send_request(&socket, &host, port, "GET", path, &[], None).unwrap();
    let mut reader = Reader::new(socket.clone());
    let mut response = client::read_response(&mut reader, "GET").unwrap();
    let body = response.read(&mut reader, 1 << 20).unwrap();
    (response.status, body)
}

fn tmp_entries(ws: &SharedWorkspace) -> usize {
    let root = lock(ws).root().to_path_buf();
    std::fs::read_dir(root.join(".earendel-tmp")).unwrap().count()
}

fn policy_files(root: &Path) -> usize {
    std::fs::read_dir(root.join(".earendel")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("policy-")).count()
}

/// `kill(pid, 0)` and `killpg(pid, 0)` both report no such process.
fn gone(pid: i32) -> bool {
    let pid = rustix::process::Pid::from_raw(pid).unwrap();
    rustix::process::test_kill_process(pid) == Err(rustix::io::Errno::SRCH) && rustix::process::test_kill_process_group(pid) == Err(rustix::io::Errno::SRCH)
}

/// test_developer_api.APITests.test_allocation_failure_cleanup_and_first_recovery
#[test]
fn test_allocation_failure_cleanup_and_first_recovery() {
    let temp = Temp::new();
    let Some(ws) = setup(&temp) else { return };
    let api = OwnedApi::new(ws.clone());
    for step in ["pipe", "set_blocking", "thread_start"] {
        *guard(&api.run.fail_at) = Some(step);
        assert_eq!(api.start(Limits::default()).unwrap_err(), ApiError::Api("api_allocation_failed"), "{step}");
        *guard(&api.run.fail_at) = None;
        api.stop().unwrap();
        assert!(!api.busy());
        assert!(!lock(&ws).has_api_sessions());
        assert!(lock(&ws).lease_tokens().is_empty());
        assert_eq!(api.ready_descriptors(), (None, None));
        assert_eq!(tmp_entries(&ws), 0);
        let lease = api.start(Limits::default()).unwrap();
        assert_eq!(request(&lease, "/api/test").0, 200);
        api.stop().unwrap();
    }
}

/// test_developer_api.APITests.test_spawn_callback_failure_kills_and_reaps_actual_noisy_process
#[test]
fn test_spawn_callback_failure_kills_and_reaps_actual_noisy_process() {
    let temp = Temp::new();
    let Some(ws) = setup(&temp) else { return };
    let (sandbox, root, python) = {
        let ws = lock(&ws);
        (ws.sandbox_snapshot(), ws.root().to_path_buf(), ws.tools.python.clone())
    };
    for os_error in [true, false] {
        let private = root.join(".earendel-tmp").join(if os_error { "callback-OSError" } else { "callback-RuntimeError" });
        std::fs::create_dir(&private).unwrap();
        let pids = Arc::new(Mutex::new(Vec::new()));
        let seen = pids.clone();
        let policy = sandbox.policy(&private, &Options::default()).unwrap();
        let argv = vec![python.clone(), "-I".into(), "-B".into(), "-c".into(), "import sys,time;sys.stdout.write(\"x\"*1000000);sys.stdout.flush();time.sleep(30)".into()];
        let mut request = Request::new(argv, policy, &private, 40.0);
        request.on_spawn = Some(Box::new(move |pid| {
            seen.lock().unwrap().push(pid);
            std::thread::sleep(Duration::from_millis(150)); // child can fill its stdout before callback failure
            Err(if os_error {
                CallbackError::Os(std::io::Error::other("owned callback failure"))
            } else {
                CallbackError::Other("owned callback failure".into())
            })
        }));
        let started = Instant::now();
        let result = sandbox.execute(request);
        assert!(started.elapsed() < Duration::from_secs(4));
        match (os_error, result) {
            (true, Ok(outcome)) => assert_eq!(outcome.reason, Some("process_unavailable")),
            (false, Err(ExecError::Callback(_))) => {}
            (_, other) => panic!("unexpected {other:?}"),
        }
        let pids = pids.lock().unwrap().clone();
        assert_eq!(pids.len(), 1);
        assert!(gone(pids[0]));
        assert_eq!(policy_files(&root), 0);
        std::fs::remove_dir_all(&private).unwrap();
    }
}

/// A server that is listening (it wrote `READY`) but slow to answer its first request, as a sandboxed
/// Node is on a loaded Mac, still starts: the readiness probe waits within the startup limit, not
/// one second of it (the full parallel test run failed `api_startup_failed` after 1.0 s).
#[test]
fn a_server_slow_to_answer_the_readiness_probe_starts_within_the_startup_limit() {
    let temp = Temp::new();
    let Some(ws) = setup(&temp) else { return };
    // Right after `listening` (emitted on the next tick, so after READY), the event loop is busy 1.5 s.
    lock(&ws)
        .write_file(
            "server.mjs",
            "setTimeout(()=>{const t=Date.now();while(Date.now()-t<1500){}},0);\nexport async function handleRequest(req,res){res.end('ok');}",
        )
        .unwrap();
    let api = OwnedApi::new(ws.clone());
    let started = Instant::now();
    let lease = api.start(Limits::default()).expect("a listening server slow to answer still starts");
    assert!(started.elapsed() < Duration::from_secs_f64(STARTUP_SECONDS), "within the startup limit");
    assert_eq!(request(&lease, "/api/test"), (200, b"ok".to_vec()));
    api.stop().unwrap();
}

/// A host with more than 255 descriptors open passes its listener above the child's limit: the
/// sandboxed Node listened and wrote `READY` but kqueue refused to watch the descriptor, so it
/// was never woken for a connection (the full parallel test run failed `api_startup_failed` or
/// timed out on its second request). The child now has it as 3 and answers every request.
#[test]
fn a_host_with_many_descriptors_open_still_serves() {
    let temp = Temp::new();
    let Some(ws) = setup(&temp) else { return };
    // Hold descriptors until the next ones are numbered above 300, as in a busy host.
    let mut held = Vec::new();
    loop {
        let file = std::fs::File::open("/dev/null").unwrap();
        let fd = file.as_raw_fd();
        held.push(file);
        if fd > 300 {
            break;
        }
    }
    let api = OwnedApi::new(ws.clone());
    let lease = api.start(Limits::default()).expect("starts with its listener numbered above 300");
    assert!(lease.fileno() > 255, "the lease's listener is above the child's limit: {}", lease.fileno());
    assert_eq!(request(&lease, "/api/first").0, 200);
    assert_eq!(request(&lease, "/api/second").0, 200);
    api.stop().unwrap();
    drop(held);
}

/// Review M2 (D10) with the real runner: a sandboxed handler that tries to listen on the leased port at
/// the wildcards and the LAN addresses is refused everywhere (Python's leases let it bind).
#[test]
fn d10_m2_sandboxed_api_cannot_bind_its_port_on_other_addresses() {
    let temp = Temp::new();
    let Some(ws) = setup(&temp) else { return };
    let mut hosts: Vec<String> = vec!["0.0.0.0".into(), "::".into()];
    for address in earendel_sandbox::ports::local_addresses().unwrap() {
        if let earendel_sandbox::ports::LocalAddress::V4(ip) = address {
            if !ip.is_loopback() {
                hosts.push(ip.to_string());
            }
        }
    }
    let code = format!(
        "import net from 'node:net';\nexport async function handleRequest(req,res){{\n  const port=req.socket.localPort, result={{}};\n  for (const host of {}) {{\n    result[host]=await new Promise(resolve=>{{const s=net.createServer();s.once('error',e=>resolve(e.code));s.listen({{host,port,exclusive:true}},()=>{{s.close();resolve('BOUND')}});}});\n  }}\n  res.end(JSON.stringify(result));\n}}",
        serde_json::to_string(&hosts).unwrap()
    );
    lock(&ws).write_file("server.mjs", &code).unwrap();
    let api = OwnedApi::new(ws.clone());
    let lease = api.start(Limits::default()).unwrap();
    let (status, body) = request(&lease, "/api/bind");
    api.stop().unwrap();
    assert_eq!(status, 200);
    let result: Value = serde_json::from_slice(&body).unwrap();
    for host in &hosts {
        let outcome = result[host].as_str().unwrap_or("");
        assert_ne!(outcome, "BOUND", "{host}: {result}");
        assert!(["EADDRINUSE", "EACCES", "EPERM", "EADDRNOTAVAIL"].contains(&outcome), "{host}: {result}");
    }
}
