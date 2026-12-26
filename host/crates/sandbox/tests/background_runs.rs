//! A job's background command, for real in the workspace sandbox: a `command_runner` twin runs a
//! shell line on its own thread while the workspace stays usable, its output arrives in parts,
//! one shell command may run beside it and reach its leased ports, other runs are refused until
//! it ends, and its cancel event stops it.

use earendel_sandbox::exec::{Event, Live};
use earendel_sandbox::runs::Input;
use earendel_sandbox::workspace::{HostConfig, Workspace};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project() -> (Temp, Workspace) {
    // Not the clock alone: tests starting in the same microsecond shared one folder (recipe_runs.rs).
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let id = format!("{:x}-{}-{next}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(), std::process::id());
    let root = std::env::temp_dir().join(format!("earendel-background-{id}"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("main.py"), "print('ok')\n").unwrap();
    let root = root.canonicalize().unwrap();
    let python = ["/opt/homebrew/bin/python3", "/usr/bin/python3"].iter().find(|p| Path::new(p).exists()).expect("python3").to_string();
    let workspace = Workspace::new(&root, &HostConfig { python, support_dir: None }).expect("workspace");
    (Temp(root), workspace)
}

fn wait_for(live: &Arc<Mutex<Live>>, text: &str, limit: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        if live.lock().unwrap().since(0).0.contains(text) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Run the crash and the restart in separate test processes. Neither shares a
/// ledger with the app or sets the process-global ledger of other tests.
#[test]
fn recover_open_services_after_host_crash() {
    use earendel_sandbox::{live, terminal::Terminal};
    use std::{fs, net::TcpListener, os::unix::process::ExitStatusExt, process::{Child, Command}};
    const MODE: &str = "EARENDEL_TEST_PRIVATE_SERVICE_HOST";
    if let Some(mode) = std::env::var_os(MODE) {
        let root = std::env::current_dir().unwrap();
        assert!(root.file_name().unwrap().to_string_lossy().starts_with("earendel-background-"));
        live::set_ledger(root.join("private-ledger"));
        if mode == "restart" {
            let swept = live::sweep_orphans_now();
            assert_eq!(swept.orphans, 2, "two distinct service records");
            assert_eq!(swept.roots, [root.join("project").to_string_lossy().into_owned()]);
            assert_eq!(live::sweep_orphans_now().orphans, 0);
            return;
        }
        assert_eq!(mode, "host");
        let config = HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
        let ws = Workspace::new_at(&root.join("project"), &config, Terminal::Open).unwrap();
        let mut threads = Vec::new();
        for name in ["first", "second"] {
            let mut runner = ws.command_runner(Default::default());
            threads.push(std::thread::spawn(move || {
                let line = format!("exec python3 -I -S serve.py {name}");
                runner.run_shell(Some(&line), None, 45.0, &Input::None).unwrap()
            }));
        }
        for thread in threads {
            let report = thread.join().unwrap();
            assert!(report.ok, "{report:?}");
        }
        return;
    }

    let (temp, mut other) = project();
    let dir = temp.0.join("project");
    fs::create_dir(&dir).unwrap();
    // Both real listeners must still own their ports when the host dies.
    // The test alone can release their pending writes. A panic or timeout
    // independently ends each listener even on the pre-fix implementation.
    let service = r#"import os, socket, sys, time
name = sys.argv[1]
with socket.socket() as sock:
    sock.bind(("127.0.0.1", 0))
    sock.listen()
    with open(name + ".tmp", "w") as f:
        f.write(str(sock.getsockname()[1]))
    os.replace(name + ".tmp", name + ".port")
    deadline = time.monotonic() + 30
    while os.path.exists("serve.py") and time.monotonic() < deadline:
        if os.path.exists("abort"):
            break
        if os.path.exists("release"):
            with open(name + ".done", "x") as f:
                f.write("completed")
            break
        time.sleep(0.01)
"#;
    fs::write(dir.join("serve.py"), service).unwrap();
    other.set_terminal(Terminal::Open);
    other.write_file("serve.py", service).unwrap();
    let mut runner = other.command_runner(Default::default());
    let child = |mode: &str| {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "recover_open_services_after_host_crash", "--nocapture"])
            .current_dir(&temp.0).env(MODE, mode).spawn().unwrap()
    };
    struct Guard<'a> {
        host: Child,
        root: &'a Path,
        stop: Event,
    }
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            self.stop.set();
            let _ = fs::write(self.root.join("project/abort"), b"stop");
            let _ = self.host.kill();
            let _ = self.host.wait();
        }
    }
    let mut guard = Guard { host: child("host"), root: &temp.0, stop: Event::new() };
    let stop = guard.stop.clone();
    let control = std::thread::spawn(move || {
        runner.run_shell(Some("exec python3 -I -S serve.py control"), Some(&stop), 45.0, &Input::None).unwrap()
    });
    let port = |path: PathBuf| {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !path.exists() {
            assert!(Instant::now() < deadline, "listener never opened: {path:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        fs::read_to_string(path).unwrap().parse::<u16>().unwrap()
    };
    let ports = [port(dir.join("first.port")), port(dir.join("second.port"))];
    let survivor = port(temp.0.join("control.port"));
    let occupied = |port: u16| TcpListener::bind(("127.0.0.1", port)).is_err_and(|e| e.kind() == std::io::ErrorKind::AddrInUse);
    assert!(ports.into_iter().all(occupied) && occupied(survivor));
    fs::write(dir.join("pending.txt"), "operator edit").unwrap();
    guard.host.kill().unwrap();
    assert_eq!(guard.host.wait().unwrap().signal(), Some(libc::SIGKILL));
    assert!(ports.into_iter().all(occupied), "test must start with two orphans");
    let start = Instant::now();
    assert!(child("restart").wait().unwrap().success());
    let recovered = start.elapsed();
    assert!(occupied(survivor), "a different host's service must survive");
    for port in ports {
        while occupied(port) && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        TcpListener::bind(("127.0.0.1", port)).expect("orphaned service still listening");
    }
    for root in [&dir, &temp.0] {
        fs::write(root.join("release"), b"go").unwrap();
    }
    assert!(control.join().unwrap().ok);
    assert!(temp.0.join("control.done").exists());
    assert!(!dir.join("first.done").exists() && !dir.join("second.done").exists());
    assert_eq!(fs::read_to_string(dir.join("pending.txt")).unwrap(), "operator edit");
    assert_eq!(fs::read_dir(temp.0.join("private-ledger")).unwrap().count(), 0);
    eprintln!("Restart and recovery: {recovered:?}, two ports released, control service and pending edit preserved");
}

#[test]
fn a_background_run_streams_output_blocks_a_second_run_and_stops_on_cancel() {
    let (_temp, mut workspace) = project();
    let live = Arc::new(Mutex::new(Live::default()));
    let cancel = Event::new();
    let mut runner = workspace.command_runner(live.clone());
    let stop = cancel.clone();
    let thread = std::thread::spawn(move || runner.run_shell(Some("echo started; sleep 30; echo never"), Some(&stop), 60.0, &Input::None).unwrap());

    assert!(wait_for(&live, "started", Duration::from_secs(20)), "no output while running: {:?}", live.lock().unwrap().since(0));
    let (first, next, missed) = live.lock().unwrap().since(0);
    assert_eq!((first.as_str(), missed), ("started\n", 0));
    assert_eq!(live.lock().unwrap().since(next).0, "", "only what is new");

    // The workspace stays usable for files and one shell command beside it, and refuses a check
    // while this one lasts.
    assert_eq!(workspace.read_file("main.py").unwrap(), "print('ok')\n");
    let beside = workspace.run_shell(Some("echo second"), None, 10.0, &Input::None).unwrap();
    assert!(beside.ok && beside.stdout == "second\n", "{beside:?}");
    let check = workspace.run("python_check", "main.py", None, 10.0).unwrap();
    assert_eq!(check.reason.as_deref(), Some("workspace_busy"), "{check:?}");
    assert!(wait_for(&live, "started", Duration::from_secs(1)), "the background run survived the command beside it");

    let asked = Instant::now();
    cancel.set();
    let report = thread.join().unwrap();
    assert!(report.cancelled && !report.ok, "{report:?}");
    assert!(asked.elapsed() < Duration::from_secs(10), "stopped in {:?}", asked.elapsed());
    assert!(!live.lock().unwrap().since(0).0.contains("never"));

    let after = workspace.run_shell(Some("echo again"), None, 10.0, &Input::None).unwrap();
    assert!(after.ok && after.stdout == "again\n", "{after:?}");
}

/// Stop a live parent and child in the job's open terminal. The child can write only
/// after the caller releases it, so even a slow startup cannot race the assertion.
#[test]
fn harness_stop_reaps_child_prevents_late_write_and_reuses_runner() {
    use rustix::process::{test_kill_process, Pid};
    let (temp, mut workspace) = project();
    workspace.set_terminal(earendel_sandbox::terminal::Terminal::Open);
    workspace.write_file("worker.py", r#"import os, sys, time
if os.fork():
    _, status = os.wait()
    sys.exit(0 if status == 0 else 1)
print(os.getppid(), os.getpid(), "armed", flush=True)
deadline = time.monotonic() + 30
while not os.path.exists("release"):
    if time.monotonic() >= deadline:
        sys.exit(2)
    time.sleep(0.02)
with open(sys.argv[1], "x") as f:
    f.write("completed")
"#).unwrap();
    let live = Arc::new(Mutex::new(Live::default()));
    let mut runner = workspace.command_runner(live.clone());
    let stop = Event::new();
    let signal = stop.clone();
    let running = std::thread::spawn(move || {
        let report = runner.run_shell(Some("exec python3 -I -S worker.py late.txt"), Some(&signal), 40.0, &Input::None);
        (runner, report)
    });

    // Poll the same output stream the host uses. Check both PIDs before sending Stop.
    let ready = wait_for(&live, "armed", Duration::from_secs(15));
    let output = live.lock().unwrap().since(0).0;
    let pids: Vec<Pid> = output.split_whitespace().filter_map(|s| s.parse().ok()).filter_map(Pid::from_raw).collect();
    let both_live = ready && pids.len() == 2 && pids[0] != pids[1] && pids.iter().all(|&pid| test_kill_process(pid).is_ok());
    let group = live.lock().unwrap().process_group();
    let asked = Instant::now();
    stop.set();
    let (mut runner, report) = running.join().unwrap();
    let elapsed = asked.elapsed();
    // If the child survived cancellation, it now has permission to leave evidence.
    std::fs::write(temp.0.join("release"), b"go").unwrap();
    let report = report.unwrap();
    assert!(both_live, "expected two live PIDs before Stop: {output:?}, {report:?}");
    assert_eq!(group, Some(pids[0].as_raw_nonzero().get()));
    assert_eq!(live.lock().unwrap().process_group(), None);
    assert!(report.cancelled && !report.ok && !report.timed_out, "{report:?}");
    assert!(elapsed < Duration::from_secs(10), "Stop took {elapsed:?}");
    let gone = || pids.iter().all(|&pid| test_kill_process(pid) == Err(rustix::io::Errno::SRCH));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !gone() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(gone(), "processes still present after Stop: {pids:?}");
    assert!(!workspace.running());
    assert_eq!(workspace.state().background_ports(), None);
    assert!(!temp.0.join("late.txt").try_exists().unwrap());

    // Positive control: the same runner, child and release marker must now produce a file.
    let again = runner.run_shell(Some("exec python3 -I -S worker.py next.txt"), Some(&Event::new()), 10.0, &Input::None).unwrap();
    assert!(again.ok && !again.cancelled, "{again:?}");
    assert_eq!(std::fs::read(temp.0.join("next.txt")).unwrap(), b"completed");
    assert!(!temp.0.join("late.txt").try_exists().unwrap());
    assert!(!workspace.running());
    eprintln!("Stop returned in {elapsed:?}, both PIDs gone, no late write, same runner passed the control");
}

#[test]
fn live_output_keeps_a_tail_and_counts_what_it_dropped() {
    let mut live = Live::default();
    live.push(b"abc");
    assert_eq!(live.tail_bytes(8), (b"abc".to_vec(), 3));
    assert_eq!(live.since(1), ("bc".to_string(), 3, 0));
    live.push(&vec![b'x'; Live::KEEP]);
    let (text, next, missed) = live.since(0);
    assert_eq!((text.len(), next, missed), (Live::KEEP, Live::KEEP + 3, 3));
    assert_eq!(live.since(next + 10), (String::new(), next, 0));
    live.push(b"yz");
    assert_eq!(live.tail_bytes(3), (b"xyz".to_vec(), next + 2));
    assert_eq!(live.tail_bytes(0), (vec![], next + 2));
}

#[test]
fn open_background_input_is_opt_in_atomic_and_ends_on_eof() {
    use std::io::ErrorKind;
    let (_temp, mut workspace) = project();
    workspace.set_terminal(earendel_sandbox::terminal::Terminal::Open);
    let live = Arc::new(Mutex::new(Live::default()));
    let mut runner = workspace.command_runner(live.clone());
    live.lock().unwrap().enable_input();
    let thread = std::thread::spawn(move || {
        let report = runner.run_shell(Some("echo ready; cat; echo eof"), None, 10.0, &Input::None).unwrap();
        (runner, report)
    });
    assert!(wait_for(&live, "ready", Duration::from_secs(5)));
    let boundary = "é".repeat(240);
    {
        let mut io = live.lock().unwrap();
        for invalid in ["two\nlines", "a\rb", "a\tb", "\0", "\u{7f}", "\u{85}", "\u{2028}", "\u{2029}", &format!("{boundary}!")] {
            assert_eq!(io.submit_line(invalid).unwrap_err().kind(), ErrorKind::InvalidInput);
        }
        io.submit_line("first $HOME").unwrap();
    }
    assert!(wait_for(&live, "first $HOME\n", Duration::from_secs(3)));
    {
        let mut io = live.lock().unwrap();
        io.submit_line(&boundary).unwrap();
        assert!(io.close_input());
        assert!(!io.close_input());
        assert!(io.submit_line("late").is_err());
    }
    let (mut runner, report) = thread.join().unwrap();
    assert!(report.ok, "{report:?}");
    assert_eq!(report.stdout, format!("ready\nfirst $HOME\n{boundary}\neof\n"));

    // The opt-in applies to one run. A conventional byte input wins even if requested together.
    let absent = runner.run_shell(Some("cat; echo eof"), None, 5.0, &Input::None).unwrap();
    assert!(absent.ok && absent.stdout == "eof\n", "{absent:?}");
    live.lock().unwrap().enable_input();
    let bytes = runner.run_shell(Some("cat"), None, 5.0, &Input::Bytes(b"unchanged".to_vec())).unwrap();
    assert!(bytes.ok && bytes.stdout == "unchanged", "{bytes:?}");
    live.lock().unwrap().enable_input();
    assert!(runner.run_shell(Some("echo end"), None, 5.0, &Input::None).unwrap().ok);
    let mut io = live.lock().unwrap();
    assert!(!io.close_input(), "exit releases the writer without requiring an explicit close");
    assert!(io.submit_line("late").is_err());
}

#[test]
fn open_background_input_survives_backpressure_and_a_closed_reader() {
    use std::io::ErrorKind;
    let (_temp, mut workspace) = project();
    workspace.set_terminal(earendel_sandbox::terminal::Terminal::Open);
    let live = Arc::new(Mutex::new(Live::default()));
    let mut runner = workspace.command_runner(live.clone());
    live.lock().unwrap().enable_input();
    let stop = Event::new();
    let child_stop = stop.clone();
    let thread = std::thread::spawn(move || {
        let line = r#"exec python3 -I -S -c 'import os,time
print("waiting", flush=True)
while not os.path.exists("close.txt"): time.sleep(.01)
os.close(0)
print("closed", flush=True)
time.sleep(10)'"#;
        runner.run_shell(Some(line), Some(&child_stop), 15.0, &Input::None).unwrap()
    });
    assert!(wait_for(&live, "waiting", Duration::from_secs(6)));
    let row = "x".repeat(480);
    let first_error = (0..4096).find_map(|_| live.lock().unwrap().submit_line(&row).err()).unwrap();
    assert_eq!(first_error.kind(), ErrorKind::WouldBlock);
    workspace.write_file("close.txt", "close").unwrap();
    assert!(wait_for(&live, "closed", Duration::from_secs(3)));
    let error = live.lock().unwrap().submit_line("discard").unwrap_err();
    stop.set();
    assert!(thread.join().unwrap().cancelled);
    assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    assert!(!live.lock().unwrap().close_input());
}

#[test]
fn a_server_in_the_background_is_reachable_from_a_command_beside_it() {
    let (_temp, mut workspace) = project();
    std::fs::write(
        workspace.root().join("serve.py"),
        "import http.server, os\nport = int(os.environ['EARENDEL_TEST_PORTS'].split(',')[0])\n\
         class H(http.server.BaseHTTPRequestHandler):\n    def do_GET(self):\n        self.send_response(200); self.end_headers(); self.wfile.write(b'pong')\n\
         server = http.server.HTTPServer(('127.0.0.1', port), H)\nprint('listening', port, flush=True)\nserver.serve_forever()\n",
    )
    .unwrap();
    let live = Arc::new(Mutex::new(Live::default()));
    let cancel = Event::new();
    let mut runner = workspace.command_runner(live.clone());
    let stop = cancel.clone();
    let thread = std::thread::spawn(move || runner.run_shell(Some("python3 serve.py"), Some(&stop), 60.0, &Input::None).unwrap());
    assert!(wait_for(&live, "listening", Duration::from_secs(20)), "server did not start: {:?}", live.lock().unwrap().since(0));
    let ports = workspace.state().background_ports().expect("the background run's ports");
    assert_eq!(ports.len(), 3, "{ports:?}");

    // A command beside it reaches the server on its leased port, twice: its own end must not
    // sweep the server.
    let fetch = format!("python3 -c \"import urllib.request; print(urllib.request.urlopen('http://127.0.0.1:{}/').read().decode())\"", ports[0]);
    for _ in 0..2 {
        let beside = workspace.run_shell(Some(&fetch), None, 20.0, &Input::None).unwrap();
        assert!(beside.ok && beside.stdout == "pong\n", "{beside:?}");
    }
    // Only one command beside it, and no check: those still wait for it.
    assert_eq!(workspace.run("python_check", "serve.py", None, 10.0).unwrap().reason.as_deref(), Some("workspace_busy"));
    let mut second = workspace.command_runner(Arc::new(Mutex::new(Live::default())));
    assert_eq!(second.run_shell(Some("echo two"), None, 10.0, &Input::None).unwrap().reason.as_deref(), Some("workspace_busy"));

    cancel.set();
    let report = thread.join().unwrap();
    assert!(report.cancelled, "{report:?}");
    assert_eq!(workspace.state().background_ports(), None);
    let after = workspace.run_shell(Some(&fetch), None, 20.0, &Input::None).unwrap();
    assert!(!after.ok, "the port is no longer reachable once the server's run ended: {after:?}");
    assert!(workspace.run_shell(Some("echo again"), None, 10.0, &Input::None).unwrap().ok);
}

#[test]
fn the_command_beside_stops_before_the_background_run_gives_its_ports_back() {
    let (_temp, mut workspace) = project();
    let live = Arc::new(Mutex::new(Live::default()));
    let cancel = Event::new();
    let mut runner = workspace.command_runner(live.clone());
    let stop = cancel.clone();
    let background = std::thread::spawn(move || runner.run_shell(Some("echo up; sleep 30"), Some(&stop), 60.0, &Input::None).unwrap());
    assert!(wait_for(&live, "up", Duration::from_secs(20)));
    let ender = cancel.clone();
    let later = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        ender.set();
    });
    // Its grant to the background run's ports must not outlive their lease.
    let asked = Instant::now();
    let beside = workspace.run_shell(Some("sleep 20; echo late"), None, 30.0, &Input::None).unwrap();
    // Its own caller did not cancel it: a failure with the reason, not a cancel.
    assert!(!beside.ok && !beside.stdout.contains("late") && beside.reason.as_deref() == Some("background_ended"), "{beside:?}");
    assert!(asked.elapsed() < Duration::from_secs(12), "stopped in {:?}", asked.elapsed());
    later.join().unwrap();
    assert!(background.join().unwrap().cancelled);
    assert!(workspace.run_shell(Some("echo free"), None, 10.0, &Input::None).unwrap().ok);
}

