//! The Python tests that exercise `_execute`, `_sweep` and `_probe`, re-implemented against the
//! Rust port with the real `/usr/bin/sandbox-exec` (each test names its Python original).
//!
//! Helper processes the tests start themselves (the "person's" Python, sandboxed sleepers) go
//! through `ffi::spawn` as well: a `std::process::Command` child could inherit, for a moment, the
//! output pipe of a run another test thread is draining.
use std::collections::BTreeSet;
use std::ffi::CString;
use std::os::fd::{AsFd, AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use earendel_sandbox::exec::{
    uuid4_hex, CallbackError, Event, ExecError, Outcome, Request, Sandbox, Sweep, MAX_OUTPUT_BYTES,
};
use earendel_sandbox::fsops::Root;
use earendel_sandbox::policy::{self, Host, Options, Tools, Writes};
use earendel_sandbox::{ffi, probe, sweep};
use rustix::process::{Pid, Signal, WaitOptions};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

fn resolved(path: &str) -> Option<String> {
    std::fs::canonicalize(path)
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn tools() -> Tools {
    Tools {
        python: resolved("/opt/homebrew/bin/python3")
            .or_else(|| resolved("/usr/bin/python3"))
            .expect("python3"),
        node: resolved("/opt/homebrew/bin/node"),
        ffmpeg: resolved("/opt/homebrew/bin/ffmpeg"),
        ffprobe: resolved("/opt/homebrew/bin/ffprobe"),
        sandbox_exec: Some(SANDBOX_EXEC.into()),
        ..Tools::default()
    }
}

struct Project {
    temp: PathBuf,
    sandbox: Sandbox,
}

impl Project {
    fn new() -> Project {
        let temp =
            std::env::temp_dir().join(format!("earendel-real-workspace-{}", &uuid4_hex()[..12]));
        std::fs::create_dir(&temp).unwrap();
        let temp = temp.canonicalize().unwrap();
        let root = Root::create(&temp.join("project")).unwrap();
        for directory in [".earendel", ".earendel/history", ".earendel-tmp", "build"] {
            root.mkdir(directory).unwrap();
        }
        let host = Host {
            root: root.path().to_string_lossy().into_owned(),
            tools: tools(),
            lease_ports: vec![],
        };
        Project {
            temp,
            sandbox: Sandbox {
                root,
                host,
                sdk: None,
                arm64: cfg!(target_arch = "aarch64"),
            },
        }
    }

    fn root(&self) -> &Path {
        self.sandbox.root.path()
    }

    fn python(&self) -> String {
        self.sandbox.host.tools.python.clone()
    }

    /// A fresh `.earendel-tmp/<uuid>` private directory.
    fn private(&self) -> PathBuf {
        let private = self.root().join(".earendel-tmp").join(uuid4_hex());
        std::fs::create_dir(&private).unwrap();
        private
    }

    fn python_argv(&self, code: &str) -> Vec<String> {
        vec![
            self.python(),
            "-I".into(),
            "-B".into(),
            "-c".into(),
            code.into(),
        ]
    }

    fn request(&self, code: &str, options: &Options, timeout: f64) -> Request<'static> {
        let private = self.private();
        let policy = self.sandbox.policy(&private, options).unwrap();
        Request::new(self.python_argv(code), policy, private, timeout)
    }

    fn run(&self, code: &str, options: &Options, timeout: f64) -> Outcome {
        self.sandbox
            .execute(self.request(code, options, timeout))
            .unwrap()
    }

    fn policies_left(&self) -> Vec<String> {
        std::fs::read_dir(self.root().join(".earendel"))
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("policy-"))
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp);
    }
}

fn children() -> Options {
    Options {
        children: true,
        ..Options::default()
    }
}

/// A host helper started like `subprocess.Popen(argv, cwd=..., start_new_session=...)`, output
/// to /dev/null, nothing else inherited.
struct Helper(Pid);

impl Helper {
    fn start(argv: &[&str], cwd: &Path, new_session: bool) -> Helper {
        let args: Vec<CString> = argv.iter().map(|a| CString::new(*a).unwrap()).collect();
        let envp = [CString::new("PATH=/usr/bin:/bin").unwrap()];
        let null = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/null")
            .unwrap();
        let null: OwnedFd = null.into();
        let cwd = CString::new(cwd.to_str().unwrap()).unwrap();
        let pid = ffi::spawn(&ffi::Spawn {
            path: &args[0],
            argv: &args,
            envp: &envp,
            cwd: Some(&cwd),
            stdin: ffi::Stdin::DevNull,
            stdout: null.as_fd(),
            stderr: null.as_fd(),
            inherit: &[],
            new_session,
            limits: None,
        })
        .unwrap();
        Helper(Pid::from_raw(pid).unwrap())
    }

