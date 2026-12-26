//! The tests of `tests/test_developer_workspace.py` that patch Workspace internals (`_execute`,
//! `_probe`, `_sources`, `_bytes`, `_atomic`, `subprocess.run`, `os.rename`, module limits,
//! `asyncio.create_subprocess_exec`, a lease's socket), re-implemented against the Rust
//! `Workspace` with the [`crate::workspace::Hooks`] test doubles. Each keeps its Python name.
//! The run-dependent ones use the real `/usr/bin/sandbox-exec`, Python and (when installed) rustc.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::exec::{uuid4_hex, Event, Outcome};
use crate::policy::Options;
use crate::runs::Report;
use crate::workspace::{tool, HostConfig, Workspace, MAX_FILES};
use crate::workspace::digest;
use crate::WorkspaceError;
use crate::MAX_FILE_BYTES;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        let path =
            std::env::temp_dir().join(format!("earendel-workspace-test-{}", &uuid4_hex()[..12]));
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
    ["/opt/homebrew/bin/python3", "/usr/bin/python3"]
        .iter()
        .find(|p| Path::new(p).exists())
        .expect("python3")
        .to_string()
}

fn open(root: &Path) -> Workspace {
    Workspace::new(
        root,
        &HostConfig {
            python: python(),
            support_dir: None,
        },
    )
    .expect("workspace")
}

/// Run each environment in a fresh process. The parent test runner may itself be isolated.
#[test]
fn isolated_trials_can_disable_registry_access_without_changing_normal_jobs() {
    use crate::registry_proxy::Reach;
    use crate::terminal::Terminal;
    const CHILD: &str = "EARENDEL_TEST_REGISTRY_CHILD";
    if let Ok(expected) = std::env::var(CHILD) {
        let temp = Temp::new();
        let mut workspace = open(&temp.0);
        workspace.set_terminal(Terminal::Protected);
        if expected == "offline" {
            assert_eq!(workspace.registries, Reach::Offline);
            assert_eq!(workspace.registries.resolve(), None);
            let report = workspace.run_shell(
                Some(r#"printf '%s' "${HTTPS_PROXY:-}${npm_config_https_proxy:-}${CARGO_HTTP_PROXY:-}""#),
                None, 60.0, &crate::runs::Input::None,
            ).unwrap();
            assert!(report.ok && report.stdout.is_empty(), "{report:?}");
        } else {
            assert_eq!(workspace.registries, Reach::Auto);
        }
        return;
    }
    for (isolated, offline, expected) in [("1", "1", "offline"), ("1", "0", "auto"), ("0", "1", "auto")] {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "workspace_tests::isolated_trials_can_disable_registry_access_without_changing_normal_jobs"])
            .env(CHILD, expected)
            .env("EARENDEL_TEST_ISOLATION", isolated)
            .env("EARENDEL_TEST_OFFLINE_REGISTRIES", offline)
            .output().unwrap();
        let log = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success() && log.contains("1 passed"), "{log}\n{}", String::from_utf8_lossy(&child.stderr));
    }
}

fn code(result: crate::workspace::Result<impl std::fmt::Debug>) -> String {
    match result {
        Ok(value) => panic!("expected an error, got {value:?}"),
        Err(error) => error.to_string(),
    }
}

fn make_test_source(workspace: &mut Workspace, body: &str) {
    let indented: String = body.lines().map(|line| format!("  {line}\n")).collect();
    workspace
        .write_file("tests/test_case.py", &format!("import unittest\nclass Check(unittest.TestCase):\n def test_real(self):\n{indented}"))
        .unwrap();
}

fn rustc_available(workspace: &Workspace) -> bool {
    let available = workspace.tools.rustc.is_some()
        && workspace.tools.clang.is_some()
        && workspace.sdk.is_some();
    if !available {
        eprintln!("SKIPPED: rustc, clang or the macOS SDK unavailable");
    }
    available
}

/// Central directory rows: name, mode (external attributes >> 16), uncompressed size.
fn zip_rows(payload: &[u8]) -> Vec<(String, u32, u32)> {
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 46 <= payload.len() {
        if &payload[at..at + 4] == b"PK\x01\x02" {
            let name_len = u16::from_le_bytes([payload[at + 28], payload[at + 29]]) as usize;
            let size = u32::from_le_bytes(payload[at + 24..at + 28].try_into().unwrap());
            let external = u32::from_le_bytes(payload[at + 38..at + 42].try_into().unwrap());
            entries.push((
                String::from_utf8_lossy(&payload[at + 46..at + 46 + name_len]).into_owned(),
                external >> 16,
                size,
            ));
            at += 46 + name_len;
        } else {
            at += 1;
        }
    }
    entries
}

fn zip_entries(payload: &[u8]) -> Vec<(String, u32)> {
    zip_rows(payload)
        .into_iter()
        .map(|(name, mode, _)| (name, mode))
        .collect()
}

// ------------------------------------------------------------------------------------- FileSafety

#[test]
fn test_incomplete_source_zip_detects_mutation_between_snapshot_and_read() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    workspace
        .write_file("app.mjs", "export const value = 1;")
        .unwrap();
    let root = workspace.root().to_path_buf();
    let reads = Arc::new(Mutex::new(0));
    let counter = reads.clone();
    workspace.hooks.lock().unwrap().read = Some(Box::new(move |relative: &str| {
        if relative == "app.mjs" {
            *counter.lock().unwrap() += 1;
            std::fs::write(root.join(relative), "export const value = 2;").unwrap();
        }
    }));
    assert_eq!(
        code(workspace.export_source_zip("test_failed")),
        "sources_changed"
    );
    assert_eq!(*reads.lock().unwrap(), 1);
}

#[test]
fn test_incomplete_source_zip_resnapshot_rejects_changes_additions_and_removals() {
    let temp = Temp::new();
    for change in ["change", "add", "remove"] {
        let mut workspace = open(&temp.0.join(change));
        workspace
            .write_file("app.mjs", "export const value = 1;")
            .unwrap();
        let root = workspace.root().to_path_buf();
        let snapshots = Arc::new(Mutex::new(0));
        let seen = snapshots.clone();
        {
            let mut hooks = workspace.hooks.lock().unwrap();
            hooks.sources_calls = 0;
            hooks.sources = Some(Box::new(move |calls: usize| {
                *seen.lock().unwrap() = calls;
                if calls == 2 {
                    match change {
                        "change" => {
                            std::fs::write(root.join("app.mjs"), "export const value = 2;").unwrap()
                        }
                        "add" => std::fs::write(root.join("new.txt"), "new source").unwrap(),
                        _ => std::fs::remove_file(root.join("app.mjs")).unwrap(),
                    }
                }
            }));
        }
        assert_eq!(
            code(workspace.export_source_zip("test_failed")),
            "sources_changed",
            "{change}"
        );
        assert_eq!(*snapshots.lock().unwrap(), 2, "{change}");
    }
}

/// Python holds the workspace lock for the whole export, so a host write from another thread
/// waits. In Rust the job owns the workspace: another thread can only reach it through the
/// owner's mutex, and the export holds it.
#[test]
fn test_incomplete_source_zip_holds_lock_against_host_write() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    workspace
        .write_file("app.mjs", "export const value = 1;")
        .unwrap();
    let shared = Arc::new(Mutex::new(workspace));
    let started = Arc::new(Event::new());
    let done = Arc::new(Event::new());
    let worker: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> = Arc::new(Mutex::new(None));
    {
        let guard = shared.lock().unwrap();
        let (writer_shared, writer_started, writer_done, slot) = (
            shared.clone(),
            started.clone(),
            done.clone(),
            worker.clone(),
        );
        let mut hooks = guard.hooks.lock().unwrap();
        hooks.sources_calls = 0;
        hooks.sources = Some(Box::new(move |calls: usize| {
            if calls == 1 {
                let (s, st, d) = (
                    writer_shared.clone(),
                    writer_started.clone(),
                    writer_done.clone(),
                );
                *slot.lock().unwrap() = Some(std::thread::spawn(move || {
                    st.set();
                    s.lock()
                        .unwrap()
                        .write_file("app.mjs", "export const value = 2;")
                        .unwrap();
                    d.set();
                }));
                let deadline = Instant::now() + Duration::from_secs(2);
                while !writer_started.is_set() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert!(writer_started.is_set());
                std::thread::sleep(Duration::from_millis(50));
                assert!(!writer_done.is_set());
            }
        }));
    }
    let exported = {
        let guard = shared.lock().unwrap();
        let exported = guard.export_source_zip("test_failed").unwrap();
        guard.hooks.lock().unwrap().sources = None;
        exported
    };
    worker.lock().unwrap().take().unwrap().join().unwrap();
    assert!(done.is_set());
    // The archive holds the bytes of the export's own snapshot (its listed digest).
    assert_eq!(
        exported.sources[0].2,
        crate::workspace::digest(b"export const value = 1;")
    );
    assert_eq!(
        shared.lock().unwrap().read_file("app.mjs").unwrap(),
        "export const value = 2;"
    );
}

#[test]
fn test_incomplete_source_zip_enforces_source_and_both_archive_limits() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    let root = workspace.root().to_path_buf();
    std::fs::write(root.join("large.txt"), vec![b'x'; MAX_FILE_BYTES + 1]).unwrap();
    assert_eq!(
        code(workspace.export_source_zip("test_failed")),
        "file_too_large"
    );
    std::fs::remove_file(root.join("large.txt")).unwrap();
    for name in ["one.txt", "two.txt", "three.txt"] {
        workspace.write_file(name, "x").unwrap();
    }
    for limits in [
        (
            2,
            crate::workspace::MAX_SOURCE_BYTES,
            crate::MAX_ARCHIVE_BYTES,
        ),
        (MAX_FILES, 2, crate::MAX_ARCHIVE_BYTES),
    ] {
        workspace.hooks.lock().unwrap().limits = Some(limits);
        assert_eq!(
            code(workspace.export_source_zip("test_failed")),
            "source_limit"
        );
    }
    workspace.hooks.lock().unwrap().limits = None;
    let exported = workspace.export_source_zip("test_failed").unwrap();
    let report = zip_rows(&exported.payload)
        .into_iter()
        .find(|(name, _, _)| name == "earendel-report.json")
        .unwrap()
        .2;
    let raw: u64 = exported.sources.iter().map(|(_, b, _)| *b).sum::<u64>() + u64::from(report);
    assert!(exported.payload.len() as u64 > raw);
    for bound in [raw - 1, raw] {
        workspace.hooks.lock().unwrap().limits = Some((
            MAX_FILES,
            crate::workspace::MAX_SOURCE_BYTES,
            bound as usize,
        ));
        assert_eq!(
            code(workspace.export_source_zip("test_failed")),
            "archive_limit"
        );
    }
}

#[test]
fn desktop_swift_skips_unattributed_ambiguous_stale_or_cancelled_sources() {
    let temp = Temp::new();
    let mut ws = open(&temp.0.join("project"));
    let main = "import SwiftUI\n@main struct OneApp: App {}";
    let row = ("One.swift".to_owned(), digest(main.as_bytes()));
    ws.write_file("One.swift", main).unwrap();
    let event = Event::new();
    assert!(!ws.package_swift_app(&[], &event).unwrap());
    ws.write_file("Two.swift", main).unwrap();
    assert!(!ws.package_swift_app(&[row.clone(), ("Two.swift".into(), row.1.clone())], &event).unwrap());
    event.set();
    assert!(!ws.package_swift_app(std::slice::from_ref(&row), &event).unwrap());
    ws.write_file("One.swift", "// changed").unwrap();
    assert_eq!(code(ws.package_swift_app(&[row], &Event::new())), "artifact_changed");
    assert!(ws.artifacts().unwrap().iter().all(|r| !r.path.contains(".app/")));
}

#[test]
#[cfg(target_os = "macos")]
fn desktop_swift_cancel_at_signing_or_foreign_bundle_never_replaces_files() {
    let temp = Temp::new();
    let mut ws = open(&temp.0.join("project"));
    let main = "import SwiftUI\n@main struct OneApp: App { var body: some Scene { WindowGroup { Text(\"one\") } } }";
    let row = ("One.swift".to_owned(), digest(main.as_bytes()));
    ws.write_file("One.swift", main).unwrap();
    let cancel = Event::new();
    let stop = cancel.clone();
    ws.hooks.lock().unwrap().host = Some(Box::new(move |argv: &[&str]| {
        if argv.contains(&"--verify") { stop.set(); }
        None
    }));
    let app = ws.root().join("build/One.app");
    assert!(matches!(ws.package_swift_app(std::slice::from_ref(&row), &cancel), Err(crate::workspace::Error::Aborted)));
    assert!(!app.exists());
    assert!(ws.read_seal_receipt().unwrap().is_none());
    ws.hooks.lock().unwrap().host = None;
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("mine"), b"keep").unwrap();
    assert!(!ws.package_swift_app(&[row], &Event::new()).unwrap());
    assert_eq!(std::fs::read(app.join("mine")).unwrap(), b"keep");
    assert!(ws.read_seal_receipt().unwrap().is_none());
}

#[test]
#[cfg(target_os = "macos")]
fn desktop_swift_appkit_rebuilds_main_instead_of_trusting_the_projects_binary() {
    let temp = Temp::new();
    let mut ws = open(&temp.0.join("project"));
    let source = "import AppKit\nlet app = NSApplication.shared\nlet window = NSWindow()\nwindow.title = \"Fern\"\napp.run()";
    let row = ("main.swift".to_owned(), digest(source.as_bytes()));
    ws.write_file("main.swift", source).unwrap();
    let existing = ws.root().join("build/Fern.app/Contents/MacOS");
    std::fs::create_dir_all(&existing).unwrap();
    std::fs::write(existing.join("Fern"), b"untrusted").unwrap();
    assert!(ws.package_swift_app(&[row], &Event::new()).unwrap());
    assert_eq!(std::fs::read(existing.join("Fern")).unwrap(), b"untrusted");
    let sealed = ws.packaged_app().unwrap();
    assert_ne!(sealed.path, "build/Fern.app");
    assert!(std::process::Command::new("/usr/bin/codesign").args(["--verify", "--strict"]).arg(ws.root().join(&sealed.path)).status().unwrap().success());
}

#[test]
fn test_fake_executable_and_unsafe_app_names_are_rejected() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    let app = workspace.root().join("build/app");
    std::fs::write(&app, "fn main() {}").unwrap();
    std::fs::set_permissions(&app, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    assert_eq!(
        code(workspace.record_artifact("build/app")),
        "invalid_executable"
    );
    assert_eq!(
        code(workspace.package_app("Progetto")),
        "unverified_artifact"
    );
    for name in [
        "../other", "/outside", ".Hidden", "App.app", "", "A/B", "A\nB",
    ] {
        assert_eq!(
            code(workspace.package_app(name)),
            "invalid_app_name",
            "{name:?}"
        );
    }
    for value in ["sh", "/bin/sh", "../rustc", "rustc --version", ""] {
        assert_eq!(tool(value), None, "{value}");
    }
}

#[test]
fn test_gui_services_do_not_grant_cross_app_access_or_other_profiles() {
    let temp = Temp::new();
    let workspace = open(&temp.0.join("project"));
    let private = workspace.root().join(".earendel-tmp/test");
    let gui = workspace
        .policy_text(
            &private,
            &Options {
                gui: true,
                ..Options::default()
            },
        )
        .unwrap();
    let plain = workspace
        .policy_text(&private, &Options::default())
        .unwrap();
    let compiler = workspace
        .policy_text(
            &private,
            &Options {
                compiler: true,
                ..Options::default()
            },
        )
        .unwrap();
    for service in [
        "com.apple.coreservices.launchservicesd",
        "com.apple.CARenderServer",
        "com.apple.windowmanager.server",
        "com.apple.tccd.system",
    ] {
        assert!(gui.contains(&format!("(global-name \"{service}\")")));
        assert!(!plain.contains(service) && !compiler.contains(service));
    }
    assert!(gui.contains("(allow mach-register (local-name \"com.apple.axserver\"))"));
    assert!(gui.contains("(deny appleevent-send)"));
    for absent in [
        "(global-name \"com.apple.axserver\")",
        "com.apple.coreservices.appleevents",
        "com.apple.hiservices-xpcservice",
        "(allow process-info-setcontrol",
        "(allow process-fork)",
    ] {
        assert!(!gui.contains(absent), "{absent}");
    }
}

#[test]
fn test_loopback_capability_is_listener_bound_not_a_port_list_or_receipt() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    let private = workspace.root().join(".earendel-tmp/test");
    let loopback = Options {
        loopback: true,
        ..Options::default()
    };
    assert!(!workspace
        .policy_text(&private, &loopback)
        .unwrap()
        .contains("network-"));
    // `_lease_loopback_listener(ipv6=11434)`: the Rust argument is a bool; the JSON boundary
    // refuses anything else with invalid_loopback_lease (helper binary).
    let lease = workspace.lease_loopback_listener(false).unwrap();
    assert!(lease.fileno() >= 0);
    let (address, port) = lease.endpoint();
    assert_eq!(address, "127.0.0.1");
    assert!(port > 0);
    let policy = workspace.policy_text(&private, &loopback).unwrap();
    assert!(policy.contains(&format!("localhost:{port}")));
    assert!(!policy.contains("localhost:*"));
    assert!(!workspace
        .policy_text(&private, &Options::default())
        .unwrap()
        .contains("network-"));
    // The guard holds the other family on the same port.
    let alternate =
        socket2::Socket::new(socket2::Domain::IPV6, socket2::Type::STREAM, None).unwrap();
    alternate.set_only_v6(true).unwrap();
    assert!(alternate
        .bind(&std::net::SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port)).into())
        .is_err());
    // Another workspace never sees this lease (Python had to insert it into the other's dict;
    // in Rust the lease belongs to its workspace's state), and releasing it closes nothing here.
    let other = open(&temp.0.join("other"));
    assert!(!other
        .policy_text(&private, &loopback)
        .unwrap()
        .contains("network-"));
    other.release_loopback_leases();
    assert!(lease.fileno() >= 0);
    lease.close_listener_only();
    // A closed/reused FD must not revive an old capability.
    let replacement = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    assert!(!workspace
        .policy_text(&private, &loopback)
        .unwrap()
        .contains("network-"));
    drop(replacement);
    lease.close();
    let next_lease = workspace.lease_loopback_listener(false).unwrap();
    let event = Event::new();
    {
        let mut shared = workspace.shared();
        shared.running = true;
        shared.lease_cancel = Some(event.clone());
    }
    lease.close(); // A delayed old cleanup must not cancel a new run.
    assert!(!event.is_set());
    assert_eq!(workspace.lease_snapshot().len(), 1);
    {
        let mut shared = workspace.shared();
        shared.running = false;
        shared.lease_cancel = None;
    }
    next_lease.close();
}

// ---------------------------------------------------------------------------- ClosedAdmission