/// Live 2026-11-03 (somma-web): the background shell line ended while `sleep 3` ran beside it, the
/// stop it gives that command came back as `cancelled` and the job ended as if Stop was pressed.
/// That stop is the command's failure, with its reason; only the caller's own cancel is a cancel.
#[test]
fn a_command_stopped_because_the_background_run_ended_is_not_a_cancel() {
    let (_temp, mut workspace) = project();
    let live = Arc::new(Mutex::new(Live::default()));
    let mut runner = workspace.command_runner(live.clone());
    let job_cancel = Event::new();
    let background_cancel = job_cancel.clone();
    let background = std::thread::spawn(move || runner.run_shell(Some("echo up; sleep 2"), Some(&background_cancel), 60.0, &Input::None).unwrap());
    assert!(wait_for(&live, "up", Duration::from_secs(20)));
    let beside = workspace.run_shell(Some("sleep 20; echo late"), Some(&job_cancel), 30.0, &Input::None).unwrap();
    assert!(!beside.cancelled && !beside.ok && !beside.stdout.contains("late"), "{beside:?}");
    assert_eq!(beside.reason.as_deref(), Some("background_ended"), "{beside:?}");
    assert!(!job_cancel.is_set());
    let ended = background.join().unwrap();
    assert!(ended.ok && !ended.cancelled, "{ended:?}");
}