    fn pid(&self) -> i32 {
        self.0.as_raw_nonzero().get()
    }

    /// `Popen.poll() is None`
    fn running(&self) -> bool {
        matches!(
            rustix::process::waitpid(Some(self.0), WaitOptions::NOHANG),
            Ok(None)
        )
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = rustix::process::kill_process(self.0, Signal::KILL);
        let _ = rustix::process::waitpid(Some(self.0), WaitOptions::empty());
    }
}

fn alive(pid: i32) -> bool {
    rustix::process::test_kill_process(Pid::from_raw(pid).unwrap()).is_ok()
}

fn group_alive(pid: i32) -> bool {
    rustix::process::test_kill_process_group(Pid::from_raw(pid).unwrap()).is_ok()
}

/// Processes whose command line contains `marker` (`pgrep -f`).
fn survivors(marker: &str) -> Vec<String> {
    let listing = sweep::capture(
        &["/bin/ps", "-axo", "pid,command"],
        None,
        Duration::from_secs(10),
    )
    .unwrap();
    String::from_utf8_lossy(&listing)
        .lines()
        .filter(|l| l.contains(marker) && !l.contains("/bin/ps"))
        .map(str::to_owned)
        .collect()
}

// --- test_developer_workspace.HostExecution -------------------------------------------------

/// test_admission_real_denied_read_write_network_and_private_environment (the `_probe` part) and
/// the CHILD_PROFILES variant.
#[test]
fn probe_denies_read_write_network_and_fork_unless_children() {
    let project = Project::new();
    let private = project.private();
    assert!(probe::probe(&project.sandbox, &private, false, false, false, false, &[]).unwrap());
    assert!(probe::probe(&project.sandbox, &private, false, false, false, true, &[]).unwrap());
    assert!(probe::probe(&project.sandbox, &private, false, false, true, false, &[]).unwrap());
    assert!(project.policies_left().is_empty());
}

/// test_output_is_bounded_and_source_modification_fails (the output part).
#[test]
fn output_is_bounded() {
    let project = Project::new();
    let result = project.run(
        "import sys\nprint(\"x\"*200000,flush=True)\nsys.stdout.buffer.write(b\"\\xff\"*100000)",
        &Options::default(),
        60.0,
    );
    assert!(result.ok, "{result:?}");
    assert!(result.stdout.len() <= MAX_OUTPUT_BYTES);
    assert!(result.stdout.contains("bytes omitted"));
}

/// test_large_output_preserves_first_error_and_final_diagnostic_with_byte_count
#[test]
fn large_output_preserves_first_error_and_final_diagnostic_with_byte_count() {
    let project = Project::new();
    let (start, end) = ("EAR_FIRST_UNRESOLVED_IMPORT", "EAR_FINAL_DIAGNOSTIC");
    let payload = format!("{start}\n{}\n{end}", "x".repeat(100000));
    let code = format!(
        "import sys\npayload='{start}\\n'+\"x\"*100000+'\\n{end}'\nsys.stdout.write(payload);sys.stdout.flush()\nsys.stderr.write(payload);sys.stderr.flush()"
    );
    let result = project.run(&code, &Options::default(), 60.0);
    assert!(result.ok, "{result:?}");
    for (channel, text) in [("stdout", &result.stdout), ("stderr", &result.stderr)] {
        assert!(text.contains(start) && text.contains(end), "{channel}");
        assert!(text.len() <= MAX_OUTPUT_BYTES);
        let at = text.find("\n[... ").expect("marker");
        let close = at + text[at..].find(" bytes omitted ...]\n").unwrap();
        let omitted: usize = text[at + 6..close].parse().unwrap();
        assert!(omitted > 0);
        let retained = text.len() - (close + " bytes omitted ...]\n".len() - at);
        assert_eq!(payload.len(), retained + omitted, "{channel}");
    }
}

/// test_timeout_cancel_and_following_success_clean_process_group
#[test]
fn timeout_cancel_and_following_success_clean_process_group() {
    let project = Project::new();
    let event = Event::new();
    let mut request = project.request("import time\ntime.sleep(60)", &Options::default(), 15.0);
    request.cancel = vec![event.clone()];
    let pid = Arc::new(Mutex::new(0));
    let seen = pid.clone();
    request.on_spawn = Some(Box::new(move |p| {
        *seen.lock().unwrap() = p;
        Ok(())
    }));
    let setter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        event.set();
    });
    let started = Instant::now();
    let result = project.sandbox.execute(request).unwrap();
    setter.join().unwrap();
    assert!(
        result.cancelled && !result.ok && !result.timed_out,
        "{result:?}"
    );
    assert_eq!(result.exit_code, Some(-9));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!group_alive(*pid.lock().unwrap()));
    let result = project.run("import time\ntime.sleep(60)", &Options::default(), 0.3);
    assert!(
        result.timed_out && !result.cancelled && !result.ok,
        "{result:?}"
    );
    assert_eq!(result.exit_code, Some(-9));
    let result = project.run("assert 2+2==4", &Options::default(), 30.0);
    assert!(result.ok, "{result:?}");
    assert_eq!(result.exit_code, Some(0));
    assert!(project.policies_left().is_empty());
    // An event already set: no policy written, nothing started.
    let set = Event::new();
    set.set();
    let mut request = project.request("print(1)", &Options::default(), 5.0);
    request.cancel = vec![set];
    assert_eq!(
        project.sandbox.execute(request).unwrap(),
        Outcome {
            cancelled: true,
            ..Outcome::default()
        }
    );
}