#[test]
fn test_unknown_profile_arguments_platform_and_missing_tools_fail_closed() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    // `([], 1)` and `('rust_build', True)` arrive as a non-string profile / NaN timeout at the
    // JSON boundary; the typed equivalents:
    for (profile, timeout) in [
        // Job-level checks have wire names but cannot run as sandbox commands.
        ("check_web", 1.0),
        ("check_static_file", 1.0),
        ("recipe", 1.0),
        ("sqlite_migrate", 1.0),
        ("sh", 1.0),
        ("", 1.0),
        ("rust_build", f64::NAN),
        ("rust_build", 0.0),
        // A limit over 600 s is valid since the founder decision of 2026-11-29 (no wall-clock ceiling;
        // the idle stop ends a dead run): the old 601 s case pinned that ceiling. A negative one is not.
        ("rust_build", -1.0),
    ] {
        let value = workspace.run(profile, "", None, timeout).unwrap();
        assert!(!value.ok);
        assert_eq!(value.reason.as_deref(), Some("invalid_profile_or_timeout"));
    }
    // `platform.system() != 'Darwin'`: this crate is macOS only; the same answer comes from a
    // host without sandbox-exec.
    let saved = workspace.tools.sandbox_exec.take();
    assert_eq!(
        workspace.admission().unwrap()["reason"],
        "sandbox_unavailable"
    );
    workspace.tools.sandbox_exec = saved;
    workspace.write_file("main.js", "1+1").unwrap();
    workspace.tools.node = None;
    assert_eq!(
        workspace
            .run("node_check", "", None, 120.0)
            .unwrap()
            .reason
            .as_deref(),
        Some("missing_node")
    );
}

#[test]
fn test_failed_probe_never_executes_source_and_recovers() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    workspace
        .write_file("main.py", "raise RuntimeError(\"must not execute\")")
        .unwrap();
    {
        let mut hooks = workspace.hooks.lock().unwrap();
        hooks.probe = Some(false);
        hooks.execute_calls = 0;
    }
    let value = workspace.run("python_check", "", None, 120.0).unwrap();
    assert_eq!(value.reason.as_deref(), Some("sandbox_probe_failed"));
    assert_eq!(workspace.hooks.lock().unwrap().execute_calls, 0);
    assert!(!workspace.running());
}

#[test]
fn test_probe_cache_is_bound_to_all_actual_lease_fds_and_identity() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    let private = workspace.root().join(".earendel-tmp/cache");
    std::fs::create_dir(&private).unwrap();
    {
        let mut hooks = workspace.hooks.lock().unwrap();
        hooks.execute_calls = 0;
        hooks.execute = Some(Box::new(|_argv: &[String]| Outcome {
            ok: true,
            stdout: "{\"read\":true,\"write\":true,\"external\":true}\nFORK_DENIED\n".into(),
            ..Outcome::default()
        }));
    }
    let calls = |w: &Workspace| w.hooks.lock().unwrap().execute_calls;
    let key = |w: &Workspace| w.shared().probe_cache.iter().next().cloned().unwrap();
    let first = workspace.lease_loopback_listener(false).unwrap();
    assert!(workspace
        .probe(&private, true, false, false, false)
        .unwrap());
    let first_key = key(&workspace);
    assert_eq!(first_key.4, workspace.lease_snapshot());
    assert!(workspace
        .probe(&private, true, false, false, false)
        .unwrap());
    assert_eq!(calls(&workspace), 1);
    first.close_listener_only();
    assert!(workspace
        .probe(&private, true, false, false, false)
        .unwrap());
    assert_eq!(calls(&workspace), 2);
    first.close();
    assert_eq!(workspace.probe_cache_len(), 0);
    let second = workspace.lease_loopback_listener(false).unwrap();
    assert!(workspace
        .probe(&private, true, false, false, false)
        .unwrap());
    assert_eq!(calls(&workspace), 3);
    assert_ne!(key(&workspace), first_key);
    let third = workspace.lease_loopback_listener(true).unwrap();
    assert!(workspace
        .probe(&private, true, false, false, false)
        .unwrap());
    assert_eq!(calls(&workspace), 4);
    assert_eq!(key(&workspace).4.len(), 2);
    third.close();
    assert!(workspace
        .probe(&private, true, false, false, false)
        .unwrap());
    assert_eq!(calls(&workspace), 5);
    assert_eq!(key(&workspace).4.len(), 1);
    second.close();
}

// ------------------------------------------------------------------------------ HostExecution

#[test]
fn cargo_builds_and_tests_a_std_only_package_and_refuses_one_that_runs_other_code() {
    // Coordinator, 2026-11-25: cargo offline, its own CARGO_HOME, only for a package with no
    // dependencies and no build.rs. The setsid half is tests/exec.rs::compiler_setcontrol_does_not_block_setsid.
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    // No Cargo.toml: refused.
    let result = workspace.run("cargo_build", "", None, 120.0).unwrap();
    assert_eq!(result.reason.as_deref(), Some("cargo_disabled_untrusted_build_scripts"), "{result:?}");
    workspace.write_file("Cargo.toml", "[package]\nname = \"conta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n").unwrap();
    workspace.write_file("src/main.rs", "fn double(x: i32) -> i32 { x * 2 }\nfn main() { println!(\"{}\", double(21)); }\n#[cfg(test)]\nmod tests { use super::*; #[test] fn doubles() { assert_eq!(double(2), 4); } }\n").unwrap();
    workspace.write_file("tests/cli.rs", "#[test]\nfn runs() { assert_eq!(1 + 1, 2); }\n").unwrap();
    let built = workspace.run("cargo_build", "", None, 300.0).unwrap();
    assert!(built.ok, "{built:?}");
    let output = std::process::Command::new(temp.0.join("project/build/app")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");
    let tested = workspace.run("cargo_test", "", None, 300.0).unwrap();
    assert!(tested.ok, "{tested:?}");
    assert!(!temp.0.join("project/Cargo.lock").exists(), "the project folder is not changed");
    // A dependency, a build script or a .cargo config: refused, nothing runs.
    for (path, text) in [("Cargo.toml", "[package]\nname = \"conta\"\nversion = \"0.1.0\"\n\n[dependencies]\nlocale = { path = \"../locale\" }\n"),
                         ("build.rs", "fn main() {}\n")] {
        let mut other = open(&temp.0.join(format!("other-{}", path.replace('.', "-"))));
        other.write_file("Cargo.toml", "[package]\nname = \"x\"\nversion = \"0.1.0\"\n").unwrap();
        other.write_file("src/main.rs", "fn main() {}\n").unwrap();
        other.write_file(path, text).unwrap();
        for profile in ["cargo_build", "cargo_test"] {
            let result = other.run(profile, "", None, 120.0).unwrap();
            assert_eq!(result.reason.as_deref(), Some("cargo_disabled_untrusted_build_scripts"), "{path} {profile}: {result:?}");
        }
    }
}

/// A debug executable can be larger than the project download. The check still reports Cargo's
/// exit status and the download still contains the sources from which it was built.
#[test]
fn cargo_build_keeps_an_oversized_executable_local_and_exports_the_project() {
    let temp = Temp::new();
    let project = temp.0.join("project");
    let mut workspace = open(&project);
    workspace.set_terminal(crate::terminal::Terminal::Open);
    workspace.write_file("Cargo.toml", "[package]\nname = \"large-bin\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    workspace.write_file("src/main.rs", "fn main() { println!(\"small\"); }").unwrap();
    let small = workspace.run("cargo_build", "", None, 120.0).unwrap();
    assert!(small.ok && workspace.verified_rows().iter().any(|r| r.path == "build/app"), "{small:?}");
    // Model an external rebuild without a guarded write invalidating the old build/app for us.
    std::fs::write(project.join("src/main.rs"), "static DATA: [u8; 65 << 20] = [7; 65 << 20]; fn main() { println!(\"{}\", std::hint::black_box(&DATA)[0]); }").unwrap();
    let built = workspace.run("cargo_build", "", None, 120.0).unwrap();
    assert!(built.ok && built.exit_code == Some(0), "{built:?}");
    let binary = "target/debug/large-bin";
    assert!(project.join(binary).metadata().unwrap().len() > crate::MAX_ARCHIVE_BYTES as u64);
    assert_eq!(std::process::Command::new(project.join(binary)).output().unwrap().stdout, b"7\n");
    assert_eq!(built.to_json()["local_executable"], binary);
    assert!(!project.join("build/app").exists(), "a shell must not run the previous build");
    let paths: Vec<_> = zip_rows(&workspace.export_zip().unwrap()).into_iter().map(|(p, _, _)| p).collect();
    assert_eq!(paths, ["Cargo.lock", "Cargo.toml", "src/main.rs"]);
    assert_eq!(code(workspace.package_app("Large")), "unverified_artifact");
    let limit = workspace.source_file_limit();
    assert_eq!(code(workspace.write_file("oversized.rs", &"x".repeat(limit + 1))), "file_too_large");
    assert!(!project.join("oversized.rs").exists());
}

#[test]
fn build_export_budget_reserves_space_for_zip_members_and_headers() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    workspace.write_file("main.rs", "fn main() {}").unwrap();
    let max_archive = 4096;
    workspace.hooks.lock().unwrap().limits = Some((MAX_FILES, crate::workspace::MAX_SOURCE_BYTES, max_archive));
    let sources = workspace.sources().unwrap();
    let budget = workspace.build_export_budget(&sources);
    assert!(budget > 0 && budget < max_archive - sources[0].bytes as usize);
    let mut zip = crate::artifacts::ZipWriter::default();
    zip.add("main.rs", b"fn main() {}", 0o644).unwrap();
    let mut random = 1u32;
    let binary: Vec<u8> = (0..budget).map(|_| {
        random = random.wrapping_mul(1664525).wrapping_add(1013904223);
        (random >> 24) as u8
    }).collect();
    zip.add("build/app", &binary, 0o755).unwrap();
    assert!(zip.finish().len() <= max_archive);
}

/// ambiente-offline, 2026-11-25: dependencies come from the curated mirror only. macroquad and rand
/// from it build with the network denied; a crate it lacks fails with cargo's own «no matching
/// package». Skipped where the mirror is not installed.
#[test]
fn cargo_takes_dependencies_from_the_offline_mirror_only() {
    if crate::toolchains::offline_packages().is_none() {
        eprintln!("no offline mirror here: skipped");
        return;
    }
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("gioco"));
    workspace.write_file("Cargo.toml", "[package]\nname = \"gioco\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nmacroquad = \"0.4.16\"\nrand = \"0.8\"\n").unwrap();
    workspace.write_file("src/main.rs", "use macroquad::prelude::*;\n#[macroquad::main(\"Gioco\")]\nasync fn main() {\n    let _r: u8 = ::rand::random();\n    if std::env::args().any(|a| a == \"--check\") { println!(\"ok\"); return; }\n    loop { clear_background(BLACK); next_frame().await }\n}\n").unwrap();
    let built = workspace.run("cargo_build", "", None, 600.0).unwrap();
    assert!(built.ok, "{built:?}");
    assert!(temp.0.join("gioco/build/app").is_file());
    let mut other = open(&temp.0.join("altro"));
    other.write_file("Cargo.toml", "[package]\nname = \"altro\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nggez = \"0.9\"\n").unwrap();
    other.write_file("src/main.rs", "fn main() {}\n").unwrap();
    let failed = other.run("cargo_build", "", None, 300.0).unwrap();
    assert!(!failed.ok && failed.stderr.contains("no matching package named `ggez`"), "{failed:?}");
}

/// Build 22, m3: the model wrote src/main.rs and rust_build (no path) said file_not_found. The entry of
/// a Cargo-style layout is found; cargo_build in the real sandbox builds the same project.
#[test]
fn rust_build_finds_src_main_rs_and_cargo_builds_the_same_layout() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("vocali"));
    workspace.write_file("Cargo.toml", "[package]\nname = \"vocali\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    workspace.write_file("src/main.rs", "fn main() { println!(\"5/4\"); }\n").unwrap();
    let built = workspace.run("rust_build", "", None, 300.0).unwrap();
    assert!(built.ok, "{built:?}");
    let cargo = workspace.run("cargo_build", "", None, 300.0).unwrap();
    assert!(cargo.ok, "{cargo:?}");
    let output = std::process::Command::new(temp.0.join("vocali/build/app")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "5/4");
}

/// collaudo-app, build 23: a Cargo.toml beside a root main.rs (no src/) never went through cargo. Its
/// root main.rs is the package's binary.
#[test]
fn cargo_builds_a_package_whose_source_is_a_root_main_rs() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("quadrato"));
    workspace.write_file("Cargo.toml", "[package]\nname = \"quadrato\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    workspace.write_file("main.rs", "fn main() { println!(\"su\"); }\n").unwrap();
    let built = workspace.run("cargo_build", "", None, 300.0).unwrap();
    assert!(built.ok, "{built:?}");
    let output = std::process::Command::new(temp.0.join("quadrato/build/app")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "su");
}

#[test]
fn a_cargo_manifest_with_any_dependency_or_build_code_is_refused() {
    use crate::runs::cargo_refusal;
    let ok = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n\n[dev-dependencies]\n[[bin]]\nname = \"a\"\n";
    assert_eq!(cargo_refusal(&["Cargo.toml", "src/main.rs"], Some(ok)), None);
    // Registry requirements are allowed (resolved from the mirror).
    for manifest in ["[dependencies]\nrand = \"0.8\"\n", "[dependencies]\nbevy = { version = \"0.15\", default-features = false, features = [\"2d\"] }\n", "[dev-dependencies]\napprox = \"0.5\"\n"] {
        assert_eq!(cargo_refusal(&["Cargo.toml"], Some(manifest)), None, "{manifest}");
    }
    for manifest in ["[dependencies]\nx = { git = \"https://example.org/x\" }\n", "[dev-dependencies]\nx = { path = \"../x\" }\n", "[build-dependencies]\ncc = \"1\"\n",
                     "[target.'cfg(unix)'.dependencies]\nlibc = \"0.2\"\n", "[dependencies.serde]\nversion = \"1\"\n",
                     "[package]\nname = \"a\"\nbuild = \"gen.rs\"\n", "[lib]\nproc-macro = true\n", "[workspace]\nmembers = [\"b\"]\n",
                     "[patch.crates-io]\nx = { path = \"x\" }\n", "[package]\nlinks = \"z\"\n"] {
        assert!(cargo_refusal(&["Cargo.toml"], Some(manifest)).is_some(), "{manifest}");
    }
    assert_eq!(cargo_refusal(&["Cargo.toml", "build.rs"], Some(ok)), Some("build_script"));
    assert_eq!(cargo_refusal(&["Cargo.toml", ".cargo/config.toml"], Some(ok)), Some("cargo_config"));
    assert_eq!(cargo_refusal(&["src/main.rs"], None), Some("no_cargo_toml"));
}

fn built(workspace: &mut Workspace, source: &str) -> Report {
    workspace.write_file("main.rs", source).unwrap();
    let result = workspace.run("rust_build", "", None, 120.0).unwrap();
    assert!(result.ok, "{result:?}");
    result
}

fn launch_gui_without_execution(workspace: &mut Workspace) -> Report {
    {
        let mut hooks = workspace.hooks.lock().unwrap();
        hooks.execute_calls = 0;
        hooks.probe = Some(true);
    }
    let result = workspace.run("launch_gui", "", None, 120.0).unwrap();
    let mut hooks = workspace.hooks.lock().unwrap();
    assert_eq!(hooks.execute_calls, 0, "{result:?}");
    hooks.probe = None;
    result
}

#[test]
fn test_actual_rust_compile_test_launch_package_zip_and_tamper() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !rustc_available(&workspace) {
        return;
    }
    let root = workspace.root().to_path_buf();
    built(
        &mut workspace,
        "fn main(){println!(\"real executable\");}\n",
    );
    let launched = workspace.run("launch_cli", "", None, 120.0).unwrap();
    assert!(
        launched.ok && launched.stdout.contains("real executable"),
        "{launched:?}"
    );
    let packaged = workspace.package_app("Progetto").unwrap();
    assert!(packaged.bytes > 10000);
    assert_eq!(workspace.package_app("Progetto").unwrap(), packaged);
    assert_eq!(
        workspace.commands_for("launch_gui", "").unwrap().0,
        vec![vec![root
            .join(&packaged.executable)
            .to_string_lossy()
            .into_owned()]]
    );
    let entries = zip_entries(&workspace.export_zip().unwrap());
    let mode = |name: &str| {
        entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, m)| m & 0o777)
    };
    assert_eq!(mode(&packaged.executable), Some(0o755));
    assert_eq!(mode("build/Progetto.app/Contents/Info.plist"), Some(0o644));
    assert_eq!(
        mode("build/Progetto.app/Contents/_CodeSignature/CodeResources"),
        Some(0o644)
    );
    let extra = root.join("build/Progetto.app/Contents/unverified");
    std::fs::write(&extra, "unverified").unwrap();
    assert_eq!(
        code(workspace.package_app("Progetto")),
        "unverified_app_content"
    );
    std::fs::remove_file(&extra).unwrap();
    let info = root.join("build/Progetto.app/Contents/Info.plist");
    let previous = std::fs::read(&info).unwrap();
    std::fs::write(&info, "changed").unwrap();
    let result = launch_gui_without_execution(&mut workspace);
    assert!(!result.ok);
    assert_eq!(result.reason.as_deref(), Some("artifact_changed"));
    std::fs::write(&info, previous).unwrap();
    std::fs::write(root.join(&packaged.executable), "changed").unwrap();
    assert_eq!(code(workspace.export_zip()), "artifact_changed");
}

#[test]
fn test_bundle_seal_tamper_modes_extras_and_stale_build_are_denied_before_launch() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !rustc_available(&workspace) {
        return;
    }
    let root = workspace.root().to_path_buf();
    built(&mut workspace, "fn main(){}");
    let package = workspace.package_app("Progetto").unwrap();
    for row in &package.files {
        let path = root.join(&row.path);
        let before = std::fs::read(&path).unwrap();
        std::fs::write(&path, "tampered").unwrap();
        assert_eq!(
            launch_gui_without_execution(&mut workspace)
                .reason
                .as_deref(),
            Some("artifact_changed")
        );
        assert_eq!(code(workspace.package_app("Progetto")), "artifact_changed");
        std::fs::write(&path, before).unwrap();
        let original = std::fs::metadata(&path).unwrap().permissions();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o777))
            .unwrap();
        assert_eq!(
            code(workspace.commands_for("launch_gui", "")),
            "artifact_changed"
        );
        std::fs::set_permissions(&path, original).unwrap();
    }
    let extra = root
        .join(&package.path)
        .join("Contents/_CodeSignature/unverified");
    std::fs::write(&extra, "unverified").unwrap();
    assert_eq!(
        code(workspace.commands_for("launch_gui", "")),
        "unverified_app_content"
    );
    std::fs::remove_file(&extra).unwrap();
    built(&mut workspace, "fn main(){println!(\"new build\");}");
    assert!(!workspace
        .artifacts()
        .unwrap()
        .iter()
        .any(|row| row.path.contains(".app/")));
    let stale = code(workspace.commands_for("launch_gui", ""));
    assert!(
        stale == "unverified_artifact" || stale == "stale_app_bundle",
        "{stale}"
    );
    let updated = workspace.package_app("Progetto").unwrap();
    assert_ne!(package.sha256, updated.sha256);
    built(&mut workspace, "fn main(){println!(\"third build\");}");
    let resources = root
        .join(&package.path)
        .join("Contents/_CodeSignature/CodeResources");
    std::fs::write(&resources, "retired seal tampered").unwrap();
    assert_eq!(code(workspace.package_app("Progetto")), "artifact_changed");
    assert_eq!(std::fs::read(&resources).unwrap(), b"retired seal tampered");
}

