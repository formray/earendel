//! The host started by the shell with the launch's key (N12.31, chat protocol §4.6; core `host`).
//! Setup (`EARENDEL_SHELL_STARTS_HOST=1`) prepares only the engine and the models; then the shell
//! starts `earendel-host` the way `mac-setup.sh`'s `ensure_task_loop` did (same environment, log and
//! pid file, a session of its own) plus the key on a pipe at descriptor 3. A host it did not start
//! has no key: in a bundle the chat is never opened on one.

use crate::platform::Platform;
use crate::shell::Shell;
use earendel_shell_core::host::{self, Before, Key, Listener};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The host this run started: its pid and, once it ended, its exit code (None for a signal).
struct Child {
    pid: u32,
    ended: Arc<Mutex<Option<Option<i32>>>>,
}

pub struct Host {
    key: Key,
    /// The host binary: the bundle's `Resources/earendel-host`; in development
    /// `EARENDEL_SHELL_HOST_BIN`. None: the shell starts no host (development with a stand-in).
    bin: Option<PathBuf>,
    scripts: Option<PathBuf>,
    child: Mutex<Option<Child>>,
    /// One start or restart at a time (Try again racing a services restart would start two hosts).
    starting: Mutex<()>,
    /// A confirmation sheet is open (one at a time).
    pub confirming: std::sync::atomic::AtomicBool,
}

impl Host {
    pub fn new(platform: &dyn Platform) -> Host {
        let resources = platform.resources_dir();
        let bin = resources
            .as_ref()
            .map(|r| r.join("earendel-host"))
            .filter(|p| p.is_file())
            .or_else(|| std::env::var_os("EARENDEL_SHELL_HOST_BIN").map(PathBuf::from));
        let scripts = resources.or_else(|| std::env::var_os("EARENDEL_SCRIPTS_DIR").map(PathBuf::from));
        Host { key: Key::new(random_key()), bin, scripts, child: Mutex::new(None), starting: Mutex::new(()), confirming: Default::default() }
    }

    /// The shell starts the host (and setup must not).
    pub fn starts_host(&self) -> bool {
        self.bin.is_some()
    }

    /// The host binary, for its one-shot commands (`verification export`), with the scripts folder.
    pub fn tool(&self) -> Option<(&std::path::Path, Option<&std::path::Path>)> {
        self.bin.as_deref().map(|b| (b, self.scripts.as_deref()))
    }

    pub fn key(&self) -> Option<&Key> {
        self.bin.as_ref().map(|_| &self.key)
    }

    fn live_child(&self) -> Option<u32> {
        self.child.lock().unwrap().as_ref().filter(|c| c.ended.lock().unwrap().is_none()).map(|c| c.pid)
    }

    /// The host this run started ended: its exit code (None for a signal).
    pub fn ended(&self) -> Option<Option<i32>> {
        self.child.lock().unwrap().as_ref().and_then(|c| *c.ended.lock().unwrap())
    }

