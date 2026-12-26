//! A single temporary Blender scene owned by an approved delegation.
//! Never join or stop an existing Blender instance.

use super::{
    blender_program, requirement, sha256_hex, Found, Layout, BLENDER_ADDON, BLENDER_PORT,
    BLENDER_TEAM,
};
use crate::language::pick;
use earendel_sandbox::policy::quote;
use rustix::process::{kill_process_group, Pid, Signal};
use std::fs;
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const STARTUP: Duration = Duration::from_secs(30);
static MANAGED: AtomicBool = AtomicBool::new(false);

/// Also true during startup and teardown. The connector must not let other
/// chats treat this short-lived scene as the person's interactive session.
pub fn managed() -> bool {
    MANAGED.load(Ordering::Acquire)
}

struct Lease;
impl Lease {
    fn take() -> Result<Self, String> {
        MANAGED
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| busy())
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        MANAGED.store(false, Ordering::Release);
    }
}

fn busy() -> String {
    pick(
        "La porta di Blender è già occupata.",
        "The Blender port is already in use.",
    )
    .into()
}

fn unavailable() -> String {
    pick(
        "La scena temporanea di Blender non è disponibile.",
        "The temporary Blender scene is unavailable.",
    )
    .into()
}

fn signed(program: &Path) -> bool {
    let mut verify = earendel_child::command("/usr/bin/codesign");
    verify
        .env_clear()
        .args(["--verify", "--strict", "--verbose=1"])
        .arg(format!("-R={}", requirement(BLENDER_TEAM)))
        .stdin(Stdio::null());
    let Ok(result) = verify.arg(program).output() else {
        return false;
    };
    if result.status.success() {
        return true;
    }
    // Blender 5.2 writes Python bytecode into its own Resources. Accept only
    // those additions, deny them to the child, then verify the signer again.
    // codesign puts the failure on stderr and the per-file list on stdout.
    let report = [result.stderr, result.stdout].concat();
    cache_additions_only(program, &String::from_utf8_lossy(&report))
        && earendel_child::command("/usr/bin/codesign")
            .env_clear()
            .args(["--verify", "--strict", "--ignore-resources"])
            .arg(format!("-R={}", requirement(BLENDER_TEAM)))
            .arg(program)
            .output()
            .is_ok_and(|s| s.status.success())
}

fn cache_additions_only(program: &Path, report: &str) -> bool {
    let Some(contents) = program.parent().and_then(Path::parent) else {
        return false;
    };
    let mut lines = report.lines();
    let header = format!(
        "{}: a sealed resource is missing or invalid",
        program.display()
    );
    let prefix = format!("file added: {}/Resources/", contents.display());
    lines.next() == Some(header.as_str())
        && lines.clone().next().is_some()
        && lines.all(|line| {
            line.strip_prefix(&prefix).is_some_and(|p| {
                p.contains("/python/lib/")
                    && p.ends_with(".pyc")
                    && Path::new(p)
                        .parent()
                        .is_some_and(|d| d.ends_with("__pycache__"))
            })
        })
}

/// A wildcard, another interface or a second owner is not a trusted service.
fn parse_listener(text: &str) -> Option<i32> {
    let mut lines = text.lines();
    let pid: i32 = lines.next()?.strip_prefix('p')?.parse().ok()?;
    // macOS lsof also emits the file descriptor for -Fpn.
    let mut name = lines.next()?;
    if let Some(fd) = name.strip_prefix('f') {
        fd.parse::<u32>().ok()?;
        name = lines.next()?;
    }
    (pid > 0 && name == format!("n127.0.0.1:{BLENDER_PORT}") && lines.next().is_none())
        .then_some(pid)
}