#[test]
fn test_failed_signing_or_verification_keeps_previous_sealed_bundle() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !rustc_available(&workspace) {
        return;
    }
    built(&mut workspace, "fn main(){}");
    let package = workspace.package_app("Progetto").unwrap();
    let previous = workspace.artifacts().unwrap();
    for failing_call in [1usize, 2] {
        let calls = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
        let seen = calls.clone();
        workspace.hooks.lock().unwrap().host = Some(Box::new(move |argv: &[&str]| {
            assert_eq!(argv[0], "/usr/bin/codesign");
            let mut seen = seen.lock().unwrap();
            seen.push(argv.iter().map(|a| (*a).to_owned()).collect());
            (seen.len() == failing_call).then_some(1)
        }));
        assert_eq!(
            code(workspace.package_app("Progetto")),
            "app_signing_failed"
        );
        workspace.hooks.lock().unwrap().host = None;
        assert_eq!(workspace.artifacts().unwrap(), previous);
        assert_eq!(calls.lock().unwrap().len(), failing_call);
    }
    assert_eq!(workspace.package_app("Progetto").unwrap(), package);
}

#[test]
fn test_receipt_schema_paths_links_and_persistence_failure_are_closed() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !rustc_available(&workspace) {
        return;
    }
    let root = workspace.root().to_path_buf();
    built(&mut workspace, "fn main(){}");
    let old = workspace.package_app("Progetto").unwrap();
    let receipt = root.join(".earendel/app-seals.json");
    let original = std::fs::read(&receipt).unwrap();
    let data: serde_json::Value = serde_json::from_slice(&original).unwrap();
    let mut mutations: Vec<Vec<u8>> = vec![b"not json".to_vec(), vec![b'x'; MAX_FILE_BYTES + 1]];
    for change in [
        "root", "path", "mode", "count", "sha", "marker", "bool", "extra",
    ] {
        let mut value = data.clone();
        match change {
            "root" => value["root"] = format!("{}/..", root.display()).into(),
            "path" => value["files"][0]["path"] = "../outside".into(),
            "mode" => value["files"][0]["mode"] = 0o777.into(),
            "count" => {
                let files = value["files"].as_array().unwrap().clone();
                value["files"] = serde_json::Value::Array(
                    files
                        .iter()
                        .cycle()
                        .take(files.len() * MAX_FILES)
                        .cloned()
                        .collect(),
                );
            }
            "sha" => value["files"][0]["sha256"] = "g".repeat(64).into(),
            "marker" => value["packaged"]["path"] = "build/Other.app".into(),
            "bool" => value["files"][0]["bytes"] = true.into(),
            _ => value["extra"] = "ignored?".into(),
        }
        mutations.push(serde_json::to_vec(&value).unwrap());
    }
    let config = HostConfig {
        python: python(),
        support_dir: None,
    };
    for content in mutations {
        std::fs::write(&receipt, &content).unwrap();
        assert_eq!(code(Workspace::new(&root, &config)), "invalid_app_receipt");
    }
    std::fs::remove_file(&receipt).unwrap();
    let outside = temp.0.join("receipt");
    std::fs::write(&outside, &original).unwrap();
    std::os::unix::fs::symlink(&outside, &receipt).unwrap();
    assert_eq!(code(Workspace::new(&root, &config)), "invalid_app_receipt");
    std::fs::remove_file(&receipt).unwrap();
    std::fs::hard_link(&outside, &receipt).unwrap();
    assert_eq!(code(Workspace::new(&root, &config)), "invalid_app_receipt");
    std::fs::remove_file(&receipt).unwrap();
    std::fs::write(&receipt, &original).unwrap();
    let mut reopened = Workspace::new(&root, &config).unwrap();
    built(&mut reopened, "fn main(){println!(\"changed\");}");
    let snapshot = |files: &[crate::workspace::Row]| -> Vec<Vec<u8>> {
        files
            .iter()
            .map(|row| std::fs::read(root.join(&row.path)).unwrap())
            .collect()
    };
    let before = snapshot(&old.files);
    reopened.hooks.lock().unwrap().atomic_fails = Some(Box::new(|relative: &str| {
        relative == ".earendel/app-seals.json"
    }));
    assert_eq!(code(reopened.package_app("Progetto")), "app_signing_failed");
    reopened.hooks.lock().unwrap().atomic_fails = None;
    assert_eq!(std::fs::read(&receipt).unwrap(), original);
    assert_eq!(snapshot(&old.files), before);
    // A later failed promotion restores both the protected receipt and old bundle.
    reopened.hooks.lock().unwrap().rename_fails = Some(Box::new(|source: &Path| {
        source.file_name().is_some_and(|n| n == "Progetto.app")
            && source
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|n| n.to_string_lossy().starts_with("package-"))
    }));
    assert_eq!(code(reopened.package_app("Progetto")), "app_signing_failed");
    reopened.hooks.lock().unwrap().rename_fails = None;
    assert_eq!(std::fs::read(&receipt).unwrap(), original);
    assert_eq!(snapshot(&old.files), before);
    assert_eq!(
        reopened
            .verified_rows()
            .iter()
            .map(|r| r.path.clone())
            .collect::<Vec<_>>(),
        vec!["build/app".to_owned()]
    );
    assert_eq!(
        std::fs::read_dir(root.join(".earendel-tmp"))
            .unwrap()
            .count(),
        0
    );
    std::fs::write(&receipt, "{}").unwrap();
    assert_eq!(
        code(reopened.package_app("Progetto")),
        "app_receipt_changed"
    );
}

/// Python wraps `asyncio.create_subprocess_exec` to learn the compiler's pid. Here the compiler
/// is found by its arguments (the workspace's main.rs) among the user's processes.
#[test]
fn test_stop_observed_real_rustc_group_then_first_build_test_export_succeeds() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !rustc_available(&workspace) {
        return;
    }
    let functions: String = (0..1000)
        .map(|i| {
            format!("#[inline(never)]fn f{i}(v:u64)->u64{{v.rotate_left(7).wrapping_add({i})}}\n")
        })
        .collect();
    let calls: String = (0..1000).map(|i| format!("v=f{i}(v);")).collect();
    let heavy = format!("{functions}fn main(){{let mut v=1u64;{calls}println!(\"{{}}\",v);}}");
    assert!(heavy.len() < MAX_FILE_BYTES);
    workspace.write_file("main.rs", &heavy).unwrap();
    assert_eq!(workspace.admission().unwrap()["ok"], true);
    let shared_root = workspace.root().to_string_lossy().into_owned();
    let rustc_path = workspace.tools.rustc.clone().unwrap();
    let cancel = Event::new();
    let shared = Arc::new(Mutex::new(workspace));
    let runner = {
        let (shared, cancel) = (shared.clone(), cancel.clone());
        std::thread::spawn(move || {
            shared
                .lock()
                .unwrap()
                .run("rust_build", "", Some(&cancel), 30.0)
                .unwrap()
        })
    };
    // libproc (as the sweep reads it): a process whose current directory is the workspace and
    // whose program is rustc; fast enough to see it while it compiles.
    let root = shared_root;
    let rustc = rustc_path;
    let mut observed: Option<(i32, i32)> = None;
    let deadline = Instant::now() + Duration::from_secs(20);
    while observed.is_none() && Instant::now() < deadline && !runner.is_finished() {
        if let Some(directories) = crate::sweep::working_directories() {
            for (pid, cwd) in directories.rows() {
                if *cwd == root
                    && crate::ffi::program_path(*pid)
                        .is_some_and(|p| String::from_utf8_lossy(&p) == rustc)
                {
                    let pgid = rustix::process::getpgid(rustix::process::Pid::from_raw(*pid))
                        .map(|p| p.as_raw_nonzero().get())
                        .unwrap_or(0);
                    observed = Some((*pid, pgid));
                }
            }
        }
    }
    let (pid, pgid) = observed.expect("real rustc process must be observed before Stop");
    // sandbox-exec execs rustc in place: the compiler leads the run's own process group.
    assert_eq!(pid, pgid);
    cancel.set();
    let result = runner.join().unwrap();
    assert!(result.cancelled, "{result:?}");
    assert!(
        rustix::process::test_kill_process(rustix::process::Pid::from_raw(pid).unwrap()).is_err()
    );
    let mut workspace = Arc::try_unwrap(shared).ok().unwrap().into_inner().unwrap();
    workspace
        .write_file(
            "main.rs",
            "fn main(){println!(\"after stop\");}\n#[test] fn t(){}\n",
        )
        .unwrap();
    assert!(workspace.run("rust_build", "", None, 120.0).unwrap().ok);
    assert!(workspace.run("rust_test", "", None, 120.0).unwrap().ok);
    assert!(!workspace.export_zip().unwrap().is_empty());
    assert_eq!(
        std::fs::read_dir(workspace.root().join(".earendel-tmp"))
            .unwrap()
            .count(),
        0
    );
}

/// The sandboxed program talks to the host's own listener through the lease and is denied any
/// other port (the Python test accepts on `lease.listener` from its own thread).
#[test]
fn test_host_leased_api_only_python_and_node_ipv4_ipv6() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    for ipv6 in [false, true] {
        let address = if ipv6 { "::1" } else { "127.0.0.1" };
        let family = if ipv6 {
            "socket.AF_INET6"
        } else {
            "socket.AF_INET"
        };
        let foreign = std::net::TcpListener::bind((address, 0)).unwrap();
        let foreign_port = foreign.local_addr().unwrap().port();
        make_test_source(&mut workspace, &format!(
            "import socket,errno\ns=socket.socket({family})\nself.addCleanup(s.close)\nwith self.assertRaises(OSError) as e: s.connect(({address:?},{foreign_port}))\nself.assertIn(e.exception.errno,(errno.EPERM,errno.EACCES))"
        ));
        assert!(workspace.run("python_test", "", None, 120.0).unwrap().ok);
        let lease = workspace.lease_loopback_listener(ipv6).unwrap();
        let port = lease.endpoint().1;
        let serving = lease.clone();
        let server = std::thread::spawn(move || {
            serving
                .with_listener(|listener| {
                    listener.set_read_timeout(Some(Duration::from_secs(6))).ok();
                    let (connection, _) = listener.accept().ok()?;
                    let mut stream: std::net::TcpStream = connection.into();
                    stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
                    let mut buffer = [0u8; 64];
                    let count = stream.read(&mut buffer).ok()?;
                    std::io::Write::write_all(&mut stream, b"OWNED_API_OK").ok()?;
                    Some(buffer[..count].to_vec())
                })
                .flatten()
        });
        make_test_source(&mut workspace, &format!(
            "import socket,errno\ns=socket.socket({family})\nself.addCleanup(s.close)\ns.settimeout(3); s.connect(({address:?},{port})); s.sendall(b\"request\"); self.assertEqual(s.recv(64),b\"OWNED_API_OK\")\nother=socket.socket({family}); self.addCleanup(other.close)\nwith self.assertRaises(OSError) as e: other.connect(({address:?},{foreign_port}))\nself.assertIn(e.exception.errno,(errno.EPERM,errno.EACCES))"
        ));
        let result = workspace.run("python_test", "", None, 120.0).unwrap();
        let received = server.join().unwrap();
        assert!(result.ok, "{result:?}");
        assert_eq!(received.as_deref(), Some(&b"request"[..]));
        assert_eq!(lease.fileno(), -1);
        assert!(workspace.lease_snapshot().is_empty());
        assert_eq!(workspace.probe_cache_len(), 0);
        drop(foreign);
    }
}

// ------------------------------------------------------- tests/test_developer_check_identity.py

fn never_execute(workspace: &Workspace) {
    workspace.hooks.lock().unwrap().execute = Some(Box::new(|argv: &[String]| {
        panic!("identity never executes: {argv:?}")
    }));
}

#[test]
fn test_rust_check_identity_uses_entire_admitted_command_sequence() {
    use crate::runs::Identity;
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    for path in ["main.rs", "other.rs"] {
        workspace.write_file(path, "fn main() {}\n").unwrap();
    }
    workspace.tools.rustc = Some("/fixture/rustc".into());
    workspace.tools.clang = Some("/fixture/clang".into());
    workspace.sdk = Some("/fixture/sdk".into());
    never_execute(&workspace);
    for profile in ["rust_build", "rust_test"] {
        let (commands, _) = workspace.commands_for(profile, "").unwrap();
        let identity = workspace.check_identity(profile, "");
        assert_eq!(identity, Identity::Rust(profile.into(), commands));
        assert_eq!(identity, workspace.check_identity(profile, "main.rs"));
        assert_ne!(identity, workspace.check_identity(profile, "other.rs"));
    }
    assert_ne!(
        workspace.check_identity("rust_build", ""),
        workspace.check_identity("rust_test", "main.rs")
    );
    let (test_commands, _) = workspace.commands_for("rust_test", "").unwrap();
    assert_eq!(test_commands.len(), 2);
    assert_eq!(
        test_commands[1],
        vec![workspace
            .root()
            .join("build/tests")
            .to_string_lossy()
            .into_owned()]
    );
    workspace.check_identity("rust_test", "");
    assert!(!workspace.running());
    assert!(workspace.verified_rows().is_empty());
}

#[test]
fn test_read_only_identity_retains_sources_and_workspace_state() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    workspace.node_isolation_supported = true;
    workspace.tools.node = Some("/fixture/node".into());
    workspace.write_file("a.test.mjs", "// source\n").unwrap();
    let before_files = workspace.list_files().unwrap();
    let before = (
        workspace.verified_rows(),
        workspace.packaged_app().cloned(),
        workspace.running(),
        workspace.has_api_sessions(),
    );
    never_execute(&workspace);
    workspace.check_identity("node_test", "");
    workspace.check_identity("node_test", "a.test.mjs");
    assert_eq!(workspace.list_files().unwrap(), before_files);
    assert_eq!(
        (
            workspace.verified_rows(),
            workspace.packaged_app().cloned(),
            workspace.running(),
            workspace.has_api_sessions()
        ),
        before
    );
}

/// D10 (security review L2): a leftover that swaps the sealed bundle for another ad-hoc signed
/// one while the host copies it must never get its bundle onto the person's Desktop. Python's
/// `ditto` by path (and the port before D10) copies whatever the path names at that moment, and
/// `codesign --verify` accepts any validly signed bundle; the copy now comes from the verified
/// bytes.
#[test]
fn d10_copy_app_to_copies_the_sealed_bytes_only() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !rustc_available(&workspace) {
        return;
    }
    let root = workspace.root().to_path_buf();
    built(&mut workspace, "fn main(){println!(\"sealed\");}\n");
    let packaged = workspace.package_app("Progetto").unwrap();
    let sealed = std::fs::read(root.join(&packaged.executable)).unwrap();
    // The impostor: the same bundle with another program, re-signed ad hoc (valid signature).
    let app = root.join("build/Progetto.app");
    let evil = root.join("build/evil.app");
    assert!(std::process::Command::new("/usr/bin/ditto")
        .arg(&app)
        .arg(&evil)
        .status()
        .unwrap()
        .success());
    std::fs::copy("/bin/echo", evil.join("Contents/MacOS/Progetto")).unwrap();
    assert!(std::process::Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(&evil)
        .output()
        .unwrap()
        .status
        .success());
    let impostor = std::fs::read(evil.join("Contents/MacOS/Progetto")).unwrap();
    assert_ne!(impostor, sealed);
    let desktop = temp.0.join("Desktop");
    std::fs::create_dir(&desktop).unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let attacker = {
        let (stop, app, evil) = (stop.clone(), app.clone(), evil.clone());
        std::thread::spawn(move || {
            let real = app.with_extension("real");
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if std::fs::rename(&app, &real).is_ok() {
                    let _ = std::fs::rename(&evil, &app);
                    std::thread::sleep(Duration::from_millis(15));
                    let _ = std::fs::rename(&app, &evil);
                    let _ = std::fs::rename(&real, &app);
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        })
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    let (mut copies, mut impostors) = (0, 0);
    while Instant::now() < deadline && copies < 25 {
        let Ok(copied) = workspace.copy_app_to(&desktop, "Copia") else {
            continue;
        };
        copies += 1;
        if std::fs::read(copied.join("Contents/MacOS/Progetto")).unwrap() != sealed {
            impostors += 1;
        }
        std::fs::remove_dir_all(&copied).unwrap();
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    attacker.join().unwrap();
    assert_eq!(
        impostors, 0,
        "{impostors} of {copies} copies were the impostor bundle"
    );
    assert!(copies >= 5, "{copies}");
    assert!(std::fs::read_dir(root.join(".earendel"))
        .unwrap()
        .all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("app-copy-")));
}

// Environment gaps (main 613fd807): delete_file, read_output, probe_lines and the shell's `sh`.

#[test]
fn test_delete_removes_one_source_only_and_can_be_rolled_back() {
    let temp = Temp::new();
    let root = temp.0.join("project");
    std::fs::create_dir_all(&root).unwrap();
    let mut workspace = open(&root);
    workspace.write_file("main.rs", "fn main() {}\n").unwrap();
    workspace.write_file("esempio.csv", "a,b\n1,2\n").unwrap();
    assert_eq!(
        workspace.delete_file("esempio.csv").unwrap(),
        serde_json::json!({"path": "esempio.csv", "deleted": true})
    );
    let paths: Vec<String> = workspace
        .list_files()
        .unwrap()
        .into_iter()
        .map(|row| row.path)
        .collect();
    assert_eq!(paths, ["main.rs"]);
    workspace.rollback_file("esempio.csv").unwrap();
    assert_eq!(workspace.read_file("esempio.csv").unwrap(), "a,b\n1,2\n");
    std::fs::create_dir_all(root.join("build")).unwrap();
    std::fs::write(root.join("build/out.txt"), "x").unwrap();
    let outside = temp.0.join("outside");
    std::fs::write(&outside, "unchanged").unwrap();
    let absolute = outside.to_string_lossy().into_owned();
    for (path, expected) in [
        ("missing.csv", "file_missing"),
        ("build/out.txt", "restricted_file"),
        ("../outside", "unsafe_path"),
        (absolute.as_str(), "unsafe_path"),
        (".earendel/history", "restricted_file"),
        ("a/../main.rs", "unsafe_path"),
    ] {
        assert_eq!(code(workspace.delete_file(path)), expected, "{path}");
    }
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "unchanged");
    assert!(root.join("build/out.txt").exists());
}