    /// A host with the key, started now or kept (`restarting`: replaced even if this run started it).
    /// Err: the sentence for the person.
    pub fn ensure(&self, shell: &Shell, restarting: bool) -> Result<(), String> {
        let Some(bin) = self.bin.clone() else { return Ok(()) };
        let _one = self.starting.lock().unwrap();
        let english = shell.notices.english();
        let ours = bin.canonicalize().ok();
        let mut restart = restarting;
        for _ in 0..3 {
            let listener = shell.platform.listener(shell.endpoint.port).map(|(pid, exe)| Listener {
                pid,
                ours: exe.canonicalize().ok().is_some_and(|e| Some(e) == ours),
                name: exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "?".into()),
            });
            match host::before_start(self.live_child(), listener.as_ref(), restart, shell.endpoint.port, english) {
                Before::Keep => return Ok(()),
                Before::Refuse(why) => return Err(why),
                Before::Replace(pid) => {
                    // Signalled only when its program is still this app's host binary.
                    let is_ours = shell.platform.executable(pid).and_then(|e| e.canonicalize().ok()).is_some_and(|e| Some(e) == ours);
                    if !is_ours {
                        return Err(format!("pid {pid} is no longer this app's host: not stopped"));
                    }
                    eprintln!("[earendel-shell] host: replacing pid {pid}");
                    stop(shell, pid, Duration::from_secs(20));
                    restart = false;
                }
                Before::Start => return self.spawn(shell, &bin),
            }
        }
        Err(if english { "The port could not be freed for Earendel's local service." } else { "Non è stato possibile liberare la porta per il servizio locale di Earendel." }.into())
    }

    fn spawn(&self, shell: &Shell, bin: &std::path::Path) -> Result<(), String> {
        let support = shell.support.clone();
        std::fs::create_dir_all(&support).map_err(|e| e.to_string())?;
        let log_path = support.join("task-loop.log");
        let log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).map_err(|e| e.to_string())?;
        let err = log.try_clone().map_err(|e| e.to_string())?;
        let root = std::env::var_os("EARENDEL_ROOT").map(PathBuf::from).unwrap_or_else(|| support.clone());
        let scripts = self.scripts.clone().unwrap_or_else(|| bin.parent().map(PathBuf::from).unwrap_or_default());
        let python = python(&scripts);
        let engine_settings = std::fs::read_to_string(support.join("model-engine.json")).ok();
        let model_engine_env = std::env::var("EARENDEL_MODEL_ENGINE").ok();
        let inherited_path = std::env::var("PATH").unwrap_or_default();
        let input = host::HostEnv {
            scripts: &scripts,
            support: &support,
            root: &root,
            python: python.as_ref().map(|(b, v)| (b.as_str(), v.as_str())),
            path: &inherited_path,
            bundled_python: scripts.join("python/bin/python3").is_file(),
            memory_gb: memory_gb(),
            app_version: env!("CARGO_PKG_VERSION"),
            embedded_engine: scripts.join("earendel-engine").is_file(),
            engine_settings: engine_settings.as_deref(),
            model_engine_env: model_engine_env.as_deref(),
            // An isolated test's own Open WebUI, never the person's (port and data).
            chat_port: std::env::var_os("EARENDEL_TEST_ISOLATION")
                .and_then(|_| std::env::var("EARENDEL_SHELL_CHAT_PORT").ok())
                .and_then(|p| p.parse().ok()),
            port: shell.endpoint.port,
        };
        let mut cmd = Command::new(bin);
        for (k, v) in host::host_env(&input) {
            cmd.env(k, v);
        }
        if let Some(path) = host::ssh_config(std::env::args_os().skip(1)) {
            cmd.env("EARENDEL_SSH_CONFIG", path);
        }
        cmd.stdin(Stdio::null()).stdout(log).stderr(err);
        let read = key_pipe(self.key.bytes())?;
        // SAFETY: only async-signal-safe calls between fork and exec (setsid, fcntl, dup2).
        unsafe {
            cmd.pre_exec(move || {
                libc::setsid();
                if read == host::KEY_FD {
                    // dup2 onto itself keeps close-on-exec: clear it instead.
                    if libc::fcntl(read, libc::F_SETFD, 0) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                } else if libc::dup2(read, host::KEY_FD) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let spawned = cmd.spawn();
        // SAFETY: our own descriptor, no longer needed here once the child has its copy.
        unsafe { libc::close(read) };
        let mut child = spawned.map_err(|e| e.to_string())?;
        let pid = child.id();
        let _ = std::fs::write(support.join("task-loop.pid"), format!("{pid}\n"));
        let engine_port = earendel_shell_core::engine::port(std::env::var("EARENDEL_ENGINE_PORT").ok().as_deref(), &shell.platform.support_dir());
        let _ = std::fs::write(support.join("task-loop.engine-port"), format!("{engine_port}\n"));
        let _ = std::fs::write(support.join("chat-mode"), "native\n");
        let ended: Arc<Mutex<Option<Option<i32>>>> = Arc::default();
        let reap = ended.clone();
        std::thread::spawn(move || {
            let code = child.wait().ok().and_then(|s| s.code());
            eprintln!("[earendel-shell] host: pid {pid} ended ({code:?})");
            *reap.lock().unwrap() = Some(code);
        });
        *self.child.lock().unwrap() = Some(Child { pid, ended });
        eprintln!("[earendel-shell] host: started pid {pid} with the key on fd {}", host::KEY_FD);
        Ok(())
    }

    /// The chat protocol the host speaks (`/system`'s `protocol`), read with the session token.
    pub fn protocol(&self, shell: &Shell) -> Option<String> {
        use earendel_shell_core::http::{self, Request};
        let token = earendel_shell_core::token::read(&shell.support)?;
        let reply = http::send(shell.endpoint, &Request::get("/earendel/chat/v1/system", Some(&token))).ok().filter(|r| r.status == 200)?;
        reply.json()?["protocol"].as_str().map(str::to_string)
    }

    /// Up to `limit` for the host to listen, as `ensure_task_loop` waited (it prepares its sessions
    /// before listening); a host that ended is not waited for.
    pub fn wait_listening(&self, shell: &Shell, limit: Duration) -> Result<(), String> {
        if self.bin.is_none() {
            return Ok(());
        }
        let start = Instant::now();
        loop {
            if let Some(why) = self.ended_reason(shell) {
                return Err(why);
            }
            let probe = earendel_shell_core::http::send(shell.endpoint, &earendel_shell_core::http::Request::get("/earendel/chat/v1/system", None));
            if !matches!(probe, Err(earendel_shell_core::http::HttpError::Refused)) {
                return Ok(());
            }
            if start.elapsed() >= limit {
                return Err(if shell.notices.english() {
                    "Earendel's local service did not start. Its log is in Application Support/Earendel/task-loop.log.".into()
                } else {
                    "Il servizio locale di Earendel non è partito. Il registro è in Application Support/Earendel/task-loop.log.".into()
                });
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Why the host this run started ended, for the setup page.
    pub fn ended_reason(&self, shell: &Shell) -> Option<String> {
        let code = self.ended()?;
        Some(host::exit_reason(code, &log_tail(&shell.support.join("task-loop.log")), shell.notices.english()))
    }

    /// Quit: stops the host this run started: its pid, whether it ended and after how long. None: this
    /// run started none (or it already ended).
    pub fn stop(&self, shell: &Shell, limit: Duration) -> Option<(u32, bool, u64)> {
        let pid = self.live_child()?;
        let start = Instant::now();
        let ended = stop(shell, pid, limit);
        Some((pid, ended, start.elapsed().as_millis() as u64))
    }
}

/// SIGTERM, then SIGKILL past `limit`. True when it ended.
fn stop(shell: &Shell, pid: u32, limit: Duration) -> bool {
    // SAFETY: plain syscalls on a pid checked by the caller to be this app's host.
    unsafe { libc::kill(pid as i32, libc::SIGTERM) };
    let start = Instant::now();
    while shell.platform.executable(pid).is_some() {
        if start.elapsed() >= limit {
            unsafe { libc::kill(pid as i32, libc::SIGKILL) };
            std::thread::sleep(Duration::from_millis(300));
            return shell.platform.executable(pid).is_none();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// The Mac's memory in GB (`sysctl hw.memsize`, as mac-setup.sh reads it).
fn memory_gb() -> u64 {
    let mut bytes: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    // SAFETY: the buffer is a u64 and `size` says so.
    let ok = unsafe { libc::sysctlbyname(c"hw.memsize".as_ptr(), (&mut bytes as *mut u64).cast(), &mut size, std::ptr::null_mut(), 0) } == 0;
    if ok {
        bytes / 1_073_741_824
    } else {
        64
    }
}

/// 32 bytes from the system's random source.
fn random_key() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).expect("the system's random source");
    bytes
}

/// A pipe holding the key: returns its read end (close-on-exec, so no other child inherits it).
fn key_pipe(key: &[u8; 32]) -> Result<i32, String> {
    let mut fds = [0i32; 2];
    // SAFETY: plain syscalls on descriptors made here.
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) == -1 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        for fd in fds {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        let written = libc::write(fds[1], key.as_ptr().cast(), key.len());
        libc::close(fds[1]);
        if written != key.len() as isize {
            libc::close(fds[0]);
            return Err("the key could not be written to its pipe".into());
        }
    }
    Ok(fds[0])
}

/// The interpreter setup would give the host: the bundle's own, else `python3` on PATH; with its version.
fn python(scripts: &std::path::Path) -> Option<(String, String)> {
    let bundled = scripts.join("python/bin/python3");
    let bin = if bundled.is_file() { bundled.to_string_lossy().into_owned() } else { "python3".to_string() };
    let out = Command::new(&bin).args(["-B", "-c", "import asyncio, platform, ssl, sys; assert sys.version_info >= (3, 10); print(platform.python_version())"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let version = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let bin = if bin == "python3" {
        let which = Command::new("/usr/bin/which").arg("python3").output().ok()?;
        String::from_utf8_lossy(&which.stdout).trim().to_string()
    } else {
        bin
    };
    Some((bin, version))
}

/// The last 2 KB of the host's log.
fn log_tail(path: &std::path::Path) -> String {
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = f.seek(SeekFrom::Start(len.saturating_sub(2048)));
    let mut bytes = Vec::new();
    let _ = f.read_to_end(&mut bytes);
    String::from_utf8_lossy(&bytes).into_owned()
}