#[test]
fn the_jobs_own_cancel_still_cancels_the_command_beside() {
    let (_temp, mut workspace) = project();
    let live = Arc::new(Mutex::new(Live::default()));
    let mut runner = workspace.command_runner(live.clone());
    let job_cancel = Event::new();
    let background_cancel = job_cancel.clone();
    let background = std::thread::spawn(move || runner.run_shell(Some("echo up; sleep 30"), Some(&background_cancel), 60.0, &Input::None).unwrap());
    assert!(wait_for(&live, "up", Duration::from_secs(20)));
    let stop = job_cancel.clone();
    let later = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        stop.set();
    });
    let beside = workspace.run_shell(Some("sleep 20; echo late"), Some(&job_cancel), 30.0, &Input::None).unwrap();
    assert!(beside.cancelled, "{beside:?}");
    later.join().unwrap();
    assert!(background.join().unwrap().cancelled);
}

/// Audit 2026-11-29: while a background command ran (a server, a watcher, a long build), every
/// write_file, delete_file and rollback was refused with workspace_busy, so the model had to stop
/// its server to change a file. Writes now go through while it runs, the program sees the new file
/// as any program would, and its end does not count the host's own writes as its changes: at the
/// strict level that read as `sources_changed`. A check still waits its turn.
#[test]
fn files_change_while_a_background_command_runs_and_it_sees_them() {
    for level in [earendel_sandbox::terminal::Terminal::Strict, earendel_sandbox::terminal::Terminal::Protected] {
        let (_temp, mut workspace) = project();
        workspace.set_terminal(level);
        workspace.write_file("notes.txt", "old\n").unwrap();
        let live = Arc::new(Mutex::new(Live::default()));
        let mut runner = workspace.command_runner(live.clone());
        let thread = std::thread::spawn(move || {
            runner.run_shell(Some("echo started; while [ ! -f ready.txt ]; do sleep 0.1; done; cat main.py; cat ready.txt"), None, 60.0, &Input::None).unwrap()
        });
        assert!(wait_for(&live, "started", Duration::from_secs(20)), "{level:?}");
        workspace.write_file("main.py", "print('changed')\n").unwrap();
        workspace.write_file("notes.txt", "new\n").unwrap();
        workspace.rollback_file("notes.txt").unwrap();
        workspace.delete_file("notes.txt").unwrap();
        workspace.rollback_file("notes.txt").unwrap();
        assert_eq!(workspace.read_file("notes.txt").unwrap(), "old\n", "{level:?}");
        let check = workspace.run("python_check", "main.py", None, 10.0).unwrap();
        assert_eq!(check.reason.as_deref(), Some("workspace_busy"), "a check waits its turn: {check:?}");
        workspace.write_file("ready.txt", "go\n").unwrap();
        let report = thread.join().unwrap();
        assert!(report.ok, "{level:?}: the host's writes are not the command's: {report:?}");
        assert_eq!(report.reason, None, "{level:?}: {report:?}");
        assert_eq!(report.stdout, "started\nprint('changed')\ngo\n", "{level:?}: {report:?}");
        // Afterwards the workspace is free again, and its history still undoes the writes.
        workspace.rollback_file("main.py").unwrap();
        assert_eq!(workspace.read_file("main.py").unwrap(), "print('ok')\n", "{level:?}");
    }
}