#[test]
fn test_build_outputs_are_read_without_following_links() {
    let temp = Temp::new();
    let root = temp.0.join("project");
    std::fs::create_dir_all(root.join("build/v")).unwrap();
    let workspace = open(&root);
    std::fs::write(root.join("build/v/sample.csv"), "a,b\n1,2\n").unwrap();
    assert_eq!(
        workspace
            .read_output("build/v/sample.csv", crate::files::READ_OUTPUT_LIMIT)
            .unwrap(),
        "a,b\n1,2\n"
    );
    let outside = temp.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret.csv"), "secret").unwrap();
    std::os::unix::fs::symlink(&outside, root.join("build/link")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.csv"), root.join("build/file-link.csv"))
        .unwrap();
    for path in [
        "build/link/secret.csv",
        "build/file-link.csv",
        "main.rs",
        "build/../x",
    ] {
        assert_eq!(
            code(workspace.read_output(path, crate::files::READ_OUTPUT_LIMIT)),
            "unsafe_path",
            "{path}"
        );
    }
    std::fs::write(root.join("build/v/latin1.csv"), b"caf\xe9\n").unwrap();
    assert!(matches!(
        workspace.read_output("build/v/latin1.csv", 100),
        Err(crate::workspace::Error::Value)
    ));
    assert_eq!(
        workspace
            .read_output_bytes("build/v/latin1.csv", 100)
            .unwrap(),
        b"caf\xe9\n"
    );
    assert_eq!(
        code(workspace.read_output("build/v/sample.csv", 3)),
        "file_too_large"
    );
}

#[test]
fn test_the_workspace_reads_capture_lines_from_the_probe() {
    let lines = "{\"t\":0.20,\"width\":400.00,\"height\":300.00,\"items\":[]}\n\
                 {\"t\":0.40,\"capture\":{\"width\":256,\"height\":160,\"colors\":[[\"#ff0000\",50.0]]}}\n\
                 not json\n[1]\n{\"capture\":{\"colors\":\"x\"}}\n{\"items\":[],\"capture\":{\"colors\":[]}}\n";
    let (frames, captures) = crate::observe::probe_lines(lines);
    assert_eq!(frames.len(), 2);
    assert_eq!(
        serde_json::Value::Array(captures),
        serde_json::json!([{"t": 0.4, "width": 256, "height": 160, "colors": [["#ff0000", 50.0]]}])
    );
    let many: String = (0..250)
        .map(|i| format!("{{\"t\":{i},\"capture\":{{\"colors\":[]}}}}\n"))
        .collect();
    let (_, captures) = crate::observe::probe_lines(&many);
    assert_eq!(captures.len(), 200);
    assert_eq!(
        serde_json::to_string(
            &crate::observe::probe_lines(
                "{\"t\":-0,\"capture\":{\"width\":1e2,\"colors\":[0.10]}}"
            )
            .1
        )
        .unwrap(),
        "[{\"t\":0,\"width\":100.0,\"height\":null,\"colors\":[0.1]}]"
    );
    assert_eq!(
        captures[0],
        serde_json::json!({"t": 0, "width": null, "height": null, "colors": []})
    );
}

#[test]
fn test_sh_is_the_same_shell_and_globbing_is_on() {
    let temp = Temp::new();
    let workspace = open(&temp.0);
    assert_eq!(
        workspace.shell_programs().get("sh").map(String::as_str),
        Some("/bin/zsh")
    );
    assert_eq!(
        crate::workspace::SHELL_COMMAND,
        ["/bin/zsh", "--emulate", "sh", "--no-rcs", "+o", "hashcmds", "-c"]
    );
    assert_eq!(
        crate::workspace::SHELL_COMMAND[0],
        crate::policy::SHELL_INTERPRETER
    );
}

/// 2026-10-29 S4: an expenses app and its tests used `spese.dat` and `build/test_*.dat`. The tests
/// passed from the project folder (racing each other on one shared file) while the delivered app,
/// opened from the Finder, starts in "/" and never saved. Rust tests now start in an empty folder
/// of their own outside the project, so a path that depends on the working directory fails here.
#[test]
fn rust_tests_start_in_an_empty_folder_outside_the_project() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !rustc_available(&workspace) {
        return;
    }
    let root = workspace.root().to_path_buf();
    workspace.write_file("data.txt", "project data\n").unwrap();
    let source = format!(
        "fn main(){{}}\n#[test] fn starts_elsewhere(){{\n\
         let here = std::env::current_dir().unwrap();\n\
         assert_ne!(here, std::path::PathBuf::from({root:?}));\n\
         assert!(!std::path::Path::new(\"main.rs\").exists() && !std::path::Path::new(\"data.txt\").exists());\n\
         assert_eq!(std::fs::read_dir(\".\").unwrap().count(), 0);\n\
         let own = std::env::temp_dir().join(\"own.dat\"); std::fs::write(&own, \"x\").unwrap();\n\
         assert_eq!(std::fs::read_to_string(&own).unwrap(), \"x\");\n}}\n"
    );
    workspace.write_file("main.rs", &source).unwrap();
    let result = workspace.run("rust_test", "", None, 120.0).unwrap();
    assert!(result.ok, "{result:?}");
    assert_eq!(result.working_directory_writes, None);
}

/// Data a run leaves in its working directory is invisible to a run started anywhere else (the
/// Finder starts an app in "/"): the check fails and names what was written.
#[test]
fn rust_tests_that_leave_files_in_the_working_directory_fail_and_name_them() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !rustc_available(&workspace) {
        return;
    }
    let root = workspace.root().to_path_buf();
    workspace
        .write_file(
            "main.rs",
            "fn save(path:&str){ std::fs::write(path, \"12.50|Cibo\\n\").unwrap(); }\nfn main(){ save(\"spese.dat\"); }\n\
             #[test] fn saves(){ save(\"spese.dat\"); assert!(std::fs::read_to_string(\"spese.dat\").unwrap().contains(\"Cibo\")); }\n",
        )
        .unwrap();
    let result = workspace.run("rust_test", "", None, 120.0).unwrap();
    assert!(!result.ok, "{result:?}");
    assert_eq!(result.reason.as_deref(), Some("working_directory_writes"));
    assert_eq!(
        result.working_directory_writes,
        Some(vec!["spese.dat".to_string()])
    );
    assert_eq!(
        result.to_json()["working_directory_writes"],
        serde_json::json!(["spese.dat"])
    );
    assert!(result.stdout.contains("test result: ok"), "{result:?}");
    assert!(!root.join("spese.dat").exists());
    assert_eq!(
        std::fs::read_dir(root.join(".earendel-tmp"))
            .unwrap()
            .count(),
        0
    );
}

/// The acceptance run of a window app (launch_gui, observe_app) starts outside the project too: a
/// program that saves to a relative path is reported, and the project folder stays untouched.
#[test]
fn window_app_runs_report_data_saved_relative_to_the_working_directory() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !rustc_available(&workspace) {
        return;
    }
    let root = workspace.root().to_path_buf();
    built(&mut workspace, "fn main(){ std::fs::write(\"spese.dat\", \"12.50|Cibo\\n\").unwrap(); std::fs::create_dir_all(\"build\").unwrap(); }\n");
    let launched = workspace.run("launch_gui", "", None, 120.0).unwrap();
    assert!(!launched.ok, "{launched:?}");
    assert_eq!(launched.reason.as_deref(), Some("working_directory_writes"));
    assert_eq!(
        launched.working_directory_writes,
        Some(vec!["build/".to_string(), "spese.dat".to_string()])
    );
    let observed = workspace
        .observe_app(
            Some(crate::observe::Number::Int(2)),
            Some(""),
            None,
            Some(""),
            Some(""),
        )
        .unwrap();
    assert_eq!(
        observed["working_directory_writes"],
        serde_json::json!(["build/", "spese.dat"]),
        "{observed}"
    );
    assert!(!root.join("spese.dat").exists());
    built(
        &mut workspace,
        "fn main(){ let _ = std::env::temp_dir(); }\n",
    );
    let clean = workspace.run("launch_gui", "", None, 120.0).unwrap();
    assert!(
        clean.ok && clean.working_directory_writes.is_none(),
        "{clean:?}"
    );
    let observed = workspace
        .observe_app(
            Some(crate::observe::Number::Int(2)),
            Some(""),
            None,
            Some(""),
            Some(""),
        )
        .unwrap();
    assert!(
        observed.get("working_directory_writes").is_none(),
        "{observed}"
    );
}

// ------------------------------------------------------------------------------- Write diagnostics

const DIAGNOSTIC_FIXTURES: &[(&str, &str, &str, &[&str])] = &[
    // (file name in the project, bad fixture, clean fixture, what the bad one must report)
    ("main.rs", include_str!("../fixtures/diagnostics/bad.rs"), include_str!("../fixtures/diagnostics/clean.rs"), &["main.rs:2:", "E0308", "main.rs:10:", "missing"]),
    ("main.py", include_str!("../fixtures/diagnostics/bad.py"), include_str!("../fixtures/diagnostics/clean.py"), &["main.py:2:", "error:"]),
    ("main.c", include_str!("../fixtures/diagnostics/bad.c"), include_str!("../fixtures/diagnostics/clean.c"), &["main.c:4:", "main.c:11:", "missing"]),
    ("main.cpp", include_str!("../fixtures/diagnostics/bad.cpp"), include_str!("../fixtures/diagnostics/clean.cpp"), &["main.cpp:6:", "push_bak", "main.cpp:7:"]),
    ("main.swift", include_str!("../fixtures/diagnostics/bad.swift"), include_str!("../fixtures/diagnostics/clean.swift"), &["main.swift:2:", "main.swift:7:", "missing"]),
];

fn diagnose_available(workspace: &Workspace, name: &str) -> bool {
    let available = match name.rsplit('.').next() {
        Some("py") => true,
        Some("rs") => workspace.tools.rustc.is_some(),
        _ => workspace.tools.clang.is_some() && workspace.sdk.is_some(),
    };
    if !available {
        eprintln!("SKIPPED: no offline checker for {name}");
    }
    available
}

/// A file with known errors gets the compiler's located errors; the same file fixed gets none.
/// Nothing is written in the project: diagnostics read the sources and write only their own
/// private folder (and the shared module cache).
#[test]
fn test_diagnose_reports_known_errors_and_passes_clean_files() {
    let temp = Temp::new();
    for (name, bad, clean, expected) in DIAGNOSTIC_FIXTURES {
        let mut workspace = open(&temp.0.join(name.replace('.', "-")));
        if !diagnose_available(&workspace, name) {
            continue;
        }
        workspace.write_file(name, bad).unwrap();
        let before = workspace.list_files().unwrap().iter().map(|row| row.to_json()).collect::<Vec<_>>();
        let started = Instant::now();
        let report = workspace.run("diagnose", name, None, 120.0).unwrap();
        eprintln!("diagnose {name} (errors): {:.2}s", started.elapsed().as_secs_f64());
        assert!(!report.ok, "{name}: {report:?}");
        assert!(!report.timed_out && report.reason.is_none(), "{name}: {report:?}");
        let text = format!("{}\n{}", report.stdout, report.stderr);
        for needle in *expected {
            assert!(text.contains(needle), "{name}: {needle} missing in {text}");
        }
        assert_eq!(workspace.list_files().unwrap().iter().map(|row| row.to_json()).collect::<Vec<_>>(), before, "{name}");
        assert!(std::fs::read_dir(workspace.root().join("build")).unwrap().next().is_none(), "{name}: build/ written");
        workspace.write_file(name, clean).unwrap();
        let started = Instant::now();
        let report = workspace.run("diagnose", name, None, 120.0).unwrap();
        eprintln!("diagnose {name} (clean): {:.2}s", started.elapsed().as_secs_f64());
        assert!(report.ok, "{name}: {report:?}");
    }
}

/// A module file is checked through the crate root that includes it, as rust_build compiles it.
#[test]
fn test_diagnose_checks_a_rust_module_through_main_rs() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if !diagnose_available(&workspace, "main.rs") {
        return;
    }
    workspace.write_file("main.rs", "mod parse;\nfn main() { println!(\"{}\", parse::value()); }\n").unwrap();
    workspace.write_file("parse.rs", "pub fn value() -> u8 { \"seven\" }\n").unwrap();
    let report = workspace.run("diagnose", "parse.rs", None, 120.0).unwrap();
    assert!(!report.ok && report.stderr.contains("parse.rs:1:"), "{report:?}");
}

/// Only source files of the four languages are diagnosed; nothing runs for others.
#[test]
fn test_diagnose_refuses_other_files_and_an_empty_path() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    workspace.write_file("notes.md", "# notes\n").unwrap();
    for path in ["notes.md", ""] {
        let report = workspace.run("diagnose", path, None, 30.0).unwrap();
        assert!(!report.ok && report.reason.as_deref() == Some("unknown_profile"), "{path}: {report:?}");
    }
}

/// A checker that needs longer than its budget is stopped, and the report says so.
#[test]
fn test_diagnose_stops_at_its_time_limit() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    workspace.write_file("main.py", "print(1)\n").unwrap();
    // Warm the probe cache so the limit applies to the checker alone.
    assert!(workspace.run("diagnose", "main.py", None, 60.0).unwrap().ok);
    let report = workspace.run("diagnose", "main.py", None, 0.01).unwrap();
    assert!(!report.ok && report.timed_out, "{report:?}");
}

/// collaudo-app, build 8: `run_check node_test` with path «tests» was refused as unsafe_path (a folder
/// read as a file), and the job's own tests could not run. A folder of the project runs the
/// JavaScript test files inside it.
#[test]
fn node_test_on_a_folder_runs_its_test_files() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    workspace.node_isolation_supported = true;
    workspace.tools.node = Some("/fixture/node".into());
    workspace.write_file("main.js", "// app\n").unwrap();
    workspace.write_file("tests/somma.test.js", "// test\n").unwrap();
    workspace.write_file("tests/route.js", "// test\n").unwrap();
    workspace.write_file("tests/data.json", "{}\n").unwrap();
    match workspace.check_identity("node_test", "tests") {
        crate::runs::Identity::Node(_, files) => {
            let names: Vec<&str> = files.iter().map(|f| f.rsplit('/').next().unwrap()).collect();
            assert_eq!(names, ["route.js", "somma.test.js"], "{files:?}");
        }
        other => panic!("{other:?}"),
    }
}

/// librerie-offline, 2026-11-25: `python3 -m venv build/venv` failed at ensurepip in run_shell. pip
/// runs mimetypes.init(), which finds /etc/apache2/mime.types (its metadata is readable) and then
/// may not read it: the OSError aborted every install. With that one file readable the venv has pip.
#[test]
fn a_venv_with_pip_can_be_made_in_run_shell() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("venv"));
    workspace.write_file("main.py", "print(1)\n").unwrap();
    let made = workspace.run_shell(Some("python3 -m venv build/venv && build/venv/bin/python -m pip --version"), None, 120.0, &crate::runs::Input::None).unwrap();
    assert!(made.ok && made.stdout.contains("pip "), "{made:?}");
}

fn interpreters() -> Vec<String> {
    let mut found = vec![python()];
    let bundled = "/Applications/Earendel.app/Contents/Resources/python/bin/python3.12";
    if Path::new(bundled).exists() {
        found.push(bundled.to_owned());
    }
    found
}

/// librerie-offline, 2026-11-25: pandas from the wheelhouse, in the real sandbox (no network, writes
/// only in build/), with each interpreter here (Homebrew's and the app's bundled 3.12 when installed);
/// a name not in the mirror is answered plainly with the close ones. Skipped without the mirror.
#[test]
fn pandas_installs_offline_into_a_venv_and_imports() {
    let Some(packages) = crate::toolchains::offline_packages() else {
        eprintln!("no offline mirror here: skipped");
        return;
    };
    for python in interpreters() {
        if crate::offline::wheelhouse(&packages, &crate::sweep::py_realpath(&python)).is_none() {
            eprintln!("no wheelhouse for {python}: skipped");
            continue;
        }
        let temp = Temp::new();
        let mut workspace = Workspace::new(&temp.0.join("dati"), &HostConfig { python: python.clone(), support_dir: None }).unwrap();
        workspace.write_file("main.py", "import pandas as pd\nprint(pd.DataFrame({'a': [1, 2, 39]}).a.sum())\n").unwrap();
        let installed = workspace.install_offline("pandas==99", "", None, 300.0).unwrap();
        assert_eq!(installed["ok"], true, "{python}: {installed}");
        assert_eq!(installed["ecosystem"], "pip");
        let ran = workspace.run_shell(Some("python3 main.py && pip --version"), None, 60.0, &crate::runs::Input::None).unwrap();
        assert!(ran.ok && ran.stdout.starts_with("42\n") && ran.stdout.contains("build/venv"), "{python}: {ran:?}");
        let command = workspace.run_command(&crate::runs::Argv::Strings(vec!["python3".into(), "main.py".into()]), None, 60.0, "", Some(crate::MAX_ARCHIVE_BYTES as i128), &crate::runs::Input::None).unwrap();
        assert!(command.ok && command.stdout.trim() == "42", "{python}: {command:?}");
        // collaudo-unica, 2026-11-25: the person runs the delivered command from a plain Terminal
        // (no venv on PATH): the venv's own interpreter must find pandas outside the sandbox too.
        let outside = std::process::Command::new(temp.0.join("dati/build/venv/bin/python3")).arg("main.py").current_dir(temp.0.join("dati"))
            .env_clear().env("PATH", "/usr/bin:/bin").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&outside.stdout).trim(), "42", "{python}: {outside:?}");
        let missing = workspace.install_offline("tensorflow", "pip", None, 60.0).unwrap();
        assert_eq!(missing["reason"], "not_available_offline", "{missing}");
        if crate::offline::python_tag(&crate::sweep::py_realpath(&python)).as_deref() == Some("cp315") {
            let pygame = workspace.install_offline("pygame", "pip", None, 60.0).unwrap();
            assert!(pygame["close"].as_array().unwrap().iter().any(|n| n == "pygame-ce (pip)"), "{pygame}");
        }
    }
}

/// librerie-offline, 2026-11-25: express from the npm cache, `npm install --offline` in the real
/// sandbox into build/node_modules, then required from the project root. Skipped without the mirror
/// or without npm beside node.
#[test]
fn express_installs_offline_and_requires() {
    let Some(packages) = crate::toolchains::offline_packages() else {
        eprintln!("no offline mirror here: skipped");
        return;
    };
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("server"));
    if !workspace.shell_programs().contains_key("npm") || !packages.join("npm/cache").is_dir() {
        eprintln!("no npm or npm cache here: skipped");
        return;
    }
    workspace.write_file("server.js", "const express = require('express');\nconst app = express();\napp.get('/', (q, r) => r.send('ok'));\nconsole.log(typeof app.listen);\n").unwrap();
    let installed = workspace.install_offline("express", "npm", None, 300.0).unwrap();
    assert_eq!(installed["ok"], true, "{installed}");
    let ran = workspace.run_shell(Some("node server.js"), None, 60.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.trim() == "function", "{ran:?}");
    let missing = workspace.install_offline("expres", "npm", None, 60.0).unwrap();
    assert_eq!(missing["reason"], "not_available_offline", "{missing}");
    assert!(missing["close"].as_array().unwrap().iter().any(|n| n == "express (npm)"), "{missing}");
}

/// collaudo-unica, 2026-11-25: the app finds Homebrew's node (`Cellar/node/V/bin/node`), whose npm
/// lives in the keg's libexec: npm must be on run_shell's PATH and `npm install --offline express`
/// must work in the real sandbox. Skipped without the mirror or without Homebrew node.
#[test]
fn npm_installs_express_offline_with_homebrew_node() {
    let Some(packages) = crate::toolchains::offline_packages() else {
        eprintln!("no offline mirror here: skipped");
        return;
    };
    let brew = crate::sweep::py_realpath("/opt/homebrew/bin/node");
    if !Path::new(&brew).is_file() || !packages.join("npm/cache").is_dir() {
        eprintln!("no Homebrew node or npm cache here: skipped");
        return;
    }
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("brewnode"));
    workspace.tools.node = Some(brew.clone());
    assert!(workspace.shell_programs().contains_key("npm"), "npm beside {brew}");
    workspace.write_file("server.js", "const express = require('express');\nconsole.log(typeof express());\n").unwrap();
    let ran = workspace.run_shell(Some("npm install --offline --prefix build --no-audit --no-fund express && node server.js"), None, 300.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.trim_end().ends_with("function"), "{ran:?}");
}