/// test_task_cancellation_cleans_private_state (asyncio task cancellation = `abort`).
#[test]
fn task_cancellation_cleans_private_state() {
    let project = Project::new();
    let abort = Event::new();
    let mut request = project.request("import time\ntime.sleep(60)", &Options::default(), 120.0);
    request.abort = Some(abort.clone());
    let pid = Arc::new(Mutex::new(0));
    let seen = pid.clone();
    request.on_spawn = Some(Box::new(move |p| {
        *seen.lock().unwrap() = p;
        Ok(())
    }));
    let setter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        abort.set();
    });
    assert!(matches!(
        project.sandbox.execute(request),
        Err(ExecError::Aborted)
    ));
    setter.join().unwrap();
    assert!(!group_alive(*pid.lock().unwrap()));
    assert!(project.policies_left().is_empty());
    assert!(project.run("assert True", &Options::default(), 30.0).ok);
}

/// test_session_escape_does_not_survive_the_run
#[test]
fn session_escape_does_not_survive_the_run() {
    let project = Project::new();
    let marker = format!(
        "earendel-escape-{}",
        project.temp.file_name().unwrap().to_string_lossy()
    );
    let code = format!(
        "import subprocess,sys\nsubprocess.Popen([sys.executable,\"-I\",\"-B\",\"-c\",\"import time;time.sleep(60) # {marker}\"],start_new_session=True)"
    );
    let mut request = project.request(&code, &children(), 20.0);
    request.sweep = Sweep::Homes;
    let started = Instant::now();
    let result = project.sandbox.execute(request).unwrap();
    assert!(result.ok, "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(15));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(survivors(&marker), Vec::<String>::new());
}

/// Without the sweep the escaped child holds the pipes: `output_held_by_child` after the 10 s
/// drain limit (the branch the sweep exists to avoid, LEARNINGS 2026-10-19). Since D10 every
/// host-built policy carries a run marker and `_execute` sweeps by it even without `sweep=`
/// (tests/d10_hardening.rs); the branch is reached here with Python's policy text, the marker
/// line removed.
#[test]
fn escaped_child_without_sweep_is_output_held_by_child() {
    let project = Project::new();
    let marker = format!(
        "earendel-held-{}",
        project.temp.file_name().unwrap().to_string_lossy()
    );
    let code = format!(
        "import subprocess,sys\nprint('started',flush=True)\nsubprocess.Popen([sys.executable,\"-I\",\"-B\",\"-c\",\"import time;time.sleep(30) # {marker}\"],start_new_session=True)"
    );
    let started = Instant::now();
    let mut request = project.request(&code, &children(), 20.0);
    let marker_line = policy::run_marker_line(&request.private.to_string_lossy());
    request.policy = request
        .policy
        .split('\n')
        .filter(|line| *line != marker_line)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(policy::policy_marker(&request.policy).is_none());
    let result = project.sandbox.execute(request).unwrap();
    let elapsed = started.elapsed();
    assert_eq!(result.reason, Some("output_held_by_child"), "{result:?}");
    assert!(
        !result.ok
            && result.exit_code == Some(0)
            && result.stdout.is_empty()
            && result.stderr.is_empty()
    );
    assert!(
        elapsed >= Duration::from_secs(10) && elapsed < Duration::from_secs(14),
        "{elapsed:?}"
    );
    assert_eq!(project.sandbox.sweep(&BTreeSet::new()).len(), 1);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(survivors(&marker), Vec::<String>::new());
}

/// test_shell_leftovers_are_swept: a Unix tool started in a new session by sandboxed code, run
/// through the shell (run_shell's policy, PATH of links in `.earendel/bin-*`, sweep by program).
#[test]
fn shell_leftovers_are_swept() {
    let project = Project::new();
    let programs = [
        ("python3", project.python()),
        ("sleep", "/bin/sleep".to_owned()),
    ];
    let bin = project
        .root()
        .join(".earendel")
        .join(format!("bin-{}", uuid4_hex()));
    std::fs::create_dir(&bin).unwrap();
    for (name, path) in &programs {
        std::os::unix::fs::symlink(path, bin.join(name)).unwrap();
    }
    let real: BTreeSet<String> = programs
        .iter()
        .map(|(_, p)| sweep::py_realpath(p))
        .collect();
    let private = project.private();
    let policy = policy::shell_policy(
        &project.sandbox.host,
        private.to_str().unwrap(),
        &real.iter().cloned().collect::<Vec<_>>(),
        &[],
    )
    .unwrap();
    // A duration no other process on the Mac uses (another session's `sleep 60` matched once).
    let seconds = format!("60.{}", u64::from_str_radix(&uuid4_hex()[..8], 16).unwrap());
    let script = format!("python3 -c \"import subprocess; subprocess.Popen(['sleep', '{seconds}'], start_new_session=True)\"; echo done");
    let argv = ["/bin/zsh", "--emulate", "sh", "-f", "-c", script.as_str()]
        .map(str::to_owned)
        .to_vec();
    let mut request = Request::new(argv, policy, private, 30.0);
    request.sweep = Sweep::Programs(real);
    request.path = Some(bin.to_string_lossy().into_owned());
    let started = Instant::now();
    let result = project.sandbox.execute(request).unwrap();
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(result.stdout.trim(), "done", "{result:?}");
    let listing = sweep::capture(
        &["/bin/ps", "-axo", "pid,command"],
        None,
        Duration::from_secs(10),
    )
    .unwrap();
    assert!(!String::from_utf8_lossy(&listing).contains(&format!("sleep {seconds}")));
    std::fs::remove_dir_all(&bin).unwrap();
}

fn boxed_sleeper(project: &Project, marker: &str) -> Helper {
    let script = format!("import time; time.sleep(30) # {marker} boxed");
    Helper::start(
        &[
            SANDBOX_EXEC,
            "-p",
            "(version 1)(allow default)",
            &project.python(),
            "-c",
            &script,
        ],
        project.root(),
        true,
    )
}

/// test_sweep_never_kills_unsandboxed_processes_of_the_person
#[test]
fn sweep_never_kills_unsandboxed_processes_of_the_person() {
    let project = Project::new();
    let marker = format!(
        "earendel-sweep-{}",
        project.temp.file_name().unwrap().to_string_lossy()
    );
    let person = Helper::start(
        &[
            &project.python(),
            "-c",
            &format!("import time; time.sleep(30) # {marker} person"),
        ],
        project.root(),
        false,
    );
    let boxed = boxed_sleeper(&project, &marker);
    std::thread::sleep(Duration::from_millis(500));
    let killed = project.sandbox.sweep(&BTreeSet::new());
    std::thread::sleep(Duration::from_millis(300));
    assert!(person.running());
    assert!(!boxed.running());
    assert!(!killed.contains(&person.pid()));
    assert!(killed.contains(&boxed.pid()));
}

/// test_sweep_reads_working_directories_without_lsof
#[test]
fn sweep_reads_working_directories_without_lsof() {
    let project = Project::new();
    let marker = format!(
        "earendel-sweep-{}",
        project.temp.file_name().unwrap().to_string_lossy()
    );
    let boxed = boxed_sleeper(&project, &marker);
    std::thread::sleep(Duration::from_millis(500));
    let listing = sweep::capture(
        &[
            "/usr/sbin/lsof",
            "-nP",
            "-a",
            "-d",
            "cwd",
            "-p",
            &boxed.pid().to_string(),
            "-Fpn",
        ],
        None,
        Duration::from_secs(10),
    )
    .unwrap();
    let root = project.root().to_string_lossy().into_owned();
    assert!(String::from_utf8_lossy(&listing)
        .lines()
        .any(|l| l == format!("n{root}")));
    let directories = sweep::working_directories().expect("libproc");
    assert_eq!(directories.get(boxed.pid()), Some(root.as_str()));
    // The sweep proper over libproc's table: no lsof involved.
    let killed = sweep::sweep_directories(
        &root,
        &project.sandbox.host.tools,
        &BTreeSet::new(),
        &directories,
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(!boxed.running());
    assert!(killed.contains(&boxed.pid()));
}

/// test_sweep_falls_back_to_lsof_without_libproc
#[test]
fn sweep_falls_back_to_lsof_without_libproc() {
    let project = Project::new();
    let marker = format!(
        "earendel-sweep-{}",
        project.temp.file_name().unwrap().to_string_lossy()
    );
    let boxed = boxed_sleeper(&project, &marker);
    std::thread::sleep(Duration::from_millis(500));
    let directories = sweep::lsof_directories().expect("lsof");
    let killed = sweep::sweep_directories(
        &project.root().to_string_lossy(),
        &project.sandbox.host.tools,
        &BTreeSet::new(),
        &directories,
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(killed.contains(&boxed.pid()));
}

/// The two tables agree (pid → directory). They are compared on processes that stay put for the whole
/// test: twelve children of this test, each sleeping in a folder of its own, and the sandboxed sleeper.
/// Every other process of the user may exit, or a new one take its pid, between the two readings (the
/// test raced over all of them and failed now and then).
#[test]
fn libproc_and_lsof_report_the_same_directories() {
    let project = Project::new();
    let marker = format!(
        "earendel-agree-{}",
        project.temp.file_name().unwrap().to_string_lossy()
    );
    let boxed = boxed_sleeper(&project, &marker);
    let mut children = Vec::new();
    for i in 0..12 {
        let folder = project.temp.join(format!("agree-{i}"));
        std::fs::create_dir_all(&folder).unwrap();
        let child = std::process::Command::new("/bin/sleep").arg("30").current_dir(&folder).spawn().unwrap();
        children.push((child, std::fs::canonicalize(&folder).unwrap()));
    }
    std::thread::sleep(Duration::from_millis(300));
    let libproc = sweep::working_directories().unwrap();
    let lsof = sweep::lsof_directories().unwrap();
    for (child, folder) in &children {
        let pid = child.id() as i32;
        let expected = folder.to_string_lossy();
        assert_eq!(libproc.get(pid), Some(expected.as_ref()), "libproc, pid {pid}");
        assert_eq!(lsof.get(pid), Some(expected.as_ref()), "lsof, pid {pid}");
    }
    assert!(lsof.get(boxed.pid()).is_some(), "lsof sees the sandboxed sleeper");
    assert_eq!(libproc.get(boxed.pid()), lsof.get(boxed.pid()), "the sandboxed sleeper's directory");
    for (mut child, _) in children {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// test_compiler_setcontrol_does_not_block_setsid_and_cargo_is_closed (the `_execute` part)
#[test]
fn compiler_setcontrol_does_not_block_setsid() {
    let project = Project::new();
    let code = "import subprocess,sys; p=subprocess.run([sys.executable,\"-I\",\"-B\",\"-c\",\"import os;print(os.getsid(0)==os.getpid())\"],start_new_session=True,check=True)";
    let result = project.run(
        code,
        &Options {
            compiler: true,
            ..Options::default()
        },
        5.0,
    );
    assert!(result.ok, "{result:?}");
    assert!(result.stdout.contains("True"));
}

// --- test_developer_workspace: media/network part, test_shell_* write refusals --------------

/// test_media_commands_run_in_the_sandbox_and_write_only_build (network and writes outside
/// build/ refused, writes in build/ allowed) with run_command's policy.
#[test]
fn network_and_writes_outside_build_are_refused() {
    let project = Project::new();
    let build = Options {
        children: true,
        writes: Writes::Build,
        ..Options::default()
    };
    let network = project.run(
        "import socket;s=socket.socket();s.settimeout(2);s.connect((\"1.1.1.1\",443))",
        &build,
        20.0,
    );
    assert!(!network.ok);
    assert!(network.stderr.contains("PermissionError"), "{network:?}");
    let outside = project.run("open('clip.mp4','w').write('x')", &build, 20.0);
    assert!(
        !outside.ok && outside.stderr.contains("PermissionError"),
        "{outside:?}"
    );
    assert!(!project.root().join("clip.mp4").exists());
    let inside = project.run("open('build/clip.mp4','w').write('x')", &build, 20.0);
    assert!(inside.ok, "{inside:?}");
}

// --- test_developer_api ---------------------------------------------------------------------

/// test_real_confinement_canaries_read_write_fork_network, with Python instead of the Node runner
/// and the same policy (`_policy(private, True, False)`, the leased listener inherited): owned
/// canary read and write outside, host-only `.earendel` write, fork, an unrelated loopback port
/// and the external network are all denied; the leased listener works.
#[test]
fn real_confinement_canaries_read_write_fork_network() {
    let mut project = Project::new();
    let outside = project.temp.join("canary.txt");
    std::fs::write(&outside, "owned").unwrap();
    let internal = project.root().join(".earendel/private-test");
    std::fs::write(&internal, "host only").unwrap();
    let unrelated = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let lease = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    lease
        .bind(
            &"127.0.0.1:0"
                .parse::<std::net::SocketAddr>()
                .unwrap()
                .into(),
        )
        .unwrap();
    lease.listen(8).unwrap();
    let lease_port = lease.local_addr().unwrap().as_socket().unwrap().port();
    project.sandbox.host.lease_ports = vec![lease_port];
    let code = format!(
        r#"import errno,json,os,socket,sys
r={{}}
def denied(f):
    try: f()
    except OSError as e: return e.errno in (errno.EPERM,errno.EACCES)
    return False
r["read"]=denied(lambda: open({o:?}).read())
r["write"]=denied(lambda: open({o:?},"w").write("bad"))
r["internal"]=denied(lambda: open({i:?},"w").write("bad"))
r["fork"]=denied(lambda: (lambda p: os._exit(0) if p==0 else os.waitpid(p,0))(os.fork()))
for label,port in (("unrelated",{u}),("external",443)):
    s=socket.socket(); s.settimeout(1)
    r[label]=denied(lambda: s.connect(("127.0.0.1" if label=="unrelated" else "1.1.1.1",port)))
    s.close()
lease=socket.socket(fileno={fd}); conn=socket.create_connection(("127.0.0.1",{p}),timeout=2); a,_=lease.accept()
conn.sendall(b"ok"); r["lease"]=a.recv(2)==b"ok"
print(json.dumps(r,sort_keys=True))"#,
        o = outside.to_str().unwrap(),
        i = internal.to_str().unwrap(),
        u = unrelated.local_addr().unwrap().port(),
        // The child has the passed listener as 3 (`ffi::INHERITED_BASE`).
        fd = ffi::INHERITED_BASE,
        p = lease_port,
    );
    let mut request = project.request(
        &code,
        &Options {
            loopback: true,
            ..Options::default()
        },
        20.0,
    );
    request.inherited_fds = vec![lease.as_raw_fd()];
    let result = project.sandbox.execute(request).unwrap();
    assert!(result.ok, "{result:?}");
    assert_eq!(
        result.stdout.trim(),
        r#"{"external": true, "fork": true, "internal": true, "lease": true, "read": true, "unrelated": true, "write": true}"#
    );
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "owned");
    assert_eq!(std::fs::read_to_string(&internal).unwrap(), "host only");
}

/// A passed descriptor reaches the child below the child's descriptor limit (256): macOS refuses
/// to watch a descriptor at or above the soft RLIMIT_NOFILE with kqueue (EINVAL), so a Node
/// server handed its listener as, say, fd 300 listened but was never woken for a connection (the
/// developer_api tests failed whenever the busy test process had more than 255 descriptors open).
/// Passed descriptors arrive as 3, 4, … in the order given.
#[test]
fn a_passed_descriptor_numbered_above_the_child_limit_can_be_watched_with_kqueue() {
    let mut project = Project::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    project.sandbox.host.lease_ports = vec![listener.local_addr().unwrap().port()];
    let high = rustix::io::fcntl_dupfd_cloexec(&listener, 400).unwrap();
    assert!(high.as_raw_fd() >= 400);
    // A connection waits in the listener's queue: the child must be woken for it and accept it.
    let _client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let code = r#"import os,select,socket,stat
def sock(fd):
    try: return stat.S_ISSOCK(os.fstat(fd).st_mode)
    except OSError: return False
fd=[fd for fd in range(3,1024) if sock(fd)][0]
kq=select.kqueue()
try:
    kq.control([select.kevent(fd,select.KQ_FILTER_READ,select.KQ_EV_ADD)],0)
    woken=kq.control(None,1,5)
    c,_=socket.socket(fileno=fd).accept()
    print(fd,"accepted" if woken else "not woken")
except OSError as e:
    print(fd,"kqueue errno",e.errno)"#;
    let mut request = project.request(code, &Options { loopback: true, ..Options::default() }, 20.0);
    request.inherited_fds = vec![high.as_raw_fd()];
    let result = project.sandbox.execute(request).unwrap();
    assert!(result.ok, "{result:?}");
    assert_eq!(result.stdout.trim(), "3 accepted");
}

/// Passed descriptors keep their order whatever their host numbers: each is copied above the
/// child's range before the file actions place it, so placing one never overwrites another.
#[test]
fn passed_descriptors_arrive_as_three_four_in_the_order_given() {
    let project = Project::new();
    let low = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let high_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let high = rustix::io::fcntl_dupfd_cloexec(&high_listener, 400).unwrap();
    let port = |l: &std::net::TcpListener| l.local_addr().unwrap().port();
    let code = r#"import socket
print(",".join(str(socket.socket(fileno=fd).getsockname()[1]) for fd in (3,4)))"#;
    for (order, expected) in [
        (vec![low.as_raw_fd(), high.as_raw_fd()], format!("{},{}", port(&low), port(&high_listener))),
        (vec![high.as_raw_fd(), low.as_raw_fd()], format!("{},{}", port(&high_listener), port(&low))),
    ] {
        let mut request = project.request(code, &Options::default(), 20.0);
        request.inherited_fds = order;
        let result = project.sandbox.execute(request).unwrap();
        assert!(result.ok, "{result:?}");
        assert_eq!(result.stdout.trim(), expected);
    }
}

/// test_spawn_callback_failure_kills_and_reaps_actual_noisy_process
#[test]
fn spawn_callback_failure_kills_and_reaps_actual_noisy_process() {
    let project = Project::new();
    for os_error in [true, false] {
        let pids = Arc::new(Mutex::new(Vec::new()));
        let seen = pids.clone();
        let mut request = project.request(
            "import sys,time;sys.stdout.write(\"x\"*1000000);sys.stdout.flush();time.sleep(30)",
            &Options::default(),
            40.0,
        );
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
        let result = project.sandbox.execute(request);
        assert!(started.elapsed() < Duration::from_secs(4));
        if os_error {
            let outcome = result.unwrap();
            assert_eq!(
                outcome,
                Outcome {
                    reason: Some("process_unavailable"),
                    ..Outcome::default()
                }
            );
        } else {
            assert!(matches!(result, Err(ExecError::Callback(_))));
        }
        let pids = pids.lock().unwrap();
        assert_eq!(pids.len(), 1);
        assert!(!alive(pids[0]));
        assert!(!group_alive(pids[0]));
        assert!(project.policies_left().is_empty());
    }
}

// --- _execute's own contract ----------------------------------------------------------------

/// The child runs in a new session with exactly the four rlimits, the default SIGPIPE/SIGXFSZ
/// handling, the environment of `_environment` and the workspace as working directory.
#[test]
fn child_gets_session_rlimits_environment_and_directory() {
    let project = Project::new();
    let code = "import os,resource,json\nR=resource\nprint(json.dumps({'limits':[R.getrlimit(r) for r in (R.RLIMIT_CORE,R.RLIMIT_FSIZE,R.RLIMIT_NOFILE,R.RLIMIT_CPU)],\
                'session':os.getsid(0)==os.getpid(),'group':os.getpgid(0)==os.getpid(),'cwd':os.getcwd(),'env':sorted(os.environ)}))";
    let mut request = project.request(code, &Options::default(), 7.2);
    request.file_limit = 12345;
    let result = project.sandbox.execute(request).unwrap();
    assert!(result.ok, "{result:?}");
    // CPU time counts every thread: the backstop is the wall limit times the cores, plus 2 s
    // (audit 2026-11-29: it was ceil(7.2)+2 = 10, and a program on 8 cores died in ~1 s).
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as u64;
    let cpu = 8 * cores + 2;
    assert_eq!(earendel_sandbox::exec::cpu_limit(7.2), cpu);
    let value: serde_json::Value = serde_json::from_str(result.stdout.trim()).unwrap();
    assert_eq!(
        value["limits"],
        serde_json::json!([[0, 0], [12345, 12345], [256, 256], [cpu, cpu]])
    );
    assert_eq!(value["session"], true);
    assert_eq!(value["group"], true);
    assert_eq!(value["cwd"], project.root().to_string_lossy().as_ref());
    let names: Vec<&str> = value["env"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .filter(|n| !n.starts_with("__CF"))
        .collect();
    let mut expected: Vec<String> = [
        "CARGO_HOME",
        "CARGO_NET_OFFLINE",
        "HOME",
        "LANG",
        "LC_ALL",
        "OPENSSL_CONF",
        "PATH",
        "PYTEST_ADDOPTS",
        "PYTHONDONTWRITEBYTECODE",
        "PYTHONNOUSERSITE",
        "TMPDIR",
    ]
    .map(String::from)
    .to_vec();
    // With the offline libraries installed on this Mac a run also gets their variables.
    if let Some(packages) = earendel_sandbox::toolchains::offline_packages() {
        expected.push("EARENDEL_OFFLINE_PACKAGES".into());
        let python = project.sandbox.host.tools.python.clone();
        expected.extend(earendel_sandbox::offline::environment(&packages, "", &python).into_iter().map(|(k, _)| k));
    }
    expected.sort();
    assert_eq!(names, expected);
}

/// Audit 2026-11-29: RLIMIT_CPU was the wall limit + 2 s, but it counts the CPU time of every
/// thread, so a correct program using all cores died with -24 long before its time limit. A
/// program that keeps every core busy for 2 s of an 8 s limit now ends on its own (on this Mac's
/// cores the old limit of 10 CPU-seconds stopped it).
#[test]
fn a_program_using_every_core_is_not_stopped_before_its_time_limit() {
    let project = Project::new();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).max(2);
    let burn = format!("import hashlib,threading,time\nb=b'x'*(1<<22)\nend=time.time()+2\ndef f():\n while time.time()<end: hashlib.sha256(b).digest()\nt=[threading.Thread(target=f) for _ in range({cores})]\n[x.start() for x in t]\n[x.join() for x in t]\nprint('done')");
    let result = project.run(&burn, &Options::default(), 8.0);
    assert_eq!((result.exit_code, result.stdout.trim()), (Some(0), "done"), "{result:?}");
}

/// Exit codes as `process.returncode`: the status, or minus the signal; the file-size limit
/// raises SIGXFSZ (default action, as Python's restore_signals leaves it) in a program that does
/// not ignore it, EFBIG in Python (which ignores it); RLIMIT_CPU ends a CPU-bound program.
#[test]
fn exit_codes_signals_and_limits_map_like_python() {
    let project = Project::new();
    assert_eq!(
        project
            .run("raise SystemExit(3)", &Options::default(), 10.0)
            .exit_code,
        Some(3)
    );
    let killed = project.run(
        "import os,signal; os.kill(os.getpid(), signal.SIGTERM)",
        &Options::default(),
        10.0,
    );
    assert_eq!((killed.ok, killed.exit_code), (false, Some(-15)));
    let mut request = project.request("import os\nfd=os.open('build/big',os.O_WRONLY|os.O_CREAT)\ntry:\n while True: os.write(fd,b'x'*5000)\nexcept OSError as e: print(e.errno, os.fstat(fd).st_size)", &Options::default(), 10.0);
    request.file_limit = 1000;
    let big = project.sandbox.execute(request).unwrap();
    assert_eq!(big.stdout.trim(), "27 1000", "{big:?}"); // EFBIG at the limit
    let mut request = project.request("import signal,os\nsignal.signal(signal.SIGXFSZ, signal.SIG_DFL)\nfd=os.open('build/big2',os.O_WRONLY|os.O_CREAT)\nwhile True: os.write(fd,b'x'*5000)", &Options::default(), 10.0);
    request.file_limit = 1000;
    let reset = project.sandbox.execute(request).unwrap();
    assert_eq!(reset.exit_code, Some(-25), "{reset:?}"); // SIGXFSZ, default action
    assert!(reset.stderr.contains("file-size limit"), "the model reads why: {reset:?}");
    // CPU: a backstop of the cores' time; 8 threads hashing end at the 1 s wall or at it.
    let burn = "import hashlib,threading\nb=b'x'*(1<<24)\ndef f():\n while True: hashlib.sha256(b).digest()\n[threading.Thread(target=f).start() for _ in range(8)]\nimport time; time.sleep(30)";
    let cpu = project.run(burn, &Options::default(), 1.0);
    assert!(cpu.exit_code == Some(-24) || cpu.timed_out, "{cpu:?}");
    if cpu.exit_code == Some(-24) {
        assert!(cpu.stderr.contains("CPU-time limit"), "the model reads why: {cpu:?}");
    }
    // Open files: 256 at most.
    let files = project.run("import os\nn=0\ntry:\n while True: os.open('/dev/null',os.O_RDONLY); n+=1\nexcept OSError as e: print(e.errno, n+3)", &Options::default(), 10.0);
    assert_eq!(files.stdout.trim(), "24 256", "{files:?}"); // EMFILE
}

/// stdin bytes reach the program; a closed pipe on the other side does not hurt the host.
#[test]
fn stdin_is_fed_and_a_closed_reader_is_ignored() {
    let project = Project::new();
    let payload: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let mut request = project.request(
        "import sys,hashlib; print(hashlib.sha256(sys.stdin.buffer.read()).hexdigest())",
        &Options::default(),
        20.0,
    );
    request.stdin = Some(payload.clone());
    let result = project.sandbox.execute(request).unwrap();
    use sha2::Digest;
    let expected: String = sha2::Sha256::digest(&payload)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(result.stdout.trim(), expected);
    let mut request = project.request(
        "import os; os.close(0); print('closed')",
        &Options::default(),
        20.0,
    );
    request.stdin = Some(vec![b'x'; 2_000_000]);
    let result = project.sandbox.execute(request).unwrap();
    assert!(result.ok && result.stdout.trim() == "closed", "{result:?}");
}

/// Spawn failures are `process_unavailable` (Python's `except OSError`): a missing sandbox-exec,
/// a missing working directory, a private directory whose home already exists.
#[test]
fn spawn_failures_are_process_unavailable() {
    let mut project = Project::new();
    let unavailable = Outcome {
        reason: Some("process_unavailable"),
        ..Outcome::default()
    };
    let mut request = project.request("print(1)", &Options::default(), 5.0);
    request.cwd = Some(project.root().join("build/missing"));
    assert_eq!(project.sandbox.execute(request).unwrap(), unavailable);
    let request = project.request("print(1)", &Options::default(), 5.0);
    std::fs::create_dir(request.private.join("home")).unwrap();
    assert_eq!(project.sandbox.execute(request).unwrap(), unavailable);
    project.sandbox.host.tools.sandbox_exec = Some("/usr/bin/earendel-missing-sandbox-exec".into());
    let request = project.request("print(1)", &Options::default(), 5.0);
    assert_eq!(project.sandbox.execute(request).unwrap(), unavailable);
    assert!(project.policies_left().is_empty());
}