fn listener() -> Option<i32> {
    let output = earendel_child::command("/usr/sbin/lsof")
        .env_clear()
        .args([
            "-nP",
            &format!("-iTCP:{BLENDER_PORT}"),
            "-sTCP:LISTEN",
            "-Fpn",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_listener(std::str::from_utf8(&output.stdout).ok()?)
}

/// Inspect the listener without making a connection or reading the scene.
pub fn listening() -> bool {
    if managed() {
        return false;
    }
    let Some(process) = listener().and_then(crate::rea_adapter::identity) else {
        return false;
    };
    let Some(path) = process["executable"].as_str().map(Path::new) else {
        return false;
    };
    path.ends_with("Contents/MacOS/Blender") && signed(path) && !managed()
}

struct Home {
    path: PathBuf,
    identity: (u64, u64),
}

impl Home {
    fn new(work: &Path) -> Result<Self, String> {
        let path = work.join(format!("scene-{}", earendel_chat::store::new_id()));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|_| unavailable())?;
        let m = path.symlink_metadata().map_err(|_| unavailable())?;
        Ok(Self {
            path,
            identity: (m.dev(), m.ino()),
        })
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if self
            .path
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && (m.dev(), m.ino()) == self.identity)
        {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// Read and verify once. Never load the copy in the person's Blender profile.
fn addon(layout: &Layout) -> Result<Vec<u8>, String> {
    let invalid = || {
        pick(
            "Estensione MCP di Blender non verificata.",
            "Could not verify the Blender MCP extension.",
        )
        .to_string()
    };
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(layout.addon())
        .map_err(|_| invalid())?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(invalid());
    }
    let mut bytes = vec![];
    file.take(1024 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    if sha256_hex(&bytes) != BLENDER_ADDON.sha256 {
        return Err(invalid());
    }
    Ok(bytes)
}

/// Only the exact private folder created for this assignment by Copy::enable_exports.
fn valid_export(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    let Some(id) = parent
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("earendel-proposal-"))
    else {
        return false;
    };
    parent.parent() == Some(Path::new("/private/tmp"))
        && id.len() == 32
        && id.bytes().all(|b| b.is_ascii_hexdigit())
        && path.file_name().is_some_and(|s| s == "exports")
        && path.canonicalize().is_ok_and(|p| p == path)
        && [parent, path].iter().all(|p| {
            p.symlink_metadata().is_ok_and(|m| {
                m.is_dir()
                    && m.uid() == rustix::process::geteuid().as_raw()
                    && m.mode() & 0o077 == 0
            })
        })
}

fn policy(program: &Path, home: &Path, export: Option<&Path>) -> Result<String, String> {
    let q = |p: &Path| {
        p.to_str()
            .filter(|s| !s.chars().any(char::is_control))
            .map(quote)
            .ok_or_else(unavailable)
    };
    let contents = program
        .parent()
        .and_then(Path::parent)
        .ok_or_else(unavailable)?;
    let mut parents = Vec::new();
    for path in [home, contents].into_iter().chain(export) {
        for dir in path.ancestors().skip(1) {
            parents.push(format!("(literal {})", q(dir)?));
        }
    }
    let shared = match export {
        Some(path) if valid_export(path) => format!("(subpath {})", q(path)?),
        Some(_) => return Err(unavailable()),
        None => String::new(),
    };
    Ok(format!(
        r#"(version 1)
(deny default)
(allow process-exec (literal {program}))
(allow sysctl-read)
(allow file-read-metadata {parents} (subpath "/private/var/db"))
(allow file-read* (literal "/") (literal "/dev/null") (literal "/dev/random")
       (literal "/dev/urandom") (subpath "/usr/share") (subpath "/private/var/db/timezone")
       (subpath "/Library/Fonts"))
(allow file-read* file-map-executable (subpath "/System") (subpath "/usr/lib")
       (subpath "/private/var/db/dyld") (subpath {contents}))
(allow file-read* file-write* (subpath {home}) {shared})
(deny file-read* (regex #"/__pycache__/"))
(allow file-write* (literal "/dev/null"))
; Blender 5.2 probes Metal even under --background (MTLBackend::metal_is_supported).
(allow iokit-get-properties (iokit-registry-entry-class-prefix "AGXAcceleratorG")
       (iokit-property "model") (iokit-property "MetalPluginName")
       (iokit-property "MetalPluginClassName"))
(allow iokit-open (iokit-user-client-class "AGXDeviceUserClient")
       (iokit-user-client-class "IOGPUDeviceUserClient")
       (iokit-registry-entry-class-prefix "AGXAcceleratorG"))
(allow mach-lookup (global-name "com.apple.logd") (global-name "com.apple.system.opendirectoryd.libinfo")
       (global-name "com.apple.fonts") (global-name "com.apple.FontObjectsServer"))
(allow network-inbound (local tcp "localhost:{BLENDER_PORT}"))"#,
        program = q(program)?,
        contents = q(contents)?,
        home = q(home)?,
        parents = parents.join(" ")
    ))
}

fn command(
    guard: &Path,
    program: &Path,
    home: &Path,
    export: Option<&Path>,
) -> Result<Command, String> {
    let mut command = earendel_child::command(guard);
    command
        .process_group(0)
        .args([
            "guard",
            &std::process::id().to_string(),
            "--",
            "/usr/bin/sandbox-exec",
            "-p",
        ])
        .arg(policy(program, home, export)?)
        .arg(program)
        .args([
            "--background",
            "--factory-startup",
            "--disable-autoexec",
            "--online-mode",
            "--addons",
            "bl_ext.user_default.mcp",
            "--command",
            "blender_mcp",
            "--host",
            "127.0.0.1",
            "--port",
            &BLENDER_PORT.to_string(),
        ])
        .current_dir(home)
        .env_clear()
        .env("HOME", home)
        .env("CFFIXED_USER_HOME", home)
        .env("TMPDIR", format!("{}/", home.display()))
        .env("BLENDER_USER_RESOURCES", home)
        .env("BLENDER_USER_EXTENSIONS", home.join("extensions"))
        .env("LANG", "en_US.UTF-8")
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(command)
}

#[must_use]
pub struct Scene {
    guard: Child,
    program: PathBuf,
    pid: Option<i32>,
    _home: Home,
    _lease: Lease,
}

impl Scene {
    /// Recheck before each call, including after a write approval.
    pub fn is_live(&mut self) -> bool {
        if !matches!(self.guard.try_wait(), Ok(None)) {
            return false;
        }
        let Some(pid) = listener() else { return false };
        let Some(info) = crate::rea_adapter::identity(pid) else {
            return false;
        };
        let owner = self.guard.id();
        if self.pid.is_some_and(|p| p != pid)
            || info["ppid"] != owner
            || info["pgid"] != owner
            || info["executable"].as_str() != self.program.to_str()
        {
            return false;
        }
        self.pid = Some(pid);
        true
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        // The unreaped guard owns this private process group. Never signal a
        // PID obtained from the port, the filesystem or another application.
        if matches!(self.guard.try_wait(), Ok(None)) {
            if let Some(pid) = Pid::from_raw(self.guard.id() as i32) {
                let _ = kill_process_group(pid, Signal::KILL);
            }
            let _ = self.guard.kill();
            let _ = self.guard.wait();
        }
    }
}

pub fn launch(app: &Found, layout: &Layout) -> Result<Scene, String> {
    launch_with_export(app, layout, None)
}

/// Called only after the person agrees to this live turn. The bundled guard
/// also terminates its group on host loss, when Rust destructors cannot run.
pub fn launch_with_export(
    app: &Found,
    layout: &Layout,
    export: Option<&Path>,
) -> Result<Scene, String> {
    let guard = std::env::current_exe()
        .map_err(|_| unavailable())?
        .with_file_name("earendel-engine");
    start(
        app,
        layout,
        export,
        &guard,
        #[cfg(test)]
        None,
    )
}

fn start(
    app: &Found,
    layout: &Layout,
    export: Option<&Path>,
    guard: &Path,
    #[cfg(test)] log: Option<&Path>,
) -> Result<Scene, String> {
    let lease = Lease::take()?;
    if app.app.id != "blender" || super::newer(&app.version, "5.1").is_lt() || !layout.installed() {
        return Err(unavailable());
    }
    let program = blender_program(&app.path);
    if !program.canonicalize().is_ok_and(|p| p == program) || !signed(&program) {
        return Err(pick(
            "Firma di Blender non verificata.",
            "Could not verify Blender’s signature.",
        )
        .into());
    }
    let bytes = addon(layout)?;
    let work = layout.work();
    if !work.canonicalize().is_ok_and(|p| p == work) {
        return Err(unavailable());
    }
    let home = Home::new(&work)?;
    let extension = home.path.join("extensions/user_default/mcp");
    super::unzip(&bytes, &home.path, "mcp.zip", &extension, &[], &[]).map_err(|_| unavailable())?;
    let mut cmd = command(guard, &program, &home.path, export)?;
    #[cfg(test)]
    if let Some(log) = log {
        let output = fs::File::create_new(log).unwrap();
        cmd.stdout(output.try_clone().unwrap()).stderr(output);
    }
    // Probe with bind, never by sending a command to a potentially unrelated process.
    if std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, BLENDER_PORT)).is_err() {
        return Err(busy());
    }
    let child = cmd.spawn().map_err(|_| unavailable())?;
    let mut scene = Scene {
        guard: child,
        _home: home,
        _lease: lease,
        program,
        pid: None,
    };
    let start = Instant::now();
    while start.elapsed() < STARTUP && matches!(scene.guard.try_wait(), Ok(None)) {
        if scene.is_live() {
            return Ok(scene);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    #[cfg(test)]
    if let Some(log) = log {
        if let Ok(crash) = fs::read_to_string(scene._home.path.join("blender.crash.txt")) {
            use std::io::Write;
            let mut out = fs::OpenOptions::new().append(true).open(log).unwrap();
            for line in crash.lines().take(24) {
                writeln!(out, "{line}").unwrap();
            }
        }
    }
    Err(unavailable())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn scratch() -> Home {
        Home::new(&std::env::temp_dir().canonicalize().unwrap()).unwrap()
    }

    #[test]
    #[ignore = "explicit offline launch/drop of the signed Blender factory service"]
    fn signed_factory_service_opens_and_closes_without_a_client() {
        let input = |key| PathBuf::from(std::env::var_os(key).expect(key));
        let app = super::super::identify(&input("EARENDEL_TEST_BLENDER_APP")).unwrap();
        let guard = input("EARENDEL_TEST_ENGINE");
        assert!(earendel_child::command("/usr/bin/codesign")
            .env_clear()
            .args(["--verify", "--strict"])
            .arg(format!("-R={}", requirement("G82L8GHKMW")))
            .arg(&guard)
            .status()
            .unwrap()
            .success());
        let private = scratch();
        let layout = Layout {
            root: private.path.join("connectors/blender"),
        };
        fs::create_dir_all(layout.work()).unwrap();
        fs::create_dir_all(layout.addon().parent().unwrap()).unwrap();
        fs::create_dir_all(layout.server().join("blmcp")).unwrap();
        fs::copy(input("EARENDEL_TEST_BLENDER_ADDON"), layout.addon()).unwrap();
        // The MCP client is never run. Only the pinned extension is needed.
        for marker in [
            layout.receipt(),
            layout.launcher(),
            layout.server().join("blmcp/__init__.py"),
        ] {
            fs::File::create_new(marker).unwrap();
        }
        assert!(signed(&blender_program(&app.path)));
        assert!(addon(&layout).is_ok());
        let log = private.path.join("service.log");
        let mut scene = start(&app, &layout, None, &guard, Some(&log)).unwrap_or_else(|e| {
            panic!("{e}: {}", fs::read_to_string(&log).unwrap_or_default());
        });
        assert!(managed());
        assert!(!listening());
        assert!(scene.is_live());
        let pid = scene.pid.unwrap();
        let guard = scene.guard.id() as i32;
        assert_eq!(listener(), Some(pid));
        let home = scene._home.path.clone();
        drop(scene);
        assert!(!managed());
        assert!(!home.exists());
        assert!(crate::rea_adapter::identity(guard).is_none());
        for _ in 0..50 {
            if crate::rea_adapter::identity(pid).is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(crate::rea_adapter::identity(pid).is_none());
        assert!(listener().is_none());
        assert!(std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, BLENDER_PORT)).is_ok());
    }

    #[test]
    fn one_loopback_listener_only() {
        assert_eq!(parse_listener("p120\nn127.0.0.1:9876\n"), Some(120));
        assert_eq!(parse_listener("p79155\nf4\nn127.0.0.1:9876\n"), Some(79155));
        for invalid in [
            "",
            "p120\nf4\nn127.0.0.1:9876\nf5\nn*:9876",
            "p0\nn127.0.0.1:9876",
            "p120\nn*:9876",
            "p120\nn127.0.0.1:9877",
            "p120\nn127.0.0.1:9876\np121\nn*:9876",
        ] {
            assert_eq!(parse_listener(invalid), None);
        }
    }

    #[test]
    fn factory_scene_uses_only_the_private_home_and_one_loopback_listener() {
        let parent = scratch();
        let home = scratch();
        let program = Path::new("/Applications/Blender.app/Contents/MacOS/Blender");
        let cmd = command(Path::new("/bin/false"), program, &home.path, None).unwrap();
        let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
        assert!(args.ends_with(&[
            "--background",
            "--factory-startup",
            "--disable-autoexec",
            "--online-mode",
            "--addons",
            "bl_ext.user_default.mcp",
            "--command",
            "blender_mcp",
            "--host",
            "127.0.0.1",
            "--port",
            "9876"
        ]));
        assert_eq!(cmd.get_current_dir(), Some(home.path.as_path()));
        for (k, v) in cmd.get_envs() {
            assert!(matches!(
                k.to_str().unwrap(),
                "HOME"
                    | "CFFIXED_USER_HOME"
                    | "TMPDIR"
                    | "BLENDER_USER_EXTENSIONS"
                    | "BLENDER_USER_RESOURCES"
                    | "LANG"
                    | "PATH"
            ));
            if k != "LANG" && k != "PATH" {
                assert!(Path::new(v.unwrap()).starts_with(&home.path));
            }
        }
        let sb = args[args.iter().position(|a| *a == "-p").unwrap() + 1];
        assert!(sb.contains("(deny default)"));
        assert!(!sb.contains("network-outbound"));
        assert!(!sb.contains("process-fork"));
        assert!(!sb.contains("(subpath \"/Users\")"));
        assert!(!sb.contains("(subpath \"/private/tmp\")"));
        assert_eq!(sb.matches("network-inbound").count(), 1);
        assert!(sb.contains("(local tcp \"localhost:9876\")"));
        assert!(!sb.contains(parent.path.to_str().unwrap()));
        assert!(command(
            Path::new("/bin/false"),
            program,
            &home.path,
            Some(&parent.path)
        )
        .is_err());
    }

    #[test]
    fn only_a_private_export_directory_is_shared_and_never_deleted() {
        let root = Path::new("/private/tmp").join(format!(
            "earendel-proposal-{}",
            earendel_chat::store::new_id()
        ));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let export = root.join("exports");
        fs::DirBuilder::new().mode(0o700).create(&export).unwrap();
        assert!(valid_export(&export));
        assert!(!valid_export(&root));
        let home = scratch();
        let policy = policy(
            Path::new("/Applications/Blender.app/Contents/MacOS/Blender"),
            &home.path,
            Some(&export),
        )
        .unwrap();
        assert!(policy.contains(&format!("(subpath \"{}\")", export.display())));
        assert!(!policy.contains(&format!("(subpath \"{}\")", root.display())));
        drop(home);
        fs::remove_dir(&export).unwrap();
        let other = scratch();
        symlink(&other.path, &export).unwrap();
        assert!(!valid_export(&export));
        fs::remove_file(export).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn wrong_archive_or_signer_never_start_a_scene() {
        let exe = Path::new("/B.app/Contents/MacOS/Blender");
        let cache = "/B.app/Contents/MacOS/Blender: a sealed resource is missing or invalid\nfile added: /B.app/Contents/Resources/5.2/python/lib/module/__pycache__/x.pyc\n";
        assert!(cache_additions_only(exe, cache));
        assert!(!cache_additions_only(exe, &cache.replace(".pyc", ".py")));
        assert!(!cache_additions_only(
            exe,
            &format!("{cache}file modified: /B.app/Contents/MacOS/Blender")
        ));
        let dir = scratch();
        let layout = Layout {
            root: dir.path.clone(),
        };
        fs::create_dir(dir.path.join("addon")).unwrap();
        fs::write(layout.addon(), b"not the pinned add-on").unwrap();
        assert!(addon(&layout).is_err());
        assert!(!signed(Path::new("/usr/bin/true")));
    }

    #[test]
    fn a_failed_start_reaps_its_own_group_and_cleans_the_home() {
        let home = scratch();
        let path = home.path.clone();
        let child = earendel_child::command("/bin/sleep")
            .arg("60")
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id();
        let scene = Scene {
            guard: child,
            _home: home,
            _lease: Lease::take().unwrap(),
            program: PathBuf::new(),
            pid: None,
        };
        assert!(managed());
        assert!(!listening());
        assert!(Lease::take().is_err());
        drop(scene);
        assert!(!managed());
        assert!(crate::rea_adapter::identity(pid as i32).is_none());
        assert!(!path.exists());
    }
}