/// librerie-offline, 2026-11-25: every library the skill offline-packages names, installed together
/// and used once in the real sandbox. Slow (about a minute per interpreter): run with --ignored when
/// the mirror changes.
#[test]
#[ignore]
fn every_listed_library_works_offline() {
    let Some(_packages) = crate::toolchains::offline_packages() else { return };
    for python in interpreters() {
        let temp = Temp::new();
        let mut workspace = Workspace::new(&temp.0.join("tutte"), &HostConfig { python: python.clone(), support_dir: None }).unwrap();
        let game = if crate::offline::python_tag(&crate::sweep::py_realpath(&python)).as_deref() == Some("cp315") { "pygame-ce" } else { "pygame" };
        workspace.write_file("use_all.py", "import numpy, pandas, matplotlib, PIL, requests, httpx, flask, fastapi, uvicorn, pydantic, pytest, rich, click, bs4, yaml, pygame\nmatplotlib.use('Agg')\nimport matplotlib.pyplot as plt\nplt.plot([1, 2]); plt.savefig('build/c.png')\nfrom fastapi.testclient import TestClient\napp = fastapi.FastAPI()\napp.get('/')(lambda: {'ok': True})\nprint('fastapi', TestClient(app).get('/').json()['ok'], 'soup', bs4.BeautifulSoup('<b>x</b>', 'html.parser').b.text, 'yaml', yaml.safe_load('a: 1')['a'])\n").unwrap();
        workspace.write_file("tests/test_t.py", "import unittest\nimport pandas\nclass T(unittest.TestCase):\n    def test_sum(self):\n        self.assertEqual(int(pandas.Series([1, 2]).sum()), 3)\n").unwrap();
        let line = format!("python3 -m venv build/venv && pip install --quiet numpy pandas matplotlib pillow requests httpx flask fastapi uvicorn pydantic pytest rich click beautifulsoup4 pyyaml {game} && MPLCONFIGDIR=build/mpl python3 use_all.py && pytest -q -p no:cacheprovider tests");
        let ran = workspace.run_shell(Some(&line), None, 600.0, &crate::runs::Input::None).unwrap();
        assert!(ran.ok && ran.stdout.contains("fastapi True soup x yaml 1"), "{python}: {ran:?}");
        let tested = workspace.run("python_test", "", None, 120.0).unwrap();
        assert!(tested.ok, "{python} python_test: {tested:?}");
        workspace.remove_stray_outputs().unwrap();
        assert!(temp.0.join("tutte/build/venv/bin/python").exists(), "the venv survives remove_stray_outputs");
    }
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("nodo"));
    workspace.write_file("use_all.js", "for (const n of ['express', 'ws', 'commander', 'chalk', 'yargs', 'lodash', 'dayjs', 'csv-parse']) require(n);\nconsole.log('required all');\n").unwrap();
    workspace.write_file("sum.test.js", "const express = require('express');\ntest('sum', () => { expect(typeof express).toBe('function'); });\n").unwrap();
    workspace.write_file("package.json", "{\"name\": \"nodo\", \"private\": true}\n").unwrap();
    workspace.write_file("add.ts", "export function add(a: number, b: number): number { return a + b; }\n").unwrap();
    let line = "npm install --prefix build --no-audit --no-fund express ws commander chalk yargs lodash dayjs csv-parse typescript jest vitest && node use_all.js && tsc --outDir build/ts add.ts && ls build/ts && jest 2>&1 | tail -6";
    let ran = workspace.run_shell(Some(line), None, 600.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.contains("required all") && ran.stdout.contains("add.js") && ran.stdout.contains("Tests:       1 passed"), "{ran:?}");
    // vitest resolves `import` from the file's folder: its tests run from build/ (ES import does not use NODE_PATH).
    let vitest = workspace.run_shell(Some("printf 'import { test, expect } from \"vitest\";\\ntest(\"a\", () => expect(1).toBe(1));\\n' > build/a.test.mjs && vitest run --root build 2>&1 | tail -5"), None, 300.0, &crate::runs::Input::None).unwrap();
    assert!(vitest.ok && vitest.stdout.contains("1 passed"), "{vitest:?}");
}

#[test]
fn installed_shellcheck_reports_errors_and_accepts_fixes_in_each_terminal() {
    use crate::terminal::Terminal;
    let temp = Temp::new();
    for level in [Terminal::Protected, Terminal::Strict, Terminal::Open] {
        let mut ws = open(&temp.0.join(level.backend()));
        ws.set_terminal(level);
        if !ws.shell_programs().contains_key("shellcheck") {
            // Optional host tool. Syntax-only checks have their own test below.
            return;
        }
        // bash -n accepts this, but ShellCheck reports SC2107.
        ws.write_file("lint.sh", "#!/bin/bash\n[ -n \"$1\" && -n \"$2\" ]\n").unwrap();
        let report = ws.run("shell_check", "", None, 60.0).unwrap();
        assert!(!report.ok && (report.stdout.contains("SC2107") || report.stderr.contains("SC2107")), "{level:?}: {report:?}");
        ws.write_file("lint.sh", "#!/bin/bash\n[ -n \"$1\" ] && [ -n \"$2\" ]\n").unwrap();
        let checked = ws.run("shell_check", "", None, 60.0).unwrap();
        assert!(checked.ok, "{level:?}: {checked:?}");
    }
}

/// collaudo-unica, 2026-11-25: a request for a bash script had no runtime (it became Python) and
/// `bash` was not even on run_shell's PATH. `shell_check` checks the syntax of every script (`bash -n`,
/// `zsh -n` for zsh ones, and shellcheck at error severity when installed); `shell_test` runs the
/// test scripts in tests/, which run the script on test data, in the real sandbox.
#[test]
fn shell_scripts_are_checked_and_run_on_test_data() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("conta"));
    assert!(workspace.shell_programs().contains_key("bash"), "bash on run_shell's PATH");
    workspace.write_file("conta.sh", "#!/bin/bash\n# Counts the lines of a file that contain a word.\nset -eu\nword=\"$1\"\nfile=\"$2\"\ngrep -c -- \"$word\" \"$file\" || true\n").unwrap();
    workspace.write_file("tests/dati.txt", "mela\npera\nmela verde\n").unwrap();
    workspace.write_file("tests/test_conta.sh", "#!/bin/bash\nset -eu\nout=$(bash conta.sh mela tests/dati.txt)\n[ \"$out\" = 2 ] || { echo \"expected 2, got $out\"; exit 1; }\necho ok\n").unwrap();
    let ran = workspace.run_shell(Some("bash conta.sh pera tests/dati.txt"), None, 30.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.trim() == "1", "{ran:?}");
    let checked = workspace.run("shell_check", "", None, 60.0).unwrap();
    assert!(checked.ok, "{checked:?}");
    let tested = workspace.run("shell_test", "", None, 60.0).unwrap();
    assert!(tested.ok && tested.stdout.contains("ok"), "{tested:?}");
    // A wrong expectation fails the test run; a syntax error fails the check.
    workspace.write_file("tests/test_conta.sh", "#!/bin/bash\nout=$(bash conta.sh mela tests/dati.txt)\n[ \"$out\" = 3 ] || { echo \"expected 3, got $out\"; exit 1; }\n").unwrap();
    let tested = workspace.run("shell_test", "", None, 60.0).unwrap();
    assert!(!tested.ok && tested.stdout.contains("expected 3, got 2"), "{tested:?}");
    workspace.write_file("rotto.sh", "#!/bin/bash\nif [ -n \"$1\" ]; then\n  echo x\n").unwrap();
    let checked = workspace.run("shell_check", "", None, 60.0).unwrap();
    assert!(!checked.ok && checked.stderr.contains("rotto.sh"), "{checked:?}");
    // A zsh script is checked by zsh.
    workspace.delete_file("rotto.sh").unwrap();
    workspace.write_file("z.zsh", "#!/bin/zsh\ntypeset -A m\nm[a]=1\nprint ${(k)m}\n").unwrap();
    let checked = workspace.run("shell_check", "", None, 60.0).unwrap();
    assert!(checked.ok, "{checked:?}");
    // No script: a plain reason, no run.
    let empty = Temp::new();
    let mut none = open(&empty.0.join("vuoto"));
    none.write_file("a.txt", "x\n").unwrap();
    assert_eq!(none.run("shell_check", "", None, 30.0).unwrap().reason.as_deref(), Some("missing_shell_source"));
    assert_eq!(none.run("shell_test", "", None, 30.0).unwrap().reason.as_deref(), Some("missing_tests"));
}

/// collaudo-f72833bb, 2026-11-26 (Gemma 4 26B-A4B Q8, a bash log counter): the script the model
/// wrote first used `mktemp`, as a script for a person's Mac should. In the job's shell it failed
/// with «mktemp: command not found», and the model spent nine minutes bending a correct script to
/// the sandbox (temporary files under build/). What macOS ships for every script must be there for
/// the scripts a job writes and runs, with temporary files landing in the run's own TMPDIR.
#[test]
fn a_script_run_in_the_jobs_shell_finds_the_tools_every_mac_has() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("shell-tools"));
    workspace.write_file("conta.sh", "#!/bin/bash\nset -e\nt=$(mktemp)\nprintf 'a\\nb\\n' > \"$t\"\nwc -l < \"$t\" | tr -d ' '\nrm -f \"$t\"\nuname -s\nprintf x | md5 | cut -c1-8\nwhich bash >/dev/null && echo found\n").unwrap();
    let ran = workspace.run_shell(Some("bash conta.sh"), None, 30.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok, "{ran:?}");
    assert_eq!(ran.stdout.lines().collect::<Vec<_>>(), vec!["2", "Darwin", "9dd4e461", "found"], "{ran:?}");
}

#[test]
fn python_test_targets_one_named_file_without_hiding_a_failing_suite() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0);
    workspace.write_file("score.py", "def score(): return 42\n").unwrap();
    workspace.write_file("spec/test_score.py", "import unittest, score\nclass Case(unittest.TestCase):\n def test_value(self): self.assertEqual(score.score(), 42)\n").unwrap();
    workspace.write_file("spec/test_other.py", "import unittest\nclass Case(unittest.TestCase):\n def test_other(self): self.fail('sibling failed')\n").unwrap();
    workspace.write_file("spec/nested/__init__.py", "# a second package\n").unwrap();
    workspace.write_file("spec/nested/test_score.py", "import unittest\nclass Nested(unittest.TestCase):\n def test_other(self): self.fail('same basename in another package')\n").unwrap();
    let target = workspace.run("python_test", "spec/test_score.py", None, 60.0).unwrap();
    assert!(target.ok, "{target:?}");
    assert_ne!(workspace.check_identity("python_test", "spec/test_score.py"), workspace.check_identity("python_test", "spec"));
    for path in ["spec/test_other.py", "spec"] {
        let other = workspace.run("python_test", path, None, 60.0).unwrap();
        assert!(!other.ok && format!("{}{}", other.stdout, other.stderr).contains("sibling failed"), "{other:?}");
    }
    workspace.write_file("spec/test_empty.py", "pass\n").unwrap();
    for path in ["spec/test_empty.py", "score.py", "spec/test_absent.py"] {
        assert!(!workspace.run("python_test", path, None, 60.0).unwrap().ok, "{path}");
    }
}

/// Live tests of 2026-11-25 and 26: «with pytest tests» was answered with unittest three times,
/// because python_test knew unittest only. With pytest in the project's venv the check runs pytest
/// (plain test functions, pytest.raises); without it, unittest as before.
#[test]
fn python_test_runs_pytest_when_the_venv_has_it() {
    let Some(packages) = crate::toolchains::offline_packages() else { eprintln!("no offline mirror: skipped"); return };
    // The mirror carries wheels for the app's own Python 3.12 (python/cp312); a job gets that
    // interpreter (EARENDEL_PYTHON). Homebrew's `python3` may be another minor version (3.15 on the
    // founder's Mac, 2026-11-29): with no wheelhouse for it pip went to pypi.org and the test failed
    // on the network, not on Earendel. It runs with an interpreter the mirror has wheels for.
    let candidates = ["/opt/homebrew/bin/python3.12", "/usr/local/bin/python3.12", "/opt/homebrew/bin/python3", "/usr/bin/python3"];
    let Some(interpreter) = candidates.iter().find(|p| Path::new(p).exists() && crate::offline::wheelhouse(&packages, &crate::sweep::py_realpath(p)).is_some()) else {
        panic!("the offline mirror {} has no wheelhouse for any of {candidates:?}: install python3.12 to run this test", packages.display());
    };
    let temp = Temp::new();
    let mut workspace = Workspace::new(&temp.0.join("pytest"), &HostConfig { python: (*interpreter).to_owned(), support_dir: None }).expect("workspace");
    workspace.write_file("somma.py", "def somma(a, b):\n    return a + b\n").unwrap();
    workspace.write_file("tests/test_somma.py", "import pytest\nfrom somma import somma\n\ndef test_somma():\n    assert somma(2, 3) == 5\n\ndef test_tipo():\n    with pytest.raises(TypeError):\n        somma(1, None)\n").unwrap();
    let before = workspace.run("python_test", "", None, 120.0).unwrap();
    assert!(!before.ok, "without pytest the file cannot be imported: {before:?}");
    let made = workspace.run_shell(Some("python3 -m venv build/venv && pip install --quiet pytest"), None, 300.0, &crate::runs::Input::None).unwrap();
    assert!(made.ok, "{made:?}");
    let tested = workspace.run("python_test", "", None, 120.0).unwrap();
    assert!(tested.ok && tested.stdout.contains("2 passed"), "{tested:?}");
    let one = workspace.run("python_test", "tests/test_somma.py", None, 120.0).unwrap();
    assert!(one.ok && one.stdout.contains("2 passed"), "{one:?}");
    workspace.write_file("tests/test_somma.py", "from somma import somma\n\ndef test_somma():\n    assert somma(2, 3) == 6\n").unwrap();
    let failed = workspace.run("python_test", "", None, 120.0).unwrap();
    assert!(!failed.ok && failed.stdout.contains("1 failed"), "{failed:?}");
}

/// collaudo-02b1e52a n3, 2026-11-26 (Qwen3.6 35B-A3B Q8): «cover it with jest tests». jest was
/// installed from the mirror and the tests written for it, but node_test ran only `node --test`, so
/// they failed («describe is not defined») and the model rewrote them for node:test. With jest or
/// vitest in build/node_modules and tests written for it, node_test runs that runner and prints the
/// summary node_test's evidence already reads («ℹ tests N», «ℹ fail N»).
#[test]
fn node_test_runs_jest_or_vitest_when_the_project_has_them() {
    // Without the mirror (scripts/check.sh runs with a fresh HOME) npm cannot install jest: skipped,
    // as python_test_runs_pytest_when_the_venv_has_it is. Run it where the mirror is installed.
    let Some(_packages) = crate::toolchains::offline_packages() else { eprintln!("no offline mirror: skipped"); return };
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("jest"));
    // A copy the job keeps under build/ is not one of the project's tests.
    std::fs::create_dir_all(temp.0.join("jest/build/try")).unwrap();
    std::fs::write(temp.0.join("jest/build/try/vecchio.test.js"), "test('copia', () => { expect(1).toBe(2); });\n").unwrap();
    workspace.write_file("package.json", "{\"name\": \"somma\", \"private\": true, \"scripts\": {\"test\": \"jest\"}}\n").unwrap();
    workspace.write_file("somma.js", "module.exports = (a, b) => a + b;\n").unwrap();
    workspace.write_file("tests/somma.test.js", "const somma = require('../somma');\ndescribe('somma', () => {\n  test('due numeri', () => { expect(somma(2, 3)).toBe(5); });\n  test('zero', () => { expect(somma(0, 0)).toBe(0); });\n});\n").unwrap();
    // n3's shape: a jest test that starts the service on any port and calls it.
    workspace.write_file("tests/servizio.test.js", "const http = require('http');\ntest('servizio vero', async () => {\n  const s = http.createServer((q, r) => r.end('ok')).listen(0);\n  await new Promise((r) => s.once('listening', r));\n  const body = await (await fetch('http://127.0.0.1:' + s.address().port)).text();\n  s.close();\n  expect(body).toBe('ok');\n});\n").unwrap();
    let made = workspace.run_shell(Some("npm install --prefix build --no-audit --no-fund jest vitest"), None, 300.0, &crate::runs::Input::None).unwrap();
    assert!(made.ok, "{made:?}");
    let tested = workspace.run("node_test", "", None, 120.0).unwrap();
    let lines = |r: &crate::runs::Report| format!("{}\n{}", r.stdout, r.stderr).lines().map(str::to_owned).collect::<Vec<_>>();
    assert!(tested.ok && lines(&tested).contains(&"ℹ tests 3".to_owned()) && lines(&tested).contains(&"ℹ fail 0".to_owned()), "{tested:?}");
    workspace.delete_file("tests/servizio.test.js").unwrap();
    workspace.write_file("tests/somma.test.js", "const somma = require('../somma');\ntest('sbagliato', () => { expect(somma(2, 3)).toBe(6); });\n").unwrap();
    let failed = workspace.run("node_test", "", None, 120.0).unwrap();
    assert!(!failed.ok && lines(&failed).contains(&"ℹ fail 1".to_owned()), "{failed:?}");
    // Tests that import vitest run with vitest, in the same project.
    workspace.delete_file("tests/somma.test.js").unwrap();
    workspace.write_file("package.json", "{\"name\": \"somma\", \"private\": true, \"type\": \"module\", \"scripts\": {\"test\": \"vitest run\"}}\n").unwrap();
    workspace.write_file("somma.js", "export const somma = (a, b) => a + b;\n").unwrap();
    workspace.write_file("tests/somma.test.js", "import { test, expect } from 'vitest';\nimport { somma } from '../somma.js';\ntest('due numeri', () => { expect(somma(2, 3)).toBe(5); });\n").unwrap();
    // Two files that each start a server on any port, as vitest runs them.
    for name in ["uno", "due"] {
        workspace.write_file(&format!("tests/{name}.test.js"), &format!("import {{ test, expect }} from 'vitest';\nimport http from 'node:http';\ntest('{name}', async () => {{\n  const s = http.createServer((q, r) => r.end('{name}')).listen(0);\n  await new Promise((r) => s.once('listening', r));\n  await new Promise((r) => setTimeout(r, 300));\n  const body = await (await fetch('http://127.0.0.1:' + s.address().port)).text();\n  s.close();\n  expect(body).toBe('{name}');\n}});\n")).unwrap();
    }
    let vitest = workspace.run("node_test", "", None, 120.0).unwrap();
    assert!(vitest.ok && lines(&vitest).contains(&"ℹ tests 3".to_owned()), "{vitest:?}");
    workspace.delete_file("tests/uno.test.js").unwrap();
    workspace.delete_file("tests/due.test.js").unwrap();
    // node:test files keep node --test even with jest installed.
    workspace.write_file("tests/somma.test.js", "import test from 'node:test';\nimport assert from 'node:assert';\nimport { somma } from '../somma.js';\ntest('due numeri', () => { assert.equal(somma(2, 3), 5); });\n").unwrap();
    workspace.write_file("package.json", "{\"name\": \"somma\", \"private\": true, \"type\": \"module\"}\n").unwrap();
    let plain = workspace.run("node_test", "", None, 120.0).unwrap();
    assert!(plain.ok && lines(&plain).contains(&"ℹ tests 1".to_owned()), "{plain:?}");
}

