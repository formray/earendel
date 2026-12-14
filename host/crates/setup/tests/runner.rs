//! Same-named equivalents of the runner tests in `tests/test_installer_diagnostics.py` and
//! `tests/test_first_launch.py`, run against the real `earendel-setup setup-runner` binary
//! (its stdout is the protocol). Service snapshots are off: no real service is asked.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn scratch(tag: &str) -> PathBuf {
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

fn runner(dir: &Path, script: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_earendel-setup"));
    c.arg("setup-runner")
        .arg(script)
        .env("EARENDEL_DIAGNOSTIC_ROOT", dir.join("logs"))
        .env("EARENDEL_DIAGNOSTIC_EXPORT_DIR", dir.join("export"))
        .env("EARENDEL_DIAGNOSTIC_SERVICES_OFF", "1")
        .env("HOME", dir);
    c
}

#[test]
fn test_runner_failure_exports_and_streams_heartbeat() {
    let dir = scratch("runner-failure");
    let script = dir.join("fail.sh");
    std::fs::write(&script, "printf \"EARENDEL_STAGE\\tollama\\tPreparo il motore.\\n\"\necho WEBUI_ADMIN_PASSWORD=PRIVATE-TEST\nsleep 1.2\nexit 7\n").unwrap();
    let out = runner(&dir, &script).output().unwrap();
    assert_eq!(out.status.code(), Some(7));
    let value = String::from_utf8(out.stdout).unwrap();
    assert!(!value.contains("PRIVATE-TEST"));
    assert!(value.contains("EARENDEL_HEARTBEAT"));
    let line = value.lines().find(|l| l.starts_with("EARENDEL_DIAGNOSTIC ")).unwrap();
    let result: serde_json::Value = serde_json::from_str(line.split_once(' ').unwrap().1).unwrap();
    assert!(Path::new(result["path"].as_str().unwrap()).is_file());
    assert_eq!(result["stage"], "ollama");
}

#[test]
fn test_cancel_setup_stops_its_child_processes() {
    let dir = scratch("runner-cancel");
    let script = dir.join("setup.sh");
    let pidfile = dir.join("pid");
    std::fs::write(&script, format!("sleep 60 &\necho $! > \"{}\"\nwait\n", pidfile.display())).unwrap();
    let mut child = runner(&dir, &script).stdout(Stdio::null()).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while std::fs::read_to_string(&pidfile).map(|t| t.trim().is_empty()).unwrap_or(true) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let pid: i32 = std::fs::read_to_string(&pidfile).unwrap().trim().parse().unwrap();
    // SAFETY: SIGTERM to our own child process.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(130));
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut gone = false;
    while Instant::now() < deadline {
        let ps = Command::new("ps").args(["-p", &pid.to_string(), "-o", "stat="]).output().unwrap();
        let stat = String::from_utf8_lossy(&ps.stdout).trim().to_string();
        if stat.is_empty() || stat.starts_with('Z') {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(gone, "background child {pid} survived the runner");
}

/// mac-setup.sh import_docker_chats: the app's own line about the conversations of the chat in
/// Docker reaches the window as it is (EarendelWindow `dockerChatsState`), not as a detail line.
#[test]
fn the_docker_chats_line_reaches_the_window_as_it_is() {
    let dir = scratch("runner-docker-chats");
    let script = dir.join("setup.sh");
    std::fs::write(&script, "echo 'EARENDEL_DOCKER_CHATS {\"state\":\"docker-stopped\"}' >&2\n").unwrap();
    let out = runner(&dir, &script).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let value = String::from_utf8(out.stdout).unwrap();
    assert!(value.lines().any(|l| l == "EARENDEL_DOCKER_CHATS {\"state\":\"docker-stopped\"}"), "{value}");
    assert!(!value.contains("EARENDEL_DETAIL {\"text\": \"EARENDEL_DOCKER_CHATS"), "{value}");
}

#[test]
fn an_exited_setup_script_does_not_wait_for_a_descendants_pipe() {
    let dir = scratch("runner-inherited-output");
    let script = dir.join("setup.sh");
    // The descendant holds the pipe until the test releases it, so waiting for EOF is observable.
    std::fs::write(&script, "(while [ ! -f \"$HOME/release\" ]; do sleep 0.1; done) &\nprintf 'last detail'\nexit 9\n").unwrap();
    let mut child = runner(&dir, &script).stdout(Stdio::piped()).spawn().unwrap();
    let limit = Duration::from_secs(120);
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() && started.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(20));
    }
    let exited = child.try_wait().unwrap().is_some();
    std::fs::write(dir.join("release"), "").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(exited, "runner waited {limit:?} for a descendant after setup exited");
    assert_eq!(out.status.code(), Some(9));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("last detail") && text.contains("EARENDEL_DIAGNOSTIC"), "{text}");
}

#[test]
fn a_silent_setup_can_still_be_cancelled_after_its_output_closes() {
    let dir = scratch("runner-closed-output");
    let script = dir.join("setup.sh");
    std::fs::write(&script, "exec >/dev/null 2>&1\ntouch \"$HOME/ready\"\nexec sleep 300\n").unwrap();
    let mut child = runner(&dir, &script).stdout(Stdio::null()).spawn().unwrap();
    let limit = Duration::from_secs(120);
    let start = Instant::now();
    while !dir.join("ready").exists() && start.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(dir.join("ready").exists(), "setup did not close its output within {limit:?}");
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    assert_eq!(child.wait().unwrap().code(), Some(130));
}

/// While setup runs, `<support>/setup-running` names the runner's pid, so the host's `/system` says
/// `setup_running` (contract 1.13.0, 6d's G9); the file goes when the runner ends.
#[test]
fn a_running_setup_is_named_in_the_support_folder_until_it_ends() {
    let dir = scratch("runner-running");
    let support = dir.join("support");
    let script = dir.join("setup.sh");
    std::fs::write(&script, "printf 'MARKER %s\\n' \"$(cat \"$EARENDEL_SUPPORT_DIR/setup-running\" 2>/dev/null)\"\nexit 0\n").unwrap();
    let child = runner(&dir, &script).env("EARENDEL_SUPPORT_DIR", &support).stdout(Stdio::piped()).spawn().unwrap();
    let pid = child.id();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let value = String::from_utf8(out.stdout).unwrap();
    assert!(value.contains(&format!("\"MARKER {pid}\"")), "{value}");
    assert!(!support.join("setup-running").exists(), "gone when setup ends");
}