/// Audit 2026-11-29 (review): signals and process facts are allowed within a run's own sandbox in
/// the protected terminal. The command beside a background command is another run, so it cannot
/// stop the background one's processes.
#[test]
fn the_command_beside_cannot_signal_the_background_commands_processes() {
    let (_temp, mut workspace) = project();
    workspace.set_terminal(earendel_sandbox::terminal::Terminal::Protected);
    let live = Arc::new(Mutex::new(Live::default()));
    let cancel = Event::new();
    let mut runner = workspace.command_runner(live.clone());
    let stop = cancel.clone();
    let thread = std::thread::spawn(move || runner.run_shell(Some("sleep 30 & echo $! > build/bg.pid; echo started; wait"), Some(&stop), 60.0, &Input::None).unwrap());
    assert!(wait_for(&live, "started", Duration::from_secs(60)), "{:?}", live.lock().unwrap().since(0));
    let beside = workspace.run_shell(Some("kill $(cat build/bg.pid) 2>&1 | grep -c 'not permitted'; kill -0 $(cat build/bg.pid) 2>&1 | grep -c 'not permitted'"), None, 20.0, &Input::None).unwrap();
    assert_eq!(beside.stdout, "1\n1\n", "{beside:?}");
    assert!(wait_for(&live, "started", Duration::from_secs(1)));
    assert!(thread.is_finished() == false, "the background command still runs");
    cancel.set();
    let report = thread.join().unwrap();
    assert!(report.cancelled, "it ran until it was stopped: {report:?}");
}