/// collaudo 2026-11-26: after mktemp, the next tools a script written for a Mac calls that the job's
/// shell lacked. `shasum` is a Perl script (/usr/bin/perl was not allowed to run: it may now, as shasum's
/// interpreter only, never as `perl` on the PATH), `md5` and the
/// `sha*sum` tools live in /sbin, which the PATH never searched; the others were not listed.
#[test]
fn a_script_finds_the_checksum_and_everyday_tools_of_a_mac() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("mac-tools"));
    let script = "#!/bin/bash\nset -euo pipefail\nprintf x > build/x.txt\n\
shasum -a 256 build/x.txt | cut -c1-8\nmd5 -q build/x.txt | cut -c1-8\nsha256sum build/x.txt | cut -c1-8\nmd5sum build/x.txt | cut -c1-8\n\
command -v perl >/dev/null || echo noperl\nbzip2 -k build/x.txt && bunzip2 -c build/x.txt.bz2\necho\nnohup true >/dev/null 2>&1 && echo nohup\n\
uuidgen | wc -c | tr -d ' '\nid -u >/dev/null && whoami >/dev/null && echo user\nhostname >/dev/null && echo host\nsw_vers -productName\n\
printenv HOME >/dev/null && echo env\necho 'a b c' | fmt -w 3 | wc -l | tr -d ' '\ntruncate -s 0 build/x.txt && wc -c < build/x.txt | tr -d ' '\n";
    workspace.write_file("tools.sh", script).unwrap();
    let ran = workspace.run_shell(Some("bash tools.sh"), None, 60.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok, "{ran:?}");
    assert_eq!(
        ran.stdout.lines().collect::<Vec<_>>(),
        vec!["2d711642", "9dd4e461", "2d711642", "9dd4e461", "noperl", "x", "nohup", "37", "user", "host", "macOS", "env", "2", "0"],
        "{ran:?}"
    );
}

/// collaudo 2026-11-26: `mkdir tests` at the project root (e4) and `chmod +x backup.sh` were refused,
/// because commands may write only in build/. A folder with an ordinary name and the mode of a
/// project file are now theirs to change; a file still is not (the project's files change through
/// write_file, and a binary or a node_modules/ at the root would break every source listing), and
/// neither are the names a source listing refuses. A mode that would lock the host out is repaired.
#[test]
fn a_command_makes_folders_and_marks_scripts_executable_in_the_project() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("cartelle"));
    workspace.write_file("backup.sh", "#!/bin/bash\necho fatto\n").unwrap();
    let ran = workspace.run_shell(Some("mkdir tests && mkdir -p data/raw && chmod +x backup.sh && ./backup.sh"), None, 30.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.trim() == "fatto", "{ran:?}");
    assert!(temp.0.join("cartelle/tests").is_dir() && temp.0.join("cartelle/data/raw").is_dir());
    assert!(std::fs::metadata(temp.0.join("cartelle/backup.sh")).unwrap().permissions().mode() & 0o100 != 0);
    // An edit through write_file keeps it executable.
    workspace.write_file("backup.sh", "#!/bin/bash\necho fatto di nuovo\n").unwrap();
    assert!(std::fs::metadata(temp.0.join("cartelle/backup.sh")).unwrap().permissions().mode() & 0o100 != 0, "write_file kept +x");
    workspace.write_file("backup.sh", "#!/bin/bash\necho fatto\n").unwrap();
    // A folder name the source listing refuses would make every later listing fail, and a command
    // cannot remove a folder: such names are refused when the folder is made.
    let long = "a".repeat(200);
    for refused in ["mkdir 'run 12:30'", "mkdir 'a\\b'"] {
        let ran = workspace.run_shell(Some(refused), None, 30.0, &crate::runs::Input::None).unwrap();
        assert!(!ran.ok, "{refused}: {ran:?}");
    }
    let deep = workspace.run_shell(Some(&format!("mkdir -p {long}/{long}")), None, 30.0, &crate::runs::Input::None).unwrap();
    assert!(!deep.ok, "a folder path over 240 characters: {deep:?}");
    assert!(workspace.sources().is_ok(), "the project is still listed");
    for refused in ["mkdir node_modules", "mkdir .venv", "mkdir Target", "mkdir secrets", "echo x > out.txt", "rm backup.sh", "mv backup.sh b.sh"] {
        let ran = workspace.run_shell(Some(refused), None, 30.0, &crate::runs::Input::None).unwrap();
        assert!(!ran.ok && ran.stderr.to_lowercase().contains("operation not permitted"), "{refused}: {ran:?}");
    }
    let locked = workspace.run_shell(Some("chmod 000 backup.sh && chmod 000 data"), None, 30.0, &crate::runs::Input::None).unwrap();
    assert!(locked.ok, "{locked:?}");
    assert!(workspace.sources().is_ok(), "the host still reads the project after chmod 000");
    assert_eq!(workspace.read_file("backup.sh").unwrap(), "#!/bin/bash\necho fatto\n");
}

/// collaudo 2026-11-26: a server may listen only on the run's leased ports, so `app.listen(0)` (what
/// supertest does for every request) got EPERM, and `app.listen(port)` on a leased port with no host
/// got EADDRINUSE. A node server that asks for any free port gets one of the leased ports, and one
/// with no host listens on loopback, in a test check and in a command.
#[test]
fn a_node_server_asking_for_any_port_gets_a_leased_one() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("porta"));
    let test = "const test = require('node:test');\nconst assert = require('node:assert');\nconst http = require('node:http');\nconst { once } = require('node:events');\n\
test('three servers on any port', async () => {\n  const servers = [];\n  for (let i = 0; i < 3; i++) {\n    const s = http.createServer((q, r) => r.end('ok' + i));\n    s.listen(0, '127.0.0.1'); await once(s, 'listening'); servers.push(s);\n  }\n\
  const ports = servers.map(s => s.address().port);\n  assert.deepEqual([...new Set(ports)].length, 3);\n  for (const [i, p] of ports.entries()) assert.equal(await (await fetch('http://127.0.0.1:' + p)).text(), 'ok' + i);\n  for (const s of servers) s.close();\n});\n\
test('a server per test, one after the other', async () => {\n  for (let i = 0; i < 6; i++) {\n    const s = http.createServer((q, r) => r.end('again' + i)).listen();\n    await once(s, 'listening');\n    assert.equal(await (await fetch('http://127.0.0.1:' + s.address().port)).text(), 'again' + i);\n    s.close();\n  }\n});\n";
    workspace.write_file("server.test.js", test).unwrap();
    let tested = workspace.run("node_test", "", None, 60.0).unwrap();
    assert!(tested.ok && tested.stdout.contains("ℹ pass 2"), "{tested:?}");
    let script = "const s=require('net').createServer(c=>c.end('hi')).listen({port:0},async()=>{const p=s.address().port;const ok=(process.env.EARENDEL_TEST_PORTS||'').split(',').includes(String(p));console.log(ok?'leased':'other');s.close();});";
    workspace.write_file("any.js", script).unwrap();
    workspace.write_file("fixed.js", "const p=Number(process.env.EARENDEL_TEST_PORTS.split(',')[0]);const s=require('net').createServer().listen(p,()=>{console.log('fixed ok',JSON.stringify(s.address()));s.close();}).on('error',e=>console.log('fixed',e.code));").unwrap();
    let fixed = workspace.run_shell(Some("node fixed.js"), None, 30.0, &crate::runs::Input::None).unwrap();
    assert!(fixed.ok && fixed.stdout.starts_with("fixed ok"), "a leased port with no host listens on loopback: {fixed:?}");
    let ran = workspace.run_shell(Some("node any.js"), None, 30.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.trim() == "leased", "{ran:?}");
    // The app's projects live under «Application Support»: the preload's path has a space.
    let mut spaced = open(&temp.0.join("Application Support/porta"));
    spaced.write_file("any.js", script).unwrap();
    let ran = spaced.run_shell(Some("node any.js"), None, 60.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.trim() == "leased", "{ran:?}");
    // npm (a node script, so it reads the preload too) is on the PATH only with the offline mirror;
    // scripts/check.sh runs with a fresh HOME, without one (check of 7d44c761).
    if spaced.shell_programs().contains_key("npm") {
        let ran = spaced.run_shell(Some("npm --version >/dev/null && echo npm"), None, 60.0, &crate::runs::Input::None).unwrap();
        assert!(ran.ok && ran.stdout.trim() == "npm", "{ran:?}");
    }
    spaced.write_file("server.test.js", test).unwrap();
    let tested = spaced.run("node_test", "", None, 60.0).unwrap();
    assert!(tested.ok && tested.stdout.contains("ℹ pass 2"), "{tested:?}");
}


/// First-install review, 2026-11-26: the page check's helper (web_check.swift) was compiled with
/// swiftc at first use, and a Mac without Apple's command line tools has only the stub that asks to
/// install them, so no page could ever be checked there. A helper the app ships precompiled for the
/// same source (`<support>/bin/<name>-<digest>`) is used as it is; one built from another source is not.
#[test]
fn a_swift_helper_the_app_ships_is_used_without_swiftc() {
    let temp = Temp::new();
    let support = temp.0.join("developer-support");
    std::fs::create_dir_all(support.join("bin")).unwrap();
    std::fs::write(support.join("web_check.swift"), "print(1)\n").unwrap();
    let tag = &digest(b"print(1)\n")[..16];
    let shipped = support.join(format!("bin/web_check-{tag}"));
    std::fs::write(&shipped, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&shipped, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let workspace = Workspace::new(&temp.0.join("p"), &HostConfig { python: python(), support_dir: Some(support.clone()) }).unwrap();
    assert_eq!(workspace.swift_tool("web_check", WorkspaceError::WebCheckUnavailable).unwrap(), shipped);
    // Another source (one that does not compile, so nothing lands in the real cache): the shipped
    // binary is not for it.
    std::fs::write(support.join("web_check.swift"), "print(\n").unwrap();
    assert_ne!(workspace.swift_tool("web_check", WorkspaceError::WebCheckUnavailable).ok(), Some(shipped));
}

/// First-install review, 2026-11-26: on a Mac without Node.js, install_package for npm answered
/// «zsh: command not found: npm». It says what is missing and what the person can do. Founder
/// decision 2026-11-29: it no longer sends the person to nodejs.org (it pinned that until then): a
/// Node.js request offers to download Node.js in the chat.
#[test]
fn installing_an_npm_package_without_node_says_node_is_missing() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("senza-node"));
    workspace.tools.node = None;
    let answer = workspace.install_offline("express", "npm", None, 60.0).unwrap();
    assert_eq!(answer["reason"], "missing_node", "{answer}");
    let detail = answer["detail"].as_str().unwrap();
    assert!(detail.contains("Node.js is not installed") && detail.contains("offer to download Node.js") && !detail.contains("nodejs.org"), "{answer}");
}

/// Founder decision 2026-11-29: no fixed wall-clock ceiling cuts a command that still prints or
/// computes (commands had 120 s, builds and background runs 600 s, and the sandbox refused any
/// longer limit). With no wall limit at all, a run that keeps printing or keeps computing runs to its
/// end; one that printed nothing and used no CPU for the idle window is stopped with the reason
/// `idle_stopped`, and its CPU limit is not one of cores + 2 seconds.
#[test]
fn only_a_silent_and_idle_run_is_stopped() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("idle"));
    workspace.idle_stop_s = 1.0;
    let run = |workspace: &mut Workspace, line: &str| workspace.run_shell(Some(line), None, f64::INFINITY, &crate::runs::Input::None).unwrap();
    let printing = run(&mut workspace, "for i in 1 2 3 4 5 6 7 8 9 10; do echo tick $i; sleep 0.4; done");
    assert!(printing.ok && printing.stdout.contains("tick 10"), "a run that prints runs to its end: {printing:?}");
    let computing = run(&mut workspace, "end=$(( $(date +%s) + 3 )); while [ $(date +%s) -lt $end ]; do :; done; echo computed");
    assert!(computing.ok && computing.stdout.contains("computed"), "a silent run that computes runs to its end: {computing:?}");
    let started = Instant::now();
    let waiting = run(&mut workspace, "echo waiting; sleep 60; echo never");
    assert!(!waiting.ok && waiting.timed_out && waiting.reason.as_deref() == Some(crate::exec::IDLE_STOPPED), "{waiting:?}");
    assert!(waiting.stdout.contains("waiting") && !waiting.stdout.contains("never"), "{waiting:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "stopped after the idle window, not after a minute: {:?}", started.elapsed());
    assert!(crate::exec::cpu_limit(f64::INFINITY) == libc::RLIM_INFINITY);
    let long = run(&mut workspace, "echo 1");
    assert!(long.ok, "an infinite limit is a valid one: {long:?}");
    assert!(workspace.run_shell(Some("echo 1"), None, 3600.0, &crate::runs::Input::None).unwrap().ok, "so is an hour");
}

/// Take x050rc1 (2026-12-05): a foreground server the job moves to the background once it listens
/// waits for visitors without printing or computing; the idle stop is lifted while it runs, as an
/// explicit background run never had it. A run whose lift is not set is still stopped.
#[test]
fn a_run_whose_idle_stop_is_lifted_while_it_runs_is_not_stopped() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("lifted"));
    workspace.idle_stop_s = 1.0;
    let lifted = crate::exec::Event::new();
    workspace.idle_lifted = Some(lifted.clone());
    let lift = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        lifted.set();
    });
    let quiet = workspace.run_shell(Some("echo listening; sleep 3; echo done"), None, f64::INFINITY, &crate::runs::Input::None).unwrap();
    lift.join().unwrap();
    assert!(quiet.ok && quiet.stdout.contains("done") && quiet.reason.is_none(), "{quiet:?}");
    workspace.idle_lifted = Some(crate::exec::Event::new());
    let waiting = workspace.run_shell(Some("echo waiting; sleep 30; echo never"), None, f64::INFINITY, &crate::runs::Input::None).unwrap();
    assert_eq!(waiting.reason.as_deref(), Some(crate::exec::IDLE_STOPPED), "{waiting:?}");
}

/// Audit 2026-11-29: every sandboxed command had a 64 MB file-size limit and Python, which ignores
/// SIGXFSZ, died with «File too large» and no word of the limit. The strict sandbox keeps the limit
/// and names it; a normal terminal (protected) writes files of any size, as on the Mac.
#[test]
fn a_file_size_limit_is_named_and_a_normal_terminal_has_none() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("big"));
    let line = "python3 -c \"open('build/big.bin','wb').write(b'x' * (70 << 20))\"";
    let strict = workspace.run_shell(Some(line), None, 120.0, &crate::runs::Input::None).unwrap();
    assert!(!strict.ok && strict.stderr.contains("file-size limit") && strict.stderr.contains("64 MB"), "{strict:?}");
    workspace.set_terminal(crate::terminal::Terminal::Protected);
    let protected = workspace.run_shell(Some(line), None, 120.0, &crate::runs::Input::None).unwrap();
    assert!(protected.ok, "{protected:?}");
    assert_eq!(std::fs::metadata(temp.0.join("big/build/big.bin")).unwrap().len(), 70 << 20);
}

/// Audit 2026-11-29: the venv the host makes before the first Python command was given 180 s, and one
/// cut half-way was never made again (its python existed). Now it has no wall clock, and a venv the
/// host began and did not finish is made again; a venv the model made is left alone.
#[test]
fn an_unfinished_venv_of_the_host_is_made_again() {
    let temp = Temp::new();
    let root = temp.0.join("venv");
    let mut workspace = open(&root);
    workspace.set_terminal(crate::terminal::Terminal::Protected);
    workspace.write_file("main.py", "print('ok')\n").unwrap();
    std::fs::create_dir_all(root.join("build/venv/bin")).unwrap();
    std::fs::write(root.join("build/venv/bin/python"), "#!/bin/sh\nexit 3\n").unwrap();
    std::fs::write(root.join(".earendel/venv-making"), "making build/venv\n").unwrap();
    let ran = workspace.run_shell(Some("python3 main.py"), None, 300.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.contains("ok"), "{ran:?}");
    assert!(!root.join(".earendel/venv-making").exists(), "made to its end");
    assert!(root.join("build/venv/pyvenv.cfg").exists(), "a real venv now");
    // A venv the model made (no mark) is not touched.
    std::fs::write(root.join("build/venv/model-note.txt"), "mine\n").unwrap();
    let again = workspace.run_shell(Some("python3 main.py"), None, 300.0, &crate::runs::Input::None).unwrap();
    assert!(again.ok && root.join("build/venv/model-note.txt").exists(), "{again:?}");
}

/// Audit 2026-11-29: a shell line over 8,192 characters (a here-document that writes a file) came
/// back as a bare `invalid_command`. A line holds up to 64 KiB now, and a longer one is refused as
/// `command_too_long`.
#[test]
fn a_long_shell_line_runs_and_a_too_long_one_says_so() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("long"));
    let body = "x".repeat(20_000);
    let line = format!("cat > build/out.txt <<'EOF'\n{body}\nEOF\nwc -c < build/out.txt");
    let ran = workspace.run_shell(Some(&line), None, 60.0, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.trim() == "20001", "{ran:?}");
    let too_long = "x".repeat(crate::workspace::MAX_SHELL_CHARS + 1);
    let refused = workspace.run_shell(Some(&too_long), None, 60.0, &crate::runs::Input::None).unwrap();
    assert_eq!(refused.reason.as_deref(), Some("command_too_long"), "{refused:?}");
    assert_eq!(workspace.run_shell(Some(""), None, 60.0, &crate::runs::Input::None).unwrap().reason.as_deref(), Some("invalid_command"));
}

/// Review of the idle stop: a worker that left the run's process group (a new session) and computes
/// silently, while the program waits for it, is the run's work too: the run is not stopped as idle.
#[test]
fn a_worker_outside_the_process_group_keeps_its_run_alive() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("worker"));
    workspace.idle_stop_s = 1.0;
    workspace.write_file("work.py", "import os, time\npid = os.fork()\nif pid == 0:\n    os.setsid()\n    end = time.time() + 3\n    while time.time() < end:\n        pass\n    os._exit(0)\nos.waitpid(pid, 0)\nprint('done')\n").unwrap();
    let ran = workspace.run_shell(Some("python3 work.py"), None, f64::INFINITY, &crate::runs::Input::None).unwrap();
    assert!(ran.ok && ran.stdout.contains("done"), "{ran:?}");
}

/// Opens `page` as a browser does from the file system, in Node: each `<script src>` is read from
/// the disk relative to the page (an address with a scheme cannot load) and every script runs in
/// one global. Prints `document.title`, or the first failure.
const OPEN_FROM_DISK: &str = r#"
const fs = require('fs'), path = require('path'), vm = require('vm');
const page = process.argv[2], html = fs.readFileSync(page, 'utf8');
const context = vm.createContext({ document: { title: '' } });
try {
  for (const m of html.matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/g)) {
    const src = (m[1].match(/src\s*=\s*["']([^"']+)["']/) || [])[1];
    if (src !== undefined && /^[a-z][a-z0-9+.-]*:|^\/\//i.test(src)) throw new Error('cannot load ' + src);
    vm.runInContext(src === undefined ? m[2] : fs.readFileSync(path.join(path.dirname(page), src), 'utf8'), context);
  }
  console.log(context.document.title);
} catch (e) { console.log('failed: ' + e.message); }
"#;

/// Live 2026-11-29 (prova-dal-vivo J1, the ringed planet): the page worked in Earendel's side
/// browser, but its index.html, opened in an ordinary browser as the delivery says, was black: it
/// named `earendel:three/…`, an address only the host's packager understands. A delivered page now
/// carries the library as a real file of the project, named by a relative path; the files are held
/// apart from the sources (603 KB would pass the size of one source and fill the model's listing).
#[test]
fn a_page_naming_an_earendel_library_is_delivered_with_the_file_inside() {
    let temp = Temp::new();
    let mut ws = open(&temp.0.join("planet"));
    let root = temp.0.join("planet");
    let top = r#"<!doctype html><title>t</title><script src="earendel:three/r128/three.min.js"></script><script src='earendel:three/r128/OrbitControls.js'></script><script>document.title = THREE.REVISION + typeof THREE.OrbitControls</script>"#;
    let nested = r#"<!doctype html><script src="earendel:three/r128/three.min.js"></script><script>document.title = THREE.REVISION</script>"#;
    let note = "earendel:three/r128/three.min.js is not a page\n";
    ws.write_file("index.html", top).unwrap();
    ws.write_file("pages/moon.html", nested).unwrap();
    ws.write_file("notes.txt", note).unwrap();
    let brought = ws.bring_libraries().unwrap();
    for path in ["index.html", "pages/moon.html", "vendor/three-r128/three.min.js", "vendor/three-r128/OrbitControls.js"] {
        assert!(brought.iter().any(|p| p == path), "{path} in {brought:?}");
    }
    let raw = |p: &str| std::fs::read(root.join(p)).unwrap();
    let page = String::from_utf8(raw("index.html")).unwrap();
    let moon = String::from_utf8(raw("pages/moon.html")).unwrap();
    assert!(page.contains(r#"src="vendor/three-r128/three.min.js""#) && page.contains(r#"src="vendor/three-r128/OrbitControls.js""#), "{page}");
    assert!(moon.contains(r#"src="../vendor/three-r128/three.min.js""#), "{moon}");
    for text in [&page, &moon] {
        assert!(!text.contains("earendel:") && !text.contains("http"), "nothing refers to earendel: or the network: {text}");
    }
    assert_eq!(raw("notes.txt"), note.as_bytes(), "only pages are rewritten");
    for (name, bytes) in crate::offline_html::library_files() {
        assert_eq!(raw(&format!("vendor/three-r128/{name}")), bytes, "{name}");
    }
    let listed: Vec<String> = ws.sources().unwrap().into_iter().map(|row| row.path).collect();
    assert_eq!(listed, ["index.html", "notes.txt", "pages/moon.html"], "the library is not a source");
    // Opened from the file system, as a person opens the delivered file.
    if let Some(node) = crate::workspace::which("node") {
        let runner = temp.0.join("open-from-disk.js");
        std::fs::write(&runner, OPEN_FROM_DISK).unwrap();
        for (file, title) in [("index.html", "128function"), ("pages/moon.html", "128")] {
            let out = std::process::Command::new(&node).arg(&runner).arg(root.join(file)).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), title, "{file}: {}", String::from_utf8_lossy(&out.stderr));
        }
        // The check itself: the old page, opened from disk, cannot load.
        std::fs::write(temp.0.join("old.html"), top).unwrap();
        let out = std::process::Command::new(&node).arg(&runner).arg(temp.0.join("old.html")).output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("failed: cannot load earendel:"));
    } else {
        eprintln!("SKIPPED (open from disk): node unavailable");
    }
    // Earendel's own exits still serve one standalone page.
    let served = String::from_utf8(crate::offline_html::package("pages/moon.html", moon.clone().into_bytes(), crate::MAX_ARCHIVE_BYTES).unwrap()).unwrap();
    assert!(served.contains("data:text/javascript;base64,") && !served.contains("vendor/three-r128"), "the served copy stands alone");
    // Once in place, nothing changes; a page written with the relative path gets the files too.
    assert!(ws.bring_libraries().unwrap().is_empty());
    let mut fresh = open(&temp.0.join("fresh"));
    let told = r#"<!doctype html><script src="vendor/three-r128/three.min.js"></script>"#;
    fresh.write_file("index.html", told).unwrap();
    let brought = fresh.bring_libraries().unwrap();
    assert!(!brought.iter().any(|p| p == "index.html") && brought.iter().any(|p| p == "vendor/three-r128/three.min.js"), "{brought:?}");
    assert_eq!(std::fs::read(temp.0.join("fresh/index.html")).unwrap(), told.as_bytes());
    // A project whose pages use no library gets nothing.
    let mut plain = open(&temp.0.join("plain"));
    plain.write_file("index.html", "<!doctype html><p>three little pigs</p>").unwrap();
    assert!(plain.bring_libraries().unwrap().is_empty() && !temp.0.join("plain/vendor").exists());
}

/// Rustup dispatches by the invoked filename. Its cargo launcher pins the project toolchain for
/// child compilers, even when dependencies carry a different rust-toolchain.toml.
#[test]
fn open_cargo_checks_keep_the_project_rustup_launchers() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    workspace.set_terminal(crate::terminal::Terminal::Open);
    let bin = temp.0.join("bin");
    std::fs::create_dir(&bin).unwrap();
    // A multicall executable stands in for rustup; selecting a compiler at discovery time
    // would bypass these front doors or make the tools appear unavailable.
    std::fs::copy("/usr/bin/true", bin.join("rustup")).unwrap();
    for tool in ["cargo", "rustc"] {
        std::os::unix::fs::symlink("rustup", bin.join(tool)).unwrap();
    }
    workspace.tools = workspace.open_tools_on(bin.to_str().unwrap());
    for profile in ["cargo_build", "cargo_test"] {
        let (commands, _) = workspace.commands_for(profile, "").unwrap();
        assert_eq!(Path::new(&commands[0][0]), bin.join("cargo"));
    }
    assert_eq!(workspace.tools.rustc.as_deref(), bin.join("rustc").to_str());
}

/// Founder decision 2026-11-29 (open is the default): at the open level python3 is the person's own.
/// Apple's /usr/bin/python3 counts only with the developer tools; without them (or with no python3)
/// python is missing, so the job offers Apple's tools instead of running commands on the host's
/// Python while the person's terminal has none. A refresh finds Apple's tools again (after
/// `xcode-select --install`), and leaving the open level puts the host's tools back.
#[test]
fn the_open_levels_python_is_the_persons_or_missing() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("open-python"));
    let host_python = workspace.tools.python.clone();
    workspace.sdk = None;
    let bare = workspace.open_tools_on("/usr/bin:/bin");
    assert_eq!(bare.python, "", "only Apple's stub, no developer tools: missing");
    assert_eq!(workspace.open_tools_on("/nowhere").python, "", "no python3 at all: missing");
    workspace.sdk = crate::workspace::developer_tools().0;
    if workspace.sdk.is_some() {
        let python = workspace.open_tools_on("/usr/bin:/bin").python;
        assert!(Path::new(&python).is_file());
        assert_ne!(python, "/usr/bin/python3");
    }
    workspace.sdk = None;
    workspace.set_terminal(crate::terminal::Terminal::Open);
    workspace.refresh_tools();
    let (sdk, clang) = crate::workspace::developer_tools();
    assert_eq!((workspace.sdk.clone(), workspace.tools.clang.clone()), (sdk, clang), "the refresh asks xcrun again");
    workspace.set_terminal(crate::terminal::Terminal::Protected);
    assert_eq!(workspace.tools.python, host_python, "the host's tools are back");
}

/// A delivered page that names the pinned Three.js r128 on a CDN (unpkg, jsDelivr, cdnjs, as a
/// model copies it, with cdnjs's integrity and crossorigin) kept that address in the project file:
/// opened outside Earendel it needed the internet. The finish step now points it at the project's own
/// copy, as it does an `earendel:three/…` address; another version, a module script or an integrity
/// that does not match the pinned bytes keeps its address.
#[test]
fn a_page_naming_the_pinned_library_on_a_cdn_is_delivered_with_the_file_inside() {
    use base64::Engine as _;
    use sha2::Digest as _;
    let temp = Temp::new();
    let root = temp.0.join("cdn");
    let mut ws = open(&root);
    let (three, controls) = (crate::offline_html::library_files()[0].1, crate::offline_html::library_files()[1].1);
    let sri = format!("sha512-{}", base64::engine::general_purpose::STANDARD.encode(sha2::Sha512::digest(three)));
    let top = format!(r#"<!doctype html><title>t</title><script src="https://cdnjs.cloudflare.com/ajax/libs/three.js/r128/three.min.js" integrity="{sri}" crossorigin="anonymous" referrerpolicy="no-referrer"></script><script src="https://cdn.jsdelivr.net/npm/three@0.128.0/examples/js/controls/OrbitControls.js"></script><script>document.title = THREE.REVISION + typeof THREE.OrbitControls</script>"#);
    let nested = r#"<!doctype html><script src=" https://unpkg.com/three@0.128.0/build/three.min.js "></script><script src="https://unpkg.com/three@0.128.0/examples/js/controls/OrbitControls.js"></script><script>document.title = THREE.REVISION</script>"#;
    let kept = r#"<!doctype html><script src="https://unpkg.com/three@0.129.0/build/three.min.js"></script><script type="module" src="https://unpkg.com/three@0.128.0/build/three.min.js"></script><script src="https://cdn.jsdelivr.net/npm/three@0.128.0/build/three.min.js" integrity="sha512-incorrect"></script>"#;
    ws.write_file("index.html", &top).unwrap();
    ws.write_file("pages/moon.html", nested).unwrap();
    ws.write_file("other.html", kept).unwrap();
    let brought = ws.bring_libraries().unwrap();
    for path in ["index.html", "pages/moon.html", "vendor/three-r128/three.min.js", "vendor/three-r128/OrbitControls.js"] {
        assert!(brought.iter().any(|p| p == path), "{path} in {brought:?}");
    }
    let raw = |p: &str| String::from_utf8(std::fs::read(root.join(p)).unwrap()).unwrap();
    let (page, moon) = (raw("index.html"), raw("pages/moon.html"));
    assert!(page.contains(r#"src="vendor/three-r128/three.min.js""#) && page.contains(r#"src="vendor/three-r128/OrbitControls.js""#), "{page}");
    assert!(moon.contains(r#"src="../vendor/three-r128/three.min.js""#) && moon.contains(r#"src="../vendor/three-r128/OrbitControls.js""#), "{moon}");
    for text in [&page, &moon] {
        assert!(!text.contains("http") && !text.contains("integrity") && !text.contains("crossorigin"), "nothing loads from the network, nothing asks for CORS: {text}");
    }
    assert!(page.contains("referrerpolicy"), "other attributes stay: {page}");
    assert_eq!(raw("other.html"), kept, "another version, a module, a mismatched integrity keep their address");
    assert_eq!(std::fs::read(root.join("vendor/three-r128/three.min.js")).unwrap(), three);
    assert_eq!(std::fs::read(root.join("vendor/three-r128/OrbitControls.js")).unwrap(), controls);
    // Opened from the file system, as a person opens the delivered file.
    if let Some(node) = crate::workspace::which("node") {
        let runner = temp.0.join("open-from-disk.js");
        std::fs::write(&runner, OPEN_FROM_DISK).unwrap();
        for (file, title) in [("index.html", "128function"), ("pages/moon.html", "128")] {
            let out = std::process::Command::new(&node).arg(&runner).arg(root.join(file)).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), title, "{file}: {}", String::from_utf8_lossy(&out.stderr));
        }
    } else {
        eprintln!("SKIPPED (open from disk): node unavailable");
    }
    assert!(ws.bring_libraries().unwrap().is_empty(), "once in place, nothing changes");
}

/// Founder decision 2026-11-30: at the open level a check runs the project's own command, as a
/// developer types it in the project folder: `cargo test` on the project as it is (no checked copy,
/// no refusal of build scripts, no proxy or offline mirror), `npm test` when package.json has a test
/// script, the project's own venv for python_test. The fenced levels keep theirs.
#[test]
fn at_the_open_level_the_checks_run_the_projects_own_commands() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("open-checks"));
    workspace.write_file("Cargo.toml", "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nserde = { version = \"1\", features = [\"derive\"] }\n").unwrap();
    workspace.write_file("build.rs", "fn main() {}\n").unwrap();
    workspace.write_file("package.json", "{\"scripts\": {\"test\": \"jest\"}}").unwrap();
    workspace.set_terminal(crate::terminal::Terminal::Open);
    if workspace.tool_path("cargo").is_some() {
        let (commands, _) = workspace.commands_for("cargo_test", "").unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!(&commands[0][1..], ["test", "--quiet"], "{commands:?}");
        assert!(!commands[0].iter().any(|a| a.contains("offline") || a.contains("proxy") || a.contains("manifest-path")), "{commands:?}");
        assert_eq!(&workspace.commands_for("cargo_build", "").unwrap().0[0][1..], ["build", "--quiet", "--bins"]);
    }
    if let Some(npm) = workspace.commands_for("node_test", "").ok().map(|c| c.0[0].clone()) {
        assert!(npm[0].ends_with("/npm") && npm[1..] == ["test"], "{npm:?}");
    }
    workspace.write_file("package.json", "{\"scripts\": {\"test\": \"echo \\\"Error: no test specified\\\" && exit 1\"}}").unwrap();
    assert!(workspace.commands_for("node_test", "").map(|c| !c.0[0].iter().any(|a| a.ends_with("/npm"))).unwrap_or(true), "npm's placeholder is no test script");
    std::fs::create_dir_all(workspace.root.path().join(".venv/bin")).unwrap();
    std::fs::write(workspace.root.path().join(".venv/bin/python"), "#!/bin/sh\n").unwrap();
    std::fs::create_dir_all(workspace.root.path().join("tests")).unwrap();
    let python = workspace.commands_for("python_test", "").unwrap().0[0][0].clone();
    assert!(python.ends_with("/.venv/bin/python"), "the project's own venv: {python}");
    workspace.set_terminal(crate::terminal::Terminal::Protected);
    let python = workspace.commands_for("python_test", "").unwrap().0[0][0].clone();
    assert!(!python.ends_with("/.venv/bin/python"), "a fenced level keeps its own: {python}");
}

/// Founder decision 2026-11-30: in the person's own terminal hidden and secret-looking names are
/// ordinary project files: written, listed, edited, deleted and rolled back by the job's tools. Only
/// a path outside the project or in the host's and tools' folders is refused, at every level; the
/// fenced levels keep refusing the names.
#[test]
fn at_the_open_level_hidden_names_are_ordinary_project_files() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("open-names"));
    workspace.set_terminal(crate::terminal::Terminal::Open);
    for path in [".gitignore", ".env", ".env.example", ".eslintrc", ".github/workflows/ci.yml", ".vscode/settings.json", "credentials.json"] {
        workspace.write_file(path, "x\n").unwrap_or_else(|e| panic!("{path}: {e:?}"));
        assert_eq!(workspace.read_file(path).unwrap(), "x\n", "{path}");
    }
    let listed: Vec<String> = workspace.sources().unwrap().into_iter().map(|r| r.path).collect();
    assert!(listed.contains(&".vscode/settings.json".to_string()) && listed.contains(&".env".to_string()), "{listed:?}");
    workspace.write_file(".env", "y\n").unwrap();
    workspace.rollback_file(".env").unwrap();
    assert_eq!(workspace.read_file(".env").unwrap(), "x\n");
    workspace.delete_file(".vscode/settings.json").unwrap();
    for path in ["../outside", ".earendel/history/x", "build/app", "node_modules/a.js"] {
        assert!(workspace.write_file(path, "x\n").is_err(), "{path}");
    }
    workspace.set_terminal(crate::terminal::Terminal::Protected);
    assert!(workspace.write_file(".env.local", "x\n").is_err(), "a fenced level keeps refusing the name");
}

/// Founder, 2026-11-30: at the open level a test run whose summary is out and which then sits silent
/// and idle (a server or timer its tests left open) is ended after a short while: the summary is the
/// result, and the model is told in one sentence why the run did not exit by itself.
#[test]
fn a_test_run_that_does_not_exit_after_its_summary_is_ended_with_its_verdict() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("after-summary"));
    workspace.set_terminal(crate::terminal::Terminal::Open);
    for (summary, ok) in [("Tests:       2 passed, 2 total", true), ("Tests:       1 failed, 1 passed, 2 total", false)] {
        let started = std::time::Instant::now();
        let ran = workspace.run_shell(Some(&format!("echo '{summary}'; sleep 120")), None, 300.0, &crate::runs::Input::None).unwrap();
        assert!(started.elapsed().as_secs() < 60, "ended after its summary, not at the idle stop: {:?}", started.elapsed());
        assert_eq!(ran.reason.as_deref(), Some(crate::exec::STOPPED_AFTER_SUMMARY), "{ran:?}");
        assert_eq!(ran.ok, ok, "the summary is the verdict: {ran:?}");
        assert!(ran.stderr.contains("did not exit by itself") && ran.stderr.contains("server"), "{}", ran.stderr);
    }
}

#[test]
fn the_runners_final_summaries_are_recognised() {
    use crate::exec::final_test_summary as v;
    assert_eq!(v("PASS a.test.js\nTests:       3 passed, 3 total\nTime: 1 s"), Some(false));
    assert_eq!(v("      Tests  1 failed | 2 passed (3)"), Some(true));
    assert_eq!(v("\u{2139} tests 2\n\u{2139} pass 2\n\u{2139} fail 0"), Some(false));
    assert_eq!(v("  2 passing (5ms)\n  1 failing"), Some(true));
    assert_eq!(v("===== 3 passed in 0.02s ====="), Some(false));
    assert_eq!(v("Ran 2 tests in 0.001s\n\nOK"), Some(false));
    assert_eq!(v("test result: FAILED. 1 passed; 1 failed;"), Some(true));
    assert_eq!(v("listening on 3000"), None);
}

#[test]
#[cfg(target_os = "macos")]
fn admission_survives_a_removed_launch_tmpdir() {
    use crate::terminal::Terminal;
    const CHILD: &str = "EARENDEL_TEST_REMOVED_LAUNCH_TMPDIR";
    if std::env::var_os(CHILD).is_some() {
        let gone = std::env::temp_dir();
        assert!(!gone.exists());
        let config = HostConfig { python: python(), support_dir: None };
        for level in [Terminal::Open, Terminal::Protected, Terminal::Strict] {
            let root = std::env::current_dir().unwrap().join(format!("{level:?}"));
            let mut workspace = Workspace::new_at(&root, &config, level).unwrap();
            let result = workspace.admission().unwrap();
            assert_eq!(result["ok"], true, "{level:?} {result}");
            assert_eq!(result["probes"].as_array().unwrap().len(), 4);
            let session = root.join(".earendel-tmp/session");
            std::fs::create_dir(&session).unwrap();
            assert!(crate::probe::probe(&workspace.sandbox(), &session, false, false, false, false, &[]).unwrap());
            assert!(!gone.exists(), "must not recreate an inherited path");
        }
        return;
    }
    let temp = Temp::new();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "workspace_tests::admission_survives_a_removed_launch_tmpdir"])
        .current_dir(&temp.0)
        .env(CHILD, "1")
        .env("TMPDIR", temp.0.join("removed").join("tmp"))
        .output().unwrap();
    let log = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && log.contains("1 passed"), "{log}\n{}", String::from_utf8_lossy(&child.stderr));
}

#[test]
#[cfg(target_os = "macos")]
fn open_admission_with_apple_developer_python() {
    let temp = Temp::new();
    let mut workspace = open(&temp.0.join("project"));
    if workspace.sdk.is_none() {
        return;
    }
    workspace.set_terminal(crate::terminal::Terminal::Open);
    workspace.tools = workspace.open_tools_on("/usr/bin:/bin");
    assert_eq!(workspace.admission().unwrap()["ok"], true);
}

#[test]
fn declared_source_zip_does_not_duplicate_a_project_with_a_verified_build() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temp::new();
    let mut ws = open(&temp.0);
    ws.set_terminal(crate::terminal::Terminal::Protected);
    ws.write_file("main.c", "int main() { return 0; }").unwrap();
    let mut zip = crate::artifacts::ZipWriter::default();
    zip.add("main.c", b"int main() { return 0; }", 0o644).unwrap();
    let zip = zip.finish();
    let hash = digest(&zip);
    std::fs::write(temp.0.join("source.zip"), zip).unwrap();
    let app = temp.0.join("build/app");
    let bytes = b"\xcf\xfa\xed\xfe\x01\x02";
    std::fs::write(&app, bytes).unwrap();
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
    ws.record_artifact("build/app").unwrap();
    let (sealed, folded) = ws.export_project_zip(Some(("source.zip", &hash))).unwrap();
    assert!(folded);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(sealed)).unwrap();
    assert_eq!(zip.len(), 2);
    assert!(zip.by_name("main.c").is_ok());
    let mut rebuilt = Vec::new();
    zip.by_name("build/app").unwrap().read_to_end(&mut rebuilt).unwrap();
    assert_eq!(rebuilt, bytes);
    std::fs::write(temp.0.join("asset.bin"), b"\xffunique").unwrap();
    assert!(!ws.export_project_zip(Some(("source.zip", &hash))).unwrap().1);
}

#[test]
fn a_declared_project_archive_is_folded_only_when_all_other_files_match() {
    let dir = Temp::new();
    let mut ws = open(&dir.0);
    ws.set_terminal(crate::terminal::Terminal::Open);
    ws.write_file("start.py", "print(1)").unwrap();
    let mut asset = crate::artifacts::ZipWriter::default();
    asset.add("map.txt", b"level", 0o644).unwrap();
    let asset = asset.finish();
    std::fs::write(dir.0.join("asset.zip"), &asset).unwrap();
    for prefix in ["", "Workshop/"] {
        let mut archive = crate::artifacts::ZipWriter::default();
        for (name, data) in [("start.py", b"print(1)".as_slice()), ("asset.zip", &asset)] {
            archive.add(&format!("{prefix}{name}"), data, 0o644).unwrap();
        }
        let archive = archive.finish();
        let hash = digest(&archive);
        std::fs::write(dir.0.join("Workshop.zip"), archive).unwrap();
        let (snapshot, matched) = ws.export_project_zip(Some(("Workshop.zip", &hash))).unwrap();
        assert!(matched);
        let zip = zip::ZipArchive::new(std::io::Cursor::new(snapshot)).unwrap();
        assert_eq!(zip.file_names().collect::<std::collections::BTreeSet<_>>(),
            ["start.py", "asset.zip"].into_iter().collect());
        for declared in [None, Some(("Workshop.zip", "stale")), Some(("asset.zip", &digest(&asset)))] {
            assert!(!ws.export_project_zip(declared).unwrap().1);
        }
        ws.write_file("changes.txt", "new").unwrap();
        assert!(!ws.export_project_zip(Some(("Workshop.zip", &hash))).unwrap().1);
        std::fs::remove_file(dir.0.join("changes.txt")).unwrap();
    }
}

/// 0.5.0: the writers ask about one file instead of listing the project. Whatever a tree holds
/// (generated and hidden folders, links to files and folders, binary and oversized files, the
/// host's folders, library copies), the one-file answer is the listing's, for every path in it.
#[test]
fn the_one_file_answer_is_the_listings_answer_for_every_path() {
    let temp = Temp::new();
    let outside = temp.0.join("outside");
    std::fs::create_dir_all(outside.join("inner")).unwrap();
    std::fs::write(outside.join("inner/x.py"), "x = 1\n").unwrap();
    let root = temp.0.join("project");
    let mut workspace = open(&root);
    for level in [crate::terminal::Terminal::Protected, crate::terminal::Terminal::Open] {
        workspace.set_terminal(level);
        let files: &[(&str, &[u8])] = &[
            ("main.py", b"print(1)\n"), ("src/a/b.py", b"b = 2\n"), ("data/blob.bin", &[0, 0xff, 1]),
            ("node_modules/pkg/index.js", b"x\n"), ("src/node_modules/m.js", b"y\n"), (".github/ci.yml", b"on: push\n"),
            ("venv/lib/site.py", b"z\n"), ("build/out.txt", b"o\n"), (".hidden/h.txt", b"h\n"), ("docs/.env", b"K=1\n"),
            ("__pycache__/c.py", b"c\n"), ("src/README.md", b"# r\n"),
        ];
        for (path, bytes) in files {
            let full = root.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(&full, bytes).unwrap();
        }
        std::fs::write(root.join("big.txt"), "a".repeat(workspace.source_file_limit() + 1)).unwrap();
        let _ = std::os::unix::fs::symlink(&outside, root.join("linked"));
        let _ = std::os::unix::fs::symlink(outside.join("inner/x.py"), root.join("src/link.py"));
        let listed: Vec<String> = workspace.sources().unwrap().into_iter().map(|row| row.path).collect();
        let mut asked: Vec<String> = files.iter().map(|(p, _)| p.to_string()).collect();
        asked.extend(["big.txt", "linked/inner/x.py", "src/link.py", "missing.py", ".earendel/ARC.md"].map(String::from));
        for path in &asked {
            let one = workspace.listed_source(path);
            assert_eq!(one.is_some(), listed.contains(path), "{level:?} {path}: listing {listed:?}");
            if let Some(row) = one {
                assert_eq!(Some(&row), workspace.sources().unwrap().iter().find(|r| r.path == *path), "{path}");
            }
        }
    }
}

/// 0.5.0: what a listing knows about file contents is kept in the project between workspaces (a
/// job opens a new one): an unchanged file is not read again, a changed one is, whatever its size.
#[test]
fn file_hashes_outlive_the_workspace_and_a_changed_file_is_hashed_again() {
    let temp = Temp::new();
    let root = temp.0.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("kept.py"), "a = 1\n").unwrap();
    std::fs::write(root.join("changed.py"), "b = 1\n").unwrap();
    // Older than the racy window: their entries are written to the cache file.
    std::thread::sleep(Duration::from_millis(2100));
    let config = HostConfig { python: python(), support_dir: None };
    let first = Workspace::new_at(&root, &config, crate::terminal::Terminal::Open).unwrap();
    drop(first);
    let cache = root.join(crate::hash_cache::FILE);
    let text = std::fs::read_to_string(&cache).unwrap();
    assert_eq!(text.lines().count(), 2, "{text}");
    // A forged digest for the unchanged file proves the next workspace takes it from the cache.
    let forged = text.replace(&digest(b"a = 1\n"), &"f".repeat(64));
    std::fs::write(&cache, forged).unwrap();
    std::fs::write(root.join("changed.py"), "b = 2\n").unwrap();
    let second = Workspace::new_at(&root, &config, crate::terminal::Terminal::Open).unwrap();
    let rows = second.sources().unwrap();
    let sha = |p: &str| rows.iter().find(|r| r.path == p).unwrap().sha256.clone();
    assert_eq!(sha("kept.py"), "f".repeat(64));
    assert_eq!(sha("changed.py"), digest(b"b = 2\n"), "same size, new content: hashed again");
    // A malformed cache is ignored, never trusted in part.
    std::fs::write(&cache, "garbage\n").unwrap();
    let third = Workspace::new_at(&root, &config, crate::terminal::Terminal::Open).unwrap();
    assert_eq!(third.sources().unwrap().iter().find(|r| r.path == "kept.py").unwrap().sha256, digest(b"a = 1\n"));
}

/// A builder's copy (job crate `developer_builder`) at the open level is one clone of the project's
/// top entries: what the project holds, unlisted large files included, links kept as links, without
/// the host's folder, version control and dependencies. The fenced levels copy their listed files one
/// by one, so nothing they do not list (a link, a restricted name) reaches the host's folder.
#[test]
fn a_builders_copy_is_a_clone_of_the_tree_at_the_open_level() {
    use crate::snapshot::How;
    let temp = Temp::new();
    let root = temp.0.join("project");
    let outside = temp.0.join("outside.txt");
    std::fs::write(&outside, "secret\n").unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/dep")).unwrap();
    std::fs::write(root.join("src/main.py"), "print(1)\n").unwrap();
    std::fs::write(root.join(".git/HEAD"), "ref\n").unwrap();
    std::fs::write(root.join("node_modules/dep/index.js"), "x\n").unwrap();
    std::fs::write(root.join("large.bin"), vec![7u8; 40 * 1024 * 1024]).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("link.txt")).unwrap();
    let config = HostConfig { python: python(), support_dir: None };

    let open = Workspace::new_at(&root, &config, crate::terminal::Terminal::Open).unwrap();
    let (files, how) = open.clone_listed_into(".earendel/parts/a").unwrap();
    assert_eq!(how, How::Cloned);
    assert!(files >= 1);
    let copy = root.join(".earendel/parts/a");
    assert_eq!(std::fs::read_to_string(copy.join("src/main.py")).unwrap(), "print(1)\n");
    assert_eq!(std::fs::metadata(copy.join("large.bin")).unwrap().len(), 40 * 1024 * 1024, "an unlisted large file is in the copy");
    assert!(std::fs::symlink_metadata(copy.join("link.txt")).unwrap().file_type().is_symlink(), "a link stays a link");
    assert!(!copy.join(".git").exists() && !copy.join("node_modules").exists() && !copy.join(".earendel").exists());

    // Protected: its listed files, one by one; no link, no version control.
    let protected = Workspace::new_at(&root, &config, crate::terminal::Terminal::Protected).unwrap();
    protected.clone_listed_into(".earendel/parts/p").unwrap();
    let copy = root.join(".earendel/parts/p");
    assert_eq!(std::fs::read_to_string(copy.join("src/main.py")).unwrap(), "print(1)\n");
    assert!(std::fs::symlink_metadata(copy.join("link.txt")).is_err() && !copy.join(".git").exists());

    // Strict, on a project no job opened at a tolerant level: its listed files, one by one.
    let root = temp.0.join("strict");
    std::fs::create_dir_all(root.join("lib")).unwrap();
    std::fs::write(root.join("main.py"), "print(2)\n").unwrap();
    std::fs::write(root.join("lib/util.py"), "x = 1\n").unwrap();
    let strict = Workspace::new_at(&root, &config, crate::terminal::Terminal::Strict).unwrap();
    assert!(!strict.tolerant);
    strict.clone_listed_into(".earendel/parts/b").unwrap();
    let copy = root.join(".earendel/parts/b");
    assert_eq!(std::fs::read_to_string(copy.join("lib/util.py")).unwrap(), "x = 1\n");
    assert!(std::fs::symlink_metadata(&copy).unwrap().is_dir());
}

/// 0.5.0 session 5: the 128-file / 1 MB caps are Strict's fail-closed listing only. At the open
/// level a project of hundreds of files and several megabytes is listed whole, and the writer adds,
/// changes and deletes files in it; one source is bounded by its own size (8 MB), nothing else.
#[test]
fn the_open_level_has_no_file_count_or_total_size_cap() {
    let temp = Temp::new();
    let root = temp.0.join("project");
    for i in 0..300 {
        let dir = root.join(format!("pkg{}", i / 50));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("m{i}.py")), format!("# {i}\n{}\n", "x = 1\n".repeat(1700))).unwrap();
    }
    std::fs::write(root.join("big.py"), "y = 2\n".repeat(400_000)).unwrap(); // 2.4 MB, one source
    let config = HostConfig { python: python(), support_dir: None };
    let mut open = Workspace::new_at(&root, &config, crate::terminal::Terminal::Open).unwrap();
    let rows = open.sources().unwrap();
    assert_eq!(rows.len(), 301);
    assert!(rows.iter().map(|r| r.bytes).sum::<u64>() > 5 * 1024 * 1024);
    open.write_file("pkg9/new.py", "z = 3\n").unwrap();
    open.write_file("big.py", &"y = 3\n".repeat(400_000)).unwrap();
    open.delete_file("pkg0/m0.py").unwrap();
    assert_eq!(open.sources().unwrap().len(), 301);
    assert!(open.write_file("huge.py", &"#".repeat(crate::terminal::TOLERANT_MAX_FILE_BYTES + 1)).is_err(), "one source stays within its own size");

    // The same project at Strict is past its caps.
    let strict_root = temp.0.join("strict");
    std::fs::create_dir_all(&strict_root).unwrap();
    for i in 0..MAX_FILES {
        std::fs::write(strict_root.join(format!("m{i}.py")), "a = 1\n").unwrap();
    }
    let mut strict = Workspace::new_at(&strict_root, &config, crate::terminal::Terminal::Strict).unwrap();
    assert!(strict.write_file("one_more.py", "b = 1\n").is_err());
}

/// Live job on Django 5.1.4, 2026-12-04: the open level lists a hidden source
/// (`tests/migrations/test_migrations_private/.util.py`), and the project's archive read it back
/// with the fenced levels' rule and refused the whole delivery with `restricted_file`.
#[test]
fn the_open_levels_archive_holds_the_hidden_files_it_lists() {
    let temp = Temp::new();
    let root = temp.0.join("project");
    std::fs::create_dir_all(root.join("pkg")).unwrap();
    std::fs::write(root.join("main.py"), "print(1)\n").unwrap();
    std::fs::write(root.join("pkg/.util.py"), "X = 1\n").unwrap();
    let config = HostConfig { python: python(), support_dir: None };
    let open = Workspace::new_at(&root, &config, crate::terminal::Terminal::Open).unwrap();
    assert!(open.sources().unwrap().iter().any(|r| r.path == "pkg/.util.py"));
    let archive = open.export_zip().expect("the archive");
    assert!(zip_entries(&archive).iter().any(|(name, _)| name == "pkg/.util.py"));
}

#[test]
fn a_projects_agents_md_and_claude_md_are_read_for_the_job() {
    let temp = Temp::new();
    let ws = open(&temp.0);
    assert!(ws.agent_instructions().is_empty(), "none in a new project");
    std::fs::write(temp.0.join("AGENTS.md"), "Use tabs.\n").unwrap();
    std::fs::write(temp.0.join("CLAUDE.md"), "  \n").unwrap();
    assert_eq!(ws.agent_instructions(), vec![("AGENTS.md", "Use tabs.\n".to_string())], "an empty CLAUDE.md is skipped");
    std::fs::write(temp.0.join("CLAUDE.md"), "Run npm test.\n").unwrap();
    assert_eq!(ws.agent_instructions().len(), 2);
    std::fs::write(temp.0.join("AGENTS.md"), "x".repeat(crate::workspace::INSTRUCTIONS_LIMIT + 1)).unwrap();
    assert_eq!(ws.agent_instructions(), vec![("CLAUDE.md", "Run npm test.\n".to_string())], "an oversized file is left out");
}

#[test]
fn arc_md_is_in_view_in_a_built_project_and_hidden_in_an_imported_one() {
    let temp = Temp::new();
    std::fs::create_dir_all(temp.0.join(".earendel")).unwrap();
    std::fs::write(temp.0.join(".earendel/ARC.md"), "# old\n").unwrap();
    let mut ws = open(&temp.0);
    assert_eq!(ws.read_memory().unwrap().as_deref(), Some("# old\n"), "the hidden copy of earlier builds is read");
    ws.write_memory(Some("# ARC.md\nnew\n")).unwrap();
    assert_eq!(std::fs::read_to_string(temp.0.join("ARC.md")).unwrap(), "# ARC.md\nnew\n");
    assert!(!temp.0.join(".earendel/ARC.md").exists(), "one ARC.md per project");
    assert_eq!(ws.read_memory().unwrap().as_deref(), Some("# ARC.md\nnew\n"));

    let imported = Temp::new();
    std::fs::create_dir_all(imported.0.join(".earendel")).unwrap();
    std::fs::write(imported.0.join(".earendel/import.json"), "{}").unwrap();
    let mut ws = open(&imported.0);
    ws.write_memory(Some("# ARC.md\nmine\n")).unwrap();
    assert!(!imported.0.join("ARC.md").exists(), "the person's own folder gets no new file in view");
    assert_eq!(ws.read_memory().unwrap().as_deref(), Some("# ARC.md\nmine\n"));
}

#[test]
fn modern_three_keeps_the_requested_renderer_and_revision_per_page() {
    let temp = Temp::new();
    let mut ws = open(&temp.0);
    for (name, script) in [("webgl", "three.min.js"), ("gpu", "three.webgpu.min.js")] {
        let path = format!("pages/{name}.html");
        let page = format!("<script defer src='../vendor/three-r187/{script}'></script>");
        ws.write_file(&path, &page).unwrap();
        let packaged = crate::offline_html::package(&path, page.clone().into_bytes(), crate::MAX_ARCHIVE_BYTES).unwrap();
        let text = std::str::from_utf8(&packaged).unwrap();
        assert!(text.contains("data:text/javascript;base64,") && text.contains("Permission is hereby granted"));
        assert!(text.contains("defer") && !text.contains("vendor/three"));
        assert!(crate::offline_html::package(&path, page.clone().into_bytes(), packaged.len() - 1).is_err());
        let writes = ws.bring_libraries().unwrap();
        assert!(writes.contains(&format!("vendor/three-r187/{script}")));
        assert!(temp.0.join("vendor/three-r187/LICENSE").is_file());
        assert!(!temp.0.join("vendor/three-r128").exists());
        if name == "webgl" {
            assert!(!temp.0.join("vendor/three-r187/three.webgpu.min.js").exists());
        }
        let bytes = std::fs::read(temp.0.join(format!("vendor/three-r187/{script}"))).unwrap();
        use base64::Engine;
        assert!(text.contains(&base64::engine::general_purpose::STANDARD.encode(&bytes)));
        assert_eq!(std::fs::read_to_string(temp.0.join(path)).unwrap(), page);
        assert!(ws.bring_libraries().unwrap().is_empty());
    }
    ws.write_file("old.html", "<script src='earendel:three/r128/three.min.js'></script>").unwrap();
    ws.bring_libraries().unwrap();
    assert!(temp.0.join("vendor/three-r128/three.min.js").is_file());
    assert_eq!(ws.sources().unwrap().len(), 3);
}

#[test]
fn explicit_chat_inputs_are_available_to_work_but_not_exported_as_deliveries() {
    let temp = Temp::new();
    let mut ws = open(&temp.0.join("project"));
    ws.write_file("app.py", "print(2)").unwrap();
    let input = "earendel-inputs-0123456789abcdef0123456789abcdef/data.txt";
    ws.write_file(input, "confidential").unwrap();
    ws.write_file("earendel-inputs-example/demo.txt", "a normal source").unwrap();
    assert_eq!(ws.read_file(input).unwrap(), "confidential");
    for (prefix, bytes) in [
        ("", ws.export_zip().unwrap()),
        ("sources/", ws.export_source_zip("test_failed").unwrap().payload),
    ] {
        let rows = zip_rows(&bytes);
        assert!(rows.iter().any(|r| r.0 == format!("{prefix}app.py")));
        assert!(rows.iter().any(|r| r.0 == format!("{prefix}earendel-inputs-example/demo.txt")));
        assert!(!rows.iter().any(|r| r.0.contains("earendel-inputs-0123456789abcdef0123456789abcdef")), "an input became a delivery");
    }
}
