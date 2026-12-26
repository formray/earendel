//! `Workspace`: one project's controlled host developer workspace (`developer_workspace.Workspace`).
//!
//! "No model-provided command, environment, absolute path or compiler flag is accepted. Tool
//! success is execution evidence, never proof of native UI or factual correctness."
//!
//! Ownership instead of Python's `threading.RLock`: a Workspace is owned by one job, and every
//! method that changes it takes `&mut self`, so two of its operations can never interleave. What
//! Python guarded with the lock *across* threads is the lease capability: a
//! [`crate::leases::LoopbackLease`] can be closed from another thread (a preview, an owned API)
//! while a run is in progress. That state (`_running`, `_loopback_leases`, `_api_sessions`,
//! `_lease_cancel`, `_probe_cache`) lives in [`Shared`] behind a mutex.
//!
//! Python's `async` methods (`run`, `run_command`, `run_shell`, `admission`, `observe_app`,
//! `stage_migration`) are blocking here; each notes where Python awaited. The async host (S3)
//! calls them on a blocking thread and passes `cancel_event` as an [`Event`].
//!
//! The methods live in several files: [`crate::files`] (sources, history, outputs, memory),
//! [`crate::leases`], [`crate::runs`], [`crate::artifacts`], [`crate::observe`] and
//! [`crate::staging`].

use crate::check_profile::CheckProfile;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::exec::{Event, Sandbox};
use crate::fsops::{FsError, Root};
use crate::policy::{Host, PyPath, Tools};
use crate::staging::{DataError, DataStoreFactory, PendingStage};
use crate::sweep::{py_realpath, py_strip};
use crate::{host, WorkspaceError, MAX_ARCHIVE_BYTES, MAX_FILE_BYTES};

/// `MAX_FILES = 128`
pub const MAX_FILES: usize = 128;
/// `MAX_SOURCE_BYTES = 1024 * 1024`
pub const MAX_SOURCE_BYTES: u64 = 1024 * 1024;
/// `PROFILES`
pub const PROFILES: &[&str] = &CheckProfile::names([
    CheckProfile::RustBuild, CheckProfile::RustTest, CheckProfile::CargoBuild, CheckProfile::CargoTest, CheckProfile::PythonCheck, CheckProfile::PythonTest, CheckProfile::NodeCheck, CheckProfile::NodeTest,
    CheckProfile::LaunchGui, CheckProfile::LaunchCli, CheckProfile::Diagnose,
]);
/// `LOOPBACK_PROFILES`
pub const LOOPBACK_PROFILES: &[&str] = &CheckProfile::names([CheckProfile::PythonTest, CheckProfile::NodeTest]);
/// `CHILD_PROFILES`: profiles whose program may start child processes, so code that calls ffmpeg
/// or another allowlisted program can be tested (M1.4). Exec stays limited to the toolchain,
/// ffmpeg and ffprobe; leftovers that leave the process group are swept after the run (_sweep).
pub const CHILD_PROFILES: &[&str] = &CheckProfile::names([CheckProfile::PythonTest, CheckProfile::NodeTest, CheckProfile::LaunchCli]);
/// `COMMAND_TOOLS`: run_command: the only programs a job may start by name, in Python's order.
pub const COMMAND_TOOLS: &[(&str, &str)] = &[
    ("python3", "python"),
    ("python", "python"),
    ("node", "node"),
    ("rustc", "rustc"),
    ("ffmpeg", "ffmpeg"),
    ("ffprobe", "ffprobe"),
];
/// npm's own scripts, on run_shell's PATH beside node when the offline npm cache is installed.
pub const NODE_SCRIPTS: &[&str] = &["npm", "npx"];
/// `MAX_COMMAND_ARGS = 64`
pub const MAX_COMMAND_ARGS: usize = 64;
/// `SHELL_TOOLS`: the Unix tools a model reaches for in a terminal (28 refused in 32 saved jobs,
/// 2026-10-24), started by /bin/sh from a private PATH. They run in run_command's sandbox, so
/// none reaches the network, the person's folders, the clipboard or another app; programs that
/// exist only to act on the Mac (pbcopy, osascript, open, say) are not on the PATH at all.
pub const SHELL_TOOLS: &[&str] = &[
    "awk", "base64", "basename", "bash", "bc", "cat", "chmod", "cksum", "cmp", "column", "comm", "cp",
    "cut", "date", "dd", "diff", "dirname", "du", "echo", "egrep", "env", "expand", "expr", "false",
    "fgrep", "file", "find", "fold", "getconf", "grep", "gunzip", "gzip", "head", "hexdump", "iconv", "jq",
    "join", "ln", "ls", "mkdir", "mktemp", "mv", "nl", "od", "paste", "patch", "printf", "pwd", "readlink",
    "realpath", "rev", "rm", "rmdir", "sed", "seq", "sleep", "sort", "split", "sqlite3", "stat",
    "tail", "tar", "tee", "test", "time", "touch", "tr", "true", "tsort", "uname", "unexpand", "uniq",
    "unzip", "wc", "which", "xargs", "xxd", "yes", "zcat", "zip", "zsh",
    // What scripts written for a Mac call next (collaudo 2026-11-26): checksums (`shasum` is a Perl
    // script: its interpreter may run, perl itself is not on the PATH; md5 and the sha*sum tools are in /sbin), bzip2, nohup, who and where
    // the script runs, and a few text tools. None reaches the network or writes outside the sandbox.
    "bunzip2", "bzcat", "bzip2", "cal", "csplit", "fmt", "hostname", "id", "md5", "md5sum", "mkfifo", "nohup",
    "pr", "printenv", "sha1sum", "sha256sum", "sha512sum", "shasum", "sum", "sw_vers", "truncate",
    "uuidgen", "whoami",
];
/// The longest shell line (characters). It was 8192, and a here-document that writes a file went
/// over it with a bare `invalid_command` (audit 2026-11-29); a longer line is `command_too_long`.
pub const MAX_SHELL_CHARS: usize = 65536;
/// `SHELL_COMMAND`: zsh in sh emulation. macOS /bin/sh (bash 3.2) writes here-documents to /tmp
/// whatever TMPDIR says, and /tmp is not writable in the sandbox (2026-10-25 bench); zsh takes
/// their folder from TMPPREFIX and also accepts [[ ]]. --no-rcs: no startup files (not -f: after
/// --emulate sh, -f is sh's noglob, and no glob expanded, Claude inside Earendel run 1b).
/// +o hashcmds: a program is looked up on PATH each time, so `python3 -m venv build/venv && pip install x
/// && python3 main.py` runs the venv's python3 the second time (librerie-offline, 2026-11-25).
pub const SHELL_COMMAND: &[&str] = &["/bin/zsh", "--emulate", "sh", "--no-rcs", "+o", "hashcmds", "-c"];
/// `MAX_COMMAND_ARG_CHARS = 4096`
pub const MAX_COMMAND_ARG_CHARS: usize = 4096;
/// `developer_memory.FILE`
/// The project's ARC.md, in view at the project's top (Giuseppe, 2026-12-08: «mettilo in vista»).
pub const MEMORY_FILE: &str = "ARC.md";
/// Where it was kept before 0.6.0-rc.12 (hidden); read when the top one is missing, removed on write.
pub const LEGACY_MEMORY_FILE: &str = ".earendel/ARC.md";
/// `developer_memory.MAX_BYTES`
pub const MEMORY_MAX_BYTES: usize = 8192;
/// Left in a project once its commands may write anywhere in it: see `Workspace::tolerant`.
pub const TOLERANT_MARK: &str = ".earendel/tolerant-listing";
/// `developer_data.MAX_SECONDS`
pub const MIGRATION_SECONDS: f64 = 30.0;

/// What a Workspace method raises: Python's `WorkspaceError`, an `OSError` that escapes (by
/// errno), a `DataError` (copied data, passed through unchanged) or a `ValueError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Workspace(WorkspaceError),
    Os(i32),
    Data(String),
    /// `ValueError` (an embedded NUL reached the OS).
    Value,
    /// `subprocess.TimeoutExpired` escaping (the screen-pattern compile in observe_app).
    Timeout,
    /// Python's task cancellation (`asyncio.CancelledError`): the call was aborted through
    /// [`Workspace::set_abort`], after the same cleanup.
    Aborted,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Workspace(error) => f.write_str(error.code()),
            Error::Os(errno) => write!(f, "os error {errno}"),
            Error::Data(code) => f.write_str(code),
            Error::Value => f.write_str("value error"),
            Error::Timeout => f.write_str("timeout"),
            Error::Aborted => f.write_str("aborted"),
        }
    }
}

impl std::error::Error for Error {}

impl From<WorkspaceError> for Error {
    fn from(error: WorkspaceError) -> Self {
        Error::Workspace(error)
    }
}

impl From<FsError> for Error {
    fn from(error: FsError) -> Self {
        match error {
            FsError::Workspace(error) => Error::Workspace(error),
            FsError::Os(errno) => Error::Os(errno.raw_os_error()),
            FsError::UnsafeRoot => Error::Workspace(WorkspaceError::UnsafeRoot),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Os(error.raw_os_error().unwrap_or(libc::EIO))
    }
}

impl From<DataError> for Error {
    fn from(error: DataError) -> Self {
        Error::Data(error.0)
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// `_digest(payload)`: SHA-256 hex.
pub fn digest(payload: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(payload)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `'source'` or `'artifact'`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Source,
    Artifact,
    /// A project file that is no source (not text, or past the limits): `Workspace::other_files`.
    Other,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Source => "source",
            Kind::Artifact => "artifact",
            Kind::Other => "other",
        }
    }
}

/// One listed file: `{'path', 'bytes', 'sha256', 'kind', 'executable'}` and, for sealed app
/// files, `'mode'`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
    pub kind: Kind,
    pub executable: bool,
    pub mode: Option<u32>,
}

impl Row {
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("path".into(), json!(self.path));
        map.insert("bytes".into(), json!(self.bytes));
        map.insert("sha256".into(), json!(self.sha256));
        map.insert("kind".into(), json!(self.kind.as_str()));
        map.insert("executable".into(), json!(self.executable));
        if let Some(mode) = self.mode {
            map.insert("mode".into(), json!(mode));
        }
        Value::Object(map)
    }
}

/// `self._packaged_app`: `{'executable', 'info', 'path', 'build_sha256'}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    pub path: String,
    pub executable: String,
    pub info: String,
    pub build_sha256: String,
}

impl Marker {
    pub fn to_json(&self) -> Value {
        json!({"executable": self.executable, "info": self.info, "path": self.path, "build_sha256": self.build_sha256})
    }
}

/// A small insertion-ordered map (a Python dict of the few rows a workspace verifies).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ordered<V> {
    rows: Vec<(String, V)>,
}

impl<V> Default for Ordered<V> {
    fn default() -> Self {
        Ordered { rows: Vec::new() }
    }
}

impl<V> Ordered<V> {
    pub fn get(&self, key: &str) -> Option<&V> {
        self.rows.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.rows.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    /// `d[key] = value`: a new key goes last, an existing one keeps its place.
    pub fn insert(&mut self, key: String, value: V) {
        match self.rows.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = value,
            None => self.rows.push((key, value)),
        }
    }
    pub fn remove(&mut self, key: &str) -> Option<V> {
        let index = self.rows.iter().position(|(k, _)| k == key)?;
        Some(self.rows.remove(index).1)
    }
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.rows.iter().map(|(k, _)| k)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&String, &V)> {
        self.rows.iter().map(|(k, v)| (k, v))
    }
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn clear(&mut self) {
        self.rows.clear();
    }
}

/// The probe cache key: `(loopback, gui, compiler, children, lease snapshot if loopback)`.
pub(crate) type ProbeKey = (bool, bool, bool, bool, Vec<crate::leases::SnapshotRow>);

/// The state Python's `RLock` guarded across threads: whether a run is in progress, the loopback
/// leases, the owned API sessions, the run's lease-cancel event and the probe cache.
#[derive(Default)]
pub(crate) struct Shared {
    pub running: bool,
    pub loopback_leases: Vec<(String, Arc<crate::leases::LeaseSockets>)>,
    pub api_sessions: Vec<(String, Arc<dyn Fn() + Send + Sync>)>,
    pub lease_cancel: Option<Event>,
    pub probe_cache: HashSet<ProbeKey>,
    /// The running background command (a [`Workspace::command_runner`] twin's run): its leased
    /// ports, once known, and its run marker.
    /// (its leased ports, its policy marker, whether it holds its place: true from its start until it
    /// begins to end; a run at the open level holds no ports).
    pub background: Option<(Vec<u16>, Option<String>, bool)>,
    /// Two explicitly paired open-terminal services can end in either order. The
    /// earliest surviving start bounds the loopback listeners a web check may use.
    pub open_services: [Option<std::time::SystemTime>; 2],
    pub open_starts: u64,
    /// A command runs beside the background one: its run marker, once known.
    pub beside: Option<Option<String>>,
    /// Stops the command beside: the background run sets it before it gives its ports back.
    pub beside_stop: Option<Event>,
    /// The project files the host wrote, deleted or put back while the background command ran
    /// (`Some` only then): its end does not count them as changes the command made.
    pub host_written: Option<HashSet<String>>,
}

/// See [`Workspace::state`].
#[derive(Clone)]
pub struct StateHandle(Arc<Mutex<Shared>>);

impl StateHandle {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// `self._running`
    pub fn running(&self) -> bool {
        self.lock().running
    }
    pub fn set_running(&self, running: bool) {
        self.lock().running = running;
    }
    /// The tokens of `self._api_sessions`.
    pub fn api_sessions(&self) -> Vec<String> {
        self.lock()
            .api_sessions
            .iter()
            .map(|(t, _)| t.clone())
            .collect()
    }
    /// Replace `self._api_sessions` (tests that patch it): each token with a cancel callback.
    pub fn set_api_sessions(&self, sessions: Vec<(String, Arc<dyn Fn() + Send + Sync>)>) {
        self.lock().api_sessions = sessions;
    }
    /// `len(self._probe_cache)`
    pub fn probe_cache_len(&self) -> usize {
        self.lock().probe_cache.len()
    }
    /// `self._lease_cancel`: `None` outside a lease-cancelling run, else whether it is set.
    pub fn lease_cancel(&self) -> Option<bool> {
        self.lock().lease_cancel.as_ref().map(Event::is_set)
    }
    /// The loopback ports of the running background command, once it has them: a program it
    /// starts listens on them, and one command beside it may connect to them.
    pub fn background_ports(&self) -> Option<Vec<u16>> {
        self.lock().background.as_ref().map(|(ports, _, _)| ports.clone()).filter(|p| !p.is_empty())
    }
    /// Open shells do not lease ports. Use their admission as the startup signal.
    pub fn open_starts(&self) -> u64 {
        self.lock().open_starts
    }
    /// Whether a server the running background command started listens on loopback `port`: at the
    /// open level, where no port is leased (coordinator, 2026-12-06: check_web of the job's own page).
    pub fn background_listens_on(&self, port: u16) -> bool {
        let started = {
            let state = self.lock();
            match (&state.background, state.open_services.iter().flatten().copied().min()) {
                (Some((_, _, true)), Some(started)) => started,
                _ => return false,
            }
        };
        crate::ports::own_listener(port, started)
    }
}

/// What the host gives a workspace that Python took from its own process.
#[derive(Debug, Clone, Default)]
pub struct HostConfig {
    /// `sys.executable`: the interpreter `python_check`, `python_test`, run_command's `python3`
    /// and the sandbox probe run (resolved here like Python's `Path(...).resolve()`).
    pub python: String,
    /// `scripts/developer-support` (for `screen_pattern.swift`).
    pub support_dir: Option<PathBuf>,
}

/// The most of one instructions file a job reads ([`Workspace::agent_instructions`]).
pub const INSTRUCTIONS_LIMIT: usize = 16 * 1024;

pub struct Workspace {
    pub(crate) root: Root,
    /// `str(self.root)`.
    pub(crate) root_text: String,
    /// `self._tools` (tests may override entries, as Python tests assign `_tools[...]`).
    pub tools: Tools,
    /// `self._sdk`
    pub sdk: Option<String>,
    /// `self._node_isolation_supported`
    pub node_isolation_supported: bool,
    pub(crate) support_dir: Option<PathBuf>,
    pub(crate) history: HashMap<String, Vec<Option<String>>>,
    pub(crate) verified: Ordered<Row>,
    pub(crate) retired_app_files: Ordered<Row>,
    pub(crate) packaged_app: Option<Marker>,
    pub(crate) seal_receipt: Option<Vec<u8>>,
    /// `self.last_test_ports`
    pub last_test_ports: Vec<u16>,
    pub(crate) shared: Arc<Mutex<Shared>>,
    pub(crate) data: Option<Box<dyn crate::staging::DataStore>>,
    pub(crate) data_factory: Option<DataStoreFactory>,
    pub(crate) migration_stages: HashMap<String, PendingStage>,
    /// Python's task cancellation of the running coroutine (see [`Workspace::set_abort`]).
    pub(crate) abort: Option<Event>,
    /// A command runner's live output ([`Workspace::command_runner`]); None for a workspace.
    pub(crate) live: Option<crate::exec::LiveOutput>,
    /// How open commands are ([`crate::terminal`]); strict unless the job's host sets it.
    pub(crate) terminal: crate::terminal::Terminal,
    /// The host's own tools while the open level holds the person's ([`Workspace::set_terminal`]).
    pub(crate) host_tools: Option<Tools>,
    /// Listings skip what they cannot hold instead of failing: once commands may write in the
    /// project (or ever did: [`TOLERANT_MARK`]), a picture, a node_modules/ or a link is expected.
    pub(crate) tolerant: bool,
    /// Seconds without output and without CPU time after which a run is stopped
    /// ([`crate::runs::IDLE_STOP_S`]; tests shorten it).
    pub idle_stop_s: f64,
    /// Once set, the idle stop no longer applies to a run already going: a foreground command the
    /// job found listening on a port it printed, and moved to the background, is a server that
    /// waits for visitors (an explicit background run never had the idle stop).
    pub idle_lifted: Option<crate::exec::Event>,
    /// A tolerant listing's file contents by path: (size, mtime, ctime, inode) when read, its
    /// SHA-256 and whether it is UTF-8 text. A file whose stamp is unchanged is not read again.
    pub(crate) hashes: crate::hash_cache::HashCache,
    /// Whether this workspace keeps [`Workspace::hashes`] in the project between jobs (a command
    /// runner twin does not: its listing is partial).
    pub(crate) persist_hashes: bool,
    /// Where packages come from in a tolerant level's commands and cargo checks: the official
    /// registries through the host's proxy, or the offline mirror ([`crate::registry_proxy`]).
    pub(crate) registries: crate::registry_proxy::Reach,
    /// What Python tests reach with `patch.object` (crate unit tests only).
    #[cfg(test)]
    pub(crate) hooks: Mutex<Hooks>,
}

/// Test doubles for the internals Python tests patch (`_execute`, `_probe`, `_sources`,
/// `_bytes`, `_atomic`, `subprocess.run`, `os.rename`, the module limits).
#[cfg(test)]
type Hook<T> = Option<Box<T>>;
#[cfg(test)]
type ExecuteHook = dyn FnMut(&[String]) -> crate::exec::Outcome + Send;
#[cfg(test)]
type HostHook = dyn FnMut(&[&str]) -> Option<i32> + Send;

#[cfg(test)]
#[derive(Default)]
pub(crate) struct Hooks {
    pub sources: Hook<dyn FnMut(usize) + Send>,
    pub sources_calls: usize,
    pub read: Hook<dyn FnMut(&str) + Send>,
    pub probe: Option<bool>,
    pub execute: Hook<ExecuteHook>,
    pub execute_calls: usize,
    /// `subprocess.run` of host tools: `Some(code)` replaces the real call.
    pub host: Hook<HostHook>,
    /// `_atomic(relative, ...)` raising OSError when this returns true.
    pub atomic_fails: Hook<dyn Fn(&str) -> bool + Send>,
    /// `os.rename(source, ...)` raising OSError when this returns true.
    pub rename_fails: Hook<dyn Fn(&Path) -> bool + Send>,
    /// `(MAX_FILES, MAX_SOURCE_BYTES, MAX_ARCHIVE_BYTES)` patched.
    pub limits: Option<(usize, u64, usize)>,
}

impl Workspace {
    /// `(MAX_FILES, MAX_SOURCE_BYTES, MAX_ARCHIVE_BYTES)`
    pub(crate) fn limits(&self) -> (usize, u64, usize) {
        #[cfg(test)]
        if let Some(limits) = self.hooks.lock().unwrap_or_else(|e| e.into_inner()).limits {
            return limits;
        }
        (MAX_FILES, MAX_SOURCE_BYTES, MAX_ARCHIVE_BYTES)
    }

    /// The size of one source file: [`MAX_FILE_BYTES`] for a strict project, and
    /// [`crate::terminal::TOLERANT_MAX_FILE_BYTES`] for a project whose commands may write in it (or
    /// ever did: the mark decides, whatever level it is opened at), which has no count or total.
    pub fn source_file_limit(&self) -> usize {
        if self.tolerant {
            crate::terminal::TOLERANT_MAX_FILE_BYTES
        } else {
            MAX_FILE_BYTES
        }
    }

    /// `subprocess.run` of a host tool (codesign, ditto) for package_app and copy_app_to.
    pub(crate) fn host_run(
        &self,
        argv: &[&str],
        env: Option<&[(&str, &str)]>,
        timeout: Duration,
    ) -> Result<host::HostOutput, host::HostError> {
        #[cfg(test)]
        {
            let mut hooks = self.hooks.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hook) = hooks.host.as_mut() {
                if let Some(code) = hook(argv) {
                    return Ok(host::HostOutput {
                        code,
                        ..host::HostOutput::default()
                    });
                }
            }
        }
        host::run(argv, env, timeout)
    }

    /// `_atomic` for the receipt and bundle files of package_app.
    pub(crate) fn atomic_checked(
        &self,
        relative: &str,
        payload: &[u8],
        internal: bool,
        mode: u32,
    ) -> Result<()> {
        #[cfg(test)]
        if self
            .hooks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .atomic_fails
            .as_ref()
            .is_some_and(|fails| fails(relative))
        {
            return Err(Error::Os(libc::EIO));
        }
        Ok(self.root.atomic(relative, payload, internal, mode)?)
    }

    /// `os.rename` in package_app.
    pub(crate) fn rename(&self, source: &Path, destination: &Path) -> Result<()> {
        #[cfg(test)]
        if self
            .hooks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rename_fails
            .as_ref()
            .is_some_and(|fails| fails(source))
        {
            return Err(Error::Os(libc::EIO));
        }
        Ok(std::fs::rename(source, destination)?)
    }
}

impl fmt::Debug for Workspace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Workspace")
            .field("root", &self.root_text)
            .field("tools", &self.tools)
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------------------------
// Tool discovery

/// `os.access(path, X_OK)`.
/// The first line `path --version` prints (at most 60 characters), asked once per path and process,
/// within two seconds; None when it prints nothing, fails or takes longer.
pub fn tool_version(path: &str) -> Option<String> {
    static SEEN: Mutex<BTreeMap<String, Option<String>>> = Mutex::new(BTreeMap::new());
    if let Some(known) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).get(path) {
        return known.clone();
    }
    let asked = (|| {
        let mut child = earendel_child::command(path)
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .ok()?;
        let started = std::time::Instant::now();
        loop {
            if child.try_wait().ok()?.is_some() {
                break;
            }
            if started.elapsed() > Duration::from_secs(2) {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().ok()?;
        let text = if output.stdout.is_empty() { output.stderr } else { output.stdout };
        let line = String::from_utf8_lossy(&text).lines().next()?.trim().chars().take(60).collect::<String>();
        (!line.is_empty()).then_some(line)
    })();
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).insert(path.to_owned(), asked.clone());
    asked
}

pub fn executable_file(path: &str) -> bool {
    Path::new(path).is_file() && rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
}

/// `Path.home()`: `$HOME` (trailing slashes removed, `/` when empty), else the password entry.
pub fn home() -> String {
    let raw = match std::env::var_os("HOME") {
        Some(home) => home.to_string_lossy().into_owned(),
        None => crate::ffi::password_home().unwrap_or_default(),
    };
    let trimmed = raw.trim_end_matches('/');
    PyPath::new(if trimmed.is_empty() { "/" } else { trimmed }).as_string()
}

/// `shutil.which(name)` (CPython 3.12) for a name without `/`, with the host's `PATH`.
pub fn which(name: &str) -> Option<String> {
    let path = std::env::var("PATH")
        .ok()
        .unwrap_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin".to_owned());
    which_in(name, &path)
}

/// [`which`] on the folders of `path` (a PATH value).
pub fn which_in(name: &str, path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let mut seen = HashSet::new();
    for dir in path.split(':') {
        if !seen.insert(dir) {
            continue;
        }
        let candidate = if dir.is_empty() {
            name.to_owned()
        } else if dir.ends_with('/') {
            format!("{dir}{name}")
        } else {
            format!("{dir}/{name}")
        };
        let path = Path::new(&candidate);
        if path.exists()
            && rustix::fs::access(candidate.as_str(), rustix::fs::Access::EXEC_OK).is_ok()
            && !path.is_dir()
        {
            return Some(candidate);
        }
    }
    None
}

/// `_tool(name)`: an installed host tool, resolved; rustup proxies resolved to the toolchain
/// binary they select. A tool of the offline toolchain pack ([`crate::toolchains`]) comes first.
pub fn tool(name: &str) -> Option<String> {
    if ![
        "rustc",
        "cargo",
        "rustup",
        "node",
        "sandbox-exec",
        "ffmpeg",
        "ffprobe",
    ]
    .contains(&name)
    {
        return None;
    }
    if let Some(packed) = crate::toolchains::pack_tool(&crate::toolchains::pack_dir(), name) {
        return Some(packed);
    }
    let found = match which(name) {
        Some(found) => found,
        None => {
            let mut prefixes: Vec<String> = vec![
                "/opt/homebrew/bin".into(),
                "/usr/local/bin".into(),
                "/usr/bin".into(),
                "/bin".into(),
            ];
            if ["rustc", "cargo", "rustup"].contains(&name) {
                prefixes.insert(0, PyPath::new(&home()).join(".cargo/bin").as_string());
            }
            prefixes
                .into_iter()
                .map(|prefix| PyPath::new(&prefix).join(name).as_string())
                .find(|candidate| executable_file(candidate))?
        }
    };
    resolve_launcher(name, &found)
}

/// A tool on the open terminal's PATH. Keep Rust's launchers by their invoked names: in the
/// project directory the cargo proxy selects its toolchain and passes RUSTUP_TOOLCHAIN to its
/// children, including rustc processes whose working directory is a dependency with its own pin.
pub fn tool_on(name: &str, path: &str) -> Option<String> {
    let found = which_in(name, path)?;
    if matches!(name, "rustc" | "cargo") {
        Some(found)
    } else {
        Some(py_realpath(&found))
    }
}

/// `found` by its real path; a rustup proxy (rustc, cargo) resolved to the toolchain binary it selects.
fn resolve_launcher(name: &str, found: &str) -> Option<String> {
    let resolved = py_realpath(found);
    if (name == "rustc" || name == "cargo") && resolved.rsplit('/').next() == Some("rustup") {
        // Resolve the selected launcher itself; its directory need not be on PATH.
        let home = home();
        let env = [
            ("PATH", "/usr/bin:/bin"),
            ("HOME", home.as_str()),
            ("RUSTUP_AUTO_INSTALL", "0"),
        ];
        let output = host::run(
            &[&resolved, "which", name],
            Some(&env),
            Duration::from_secs(5),
        )
        .ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        let selected = PyPath::new(py_strip(&text)).as_string();
        return (output.code == 0 && executable_file(&selected)).then(|| py_realpath(&selected));
    }
    Some(resolved)
}

/// `subprocess.run([...], capture_output=True, timeout=5, env={'PATH': '/usr/bin:/bin'})` and the
/// stripped UTF-8 stdout, when it succeeded.
fn xcrun(arguments: &[&str]) -> Option<(i32, String)> {
    let output = host::run(
        arguments,
        Some(&[("PATH", "/usr/bin:/bin")]),
        Duration::from_secs(5),
    )
    .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    Some((output.code, PyPath::new(py_strip(&text)).as_string()))
}

/// The macOS SDK and clang as xcrun finds them (Apple's developer tools), each by its real path.
pub(crate) fn developer_tools() -> (Option<String>, Option<String>) {
    let sdk = xcrun(&["/usr/bin/xcrun", "--sdk", "macosx", "--show-sdk-path"])
        .filter(|(code, candidate)| *code == 0 && Path::new(candidate).is_dir())
        .map(|(_, candidate)| py_realpath(&candidate));
    let clang = xcrun(&["/usr/bin/xcrun", "--find", "clang"])
        .filter(|(code, candidate)| *code == 0 && Path::new(candidate).is_file())
        .map(|(_, candidate)| py_realpath(&candidate));
    (sdk, clang)
}

/// Whether `node` knows `--test-isolation` (node 23+).
fn node_isolation(node: Option<&str>) -> bool {
    node.filter(|n| !n.is_empty())
        .and_then(|node| host::run(&[node, "--help"], Some(&[("PATH", "/usr/bin:/bin")]), Duration::from_secs(5)).ok())
        .is_some_and(|help| help.stdout.windows(b"--test-isolation".len()).any(|w| w == b"--test-isolation"))
}

impl Workspace {
    /// `Workspace(root)`.
    pub fn new(root: &Path, config: &HostConfig) -> Result<Workspace> {
        Workspace::new_at(root, config, crate::terminal::Terminal::Strict)
    }

    /// A workspace whose terminal is at `terminal` from the start: a folder that already holds
    /// what a strict listing refuses (a picture, a node_modules/) opens when the level is tolerant.
    pub fn new_at(root: &Path, config: &HostConfig, terminal: crate::terminal::Terminal) -> Result<Workspace> {
        let root = Root::create(root)?;
        let root_text = root.path().to_string_lossy().into_owned();
        let mut sdk = None;
        if let Some((code, candidate)) =
            xcrun(&["/usr/bin/xcrun", "--sdk", "macosx", "--show-sdk-path"])
        {
            if code == 0 && Path::new(&candidate).is_dir() {
                sdk = Some(py_realpath(&candidate));
            }
        }
        let mut tools = Tools {
            python: py_realpath(&config.python),
            rustc: tool("rustc"),
            cargo: tool("cargo"),
            node: tool("node"),
            sandbox_exec: tool("sandbox-exec"),
            clang: None,
            ffmpeg: tool("ffmpeg"),
            ffprobe: tool("ffprobe"),
        };
        let mut node_isolation_supported = false;
        if let Some(node) = tools.node.clone().filter(|n| !n.is_empty()) {
            if let Ok(help) = host::run(
                &[&node, "--help"],
                Some(&[("PATH", "/usr/bin:/bin")]),
                Duration::from_secs(5),
            ) {
                node_isolation_supported = help
                    .stdout
                    .windows(b"--test-isolation".len())
                    .any(|w| w == b"--test-isolation");
            }
        }
        if let Some((code, candidate)) = xcrun(&["/usr/bin/xcrun", "--find", "clang"]) {
            if code == 0 && Path::new(&candidate).is_file() {
                tools.clang = Some(py_realpath(&candidate));
            }
        }
        let mut workspace = Workspace {
            root,
            root_text,
            tools,
            sdk,
            node_isolation_supported,
            support_dir: config.support_dir.clone(),
            history: HashMap::new(),
            verified: Ordered::default(),
            retired_app_files: Ordered::default(),
            packaged_app: None,
            seal_receipt: None,
            last_test_ports: Vec::new(),
            shared: Arc::new(Mutex::new(Shared::default())),
            data: None,
            data_factory: None,
            abort: None,
            live: None,
            terminal: crate::terminal::Terminal::Strict,
            host_tools: None,
            tolerant: false,
            idle_stop_s: crate::runs::IDLE_STOP_S,
            idle_lifted: None,
            hashes: crate::hash_cache::HashCache::default(),
            persist_hashes: true,
            // Isolated QA may need the real protected shell with no registry probes or downloads.
            // This controls package sources only. An open terminal still has the Mac's network.
            registries: if std::env::var("EARENDEL_TEST_ISOLATION").as_deref() == Ok("1")
                && std::env::var("EARENDEL_TEST_OFFLINE_REGISTRIES").as_deref() == Ok("1")
            {
                crate::registry_proxy::Reach::Offline
            } else {
                crate::registry_proxy::Reach::Auto
            },
            migration_stages: HashMap::new(),
            #[cfg(test)]
            hooks: Mutex::new(Hooks::default()),
        };
        for directory in [".earendel", ".earendel/history", ".earendel-tmp", "build"] {
            workspace.root.mkdir(directory)?;
        }
        // A project a job's commands wrote in is listed tolerantly by whoever opens it afterwards
        // (the preview, the undo, the chat): its files are still there.
        workspace.tolerant = workspace.root.path().join(TOLERANT_MARK).is_file();
        workspace.set_terminal(terminal);
        if workspace.tolerant {
            workspace.hashes.load(&workspace.root);
        }
        workspace.sources()?;
        workspace.seal_receipt = workspace.read_seal_receipt()?;
        if let Some(payload) = workspace.seal_receipt.clone() {
            let receipt = workspace.validate_seal_receipt(&payload)?;
            // Disk receipts authorize strict replacement only, never execution/export.
            for row in receipt.files {
                workspace.retired_app_files.insert(row.path.clone(), row);
            }
            workspace.packaged_app = Some(receipt.packaged);
        }
        Ok(workspace)
    }

    /// A twin that runs one command beside this workspace while the caller keeps using it (a job's
    /// background command): the same root, tools and shared run state. Open permits two independent
    /// services. The fenced levels keep one. Output goes to `live` as it comes.
    /// A single `run_shell` beside it may connect to its leased ports
    /// (a server it started). It has none of this workspace's history, verified artifacts or data store, and runs only
    /// what `run_shell` runs: the sandbox lets it write in build/ only.
    pub fn command_runner(&self, live: crate::exec::LiveOutput) -> Workspace {
        Workspace {
            root: self.root.clone(),
            root_text: self.root_text.clone(),
            tools: self.tools.clone(),
            host_tools: self.host_tools.clone(),
            sdk: self.sdk.clone(),
            node_isolation_supported: self.node_isolation_supported,
            support_dir: self.support_dir.clone(),
            history: HashMap::new(),
            verified: Ordered::default(),
            retired_app_files: Ordered::default(),
            packaged_app: None,
            seal_receipt: None,
            last_test_ports: Vec::new(),
            shared: self.shared.clone(),
            data: None,
            data_factory: None,
            abort: None,
            live: Some(live),
            terminal: self.terminal,
            tolerant: self.tolerant,
            idle_stop_s: self.idle_stop_s,
            idle_lifted: self.idle_lifted.clone(),
            hashes: crate::hash_cache::HashCache::default(),
            persist_hashes: false,
            registries: self.registries,
            migration_stages: HashMap::new(),
            #[cfg(test)]
            hooks: Mutex::new(Hooks::default()),
        }
    }

    /// How open this workspace's commands are; the job's host sets it from the person's choice. At
    /// the open level the workspace's tools (the interpreter and compilers its checks start) are the
    /// person's own, as their shell finds them ([`Workspace::open_tools`]); leaving it puts the
    /// host's back.
    pub fn set_terminal(&mut self, terminal: crate::terminal::Terminal) {
        use crate::terminal::Terminal;
        let was_open = self.terminal == Terminal::Open;
        if terminal == Terminal::Open && !was_open {
            self.host_tools = Some(self.tools.clone());
            self.tools = self.open_tools();
        } else if terminal != Terminal::Open && was_open {
            if let Some(tools) = self.host_tools.take() {
                self.tools = tools;
            }
        }
        self.terminal = terminal;
        if terminal.tolerant() && !self.tolerant {
            self.tolerant = true;
            // In the host's own folder, which no command can write.
            let _ = self.root.atomic(TOLERANT_MARK, b"commands may write in this project\n", true, 0o600);
        }
    }

    pub fn terminal(&self) -> crate::terminal::Terminal {
        self.terminal
    }

    /// The tools of the open level: node, cargo, rustc, ffmpeg and python3 as the person's shell
    /// finds them on [`crate::terminal::open_path`], so a check runs what the commands run (a venv
    /// made with their python3 is the one run_check uses). clang and the sandbox are the same at
    /// every level.
    pub fn open_tools(&self) -> Tools {
        self.open_tools_on(&crate::terminal::open_path())
    }

    /// [`Workspace::open_tools`] on `path`. python3 is the person's; Apple's /usr/bin/python3 counts
    /// only with the developer tools (without them it opens their installer instead of running), and
    /// with none python is missing (""), so the job offers Apple's tools instead of running commands
    /// on a Python the person's terminal does not have.
    pub fn open_tools_on(&self, path: &str) -> Tools {
        let base = self.host_tools.clone().unwrap_or_else(|| self.tools.clone());
        let python = which_in("python3", path)
            .map(|found| py_realpath(&found))
            .and_then(|real| {
                if real != "/usr/bin/python3" {
                    return Some(real);
                }
                // The Apple launcher asks xcodebuild to locate Python. Resolve the
                // selected developer interpreter before starting the confined process.
                self.sdk.as_ref()?;
                xcrun(&["/usr/bin/xcrun", "--find", "python3"])
                    .filter(|(code, path)| *code == 0 && executable_file(path))
                    .map(|(_, path)| py_realpath(&path))
            })
            .unwrap_or_default();
        Tools {
            python,
            rustc: tool_on("rustc", path),
            cargo: tool_on("cargo", path),
            node: tool_on("node", path),
            ffmpeg: tool_on("ffmpeg", path),
            ffprobe: tool_on("ffprobe", path),
            ..base
        }
    }

    /// The tools found again after something was installed (a job's missing tool, downloaded on the
    /// person's yes): Apple's developer tools (SDK, clang) as xcrun finds them now, then the rest at
    /// the open level as the person's shell finds them, else as at start.
    pub fn refresh_tools(&mut self) {
        let (sdk, clang) = developer_tools();
        self.sdk = sdk;
        if let Some(host) = self.host_tools.as_mut() {
            host.clang = clang.clone();
        }
        self.tools.clang = clang;
        if self.terminal == crate::terminal::Terminal::Open {
            self.tools = self.open_tools();
        } else {
            let tools = self.tools.clone();
            self.tools = Tools { rustc: tool("rustc"), cargo: tool("cargo"), node: tool("node"), ffmpeg: tool("ffmpeg"), ffprobe: tool("ffprobe"), ..tools };
        }
        self.node_isolation_supported = node_isolation(self.tools.node.as_deref());
    }

    /// Where packages come from at a tolerant level ([`crate::registry_proxy::Reach`]); `Auto`, the
    /// default, is the official registries when the Mac is online, else the offline mirror. The
    /// strict level always uses the mirror.
    pub fn set_registries(&mut self, reach: crate::registry_proxy::Reach) {
        self.registries = reach;
    }

    /// `self.root`
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// The person's instructions for agents at the project's top (AGENTS.md, the open format coding
    /// agents read, then CLAUDE.md): name and text of each that is a plain file under 16 KB.
    pub fn agent_instructions(&self) -> Vec<(&'static str, String)> {
        ["AGENTS.md", "CLAUDE.md"]
            .into_iter()
            .filter_map(|name| {
                let bytes = self.root.bytes(name, false, INSTRUCTIONS_LIMIT).ok()?;
                let text = String::from_utf8(bytes).ok()?;
                (!text.trim().is_empty()).then_some((name, text))
            })
            .collect()
    }

    /// A handle on the cross-thread state (`_running`, `_api_sessions`) that does not borrow the
    /// workspace: another thread can ask whether it is busy while its owner runs a check.
    pub fn state(&self) -> StateHandle {
        StateHandle(self.shared.clone())
    }

    pub(crate) fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `self._running or self._api_sessions`
    pub(crate) fn busy(&self) -> bool {
        let shared = self.shared();
        shared.running || !shared.api_sessions.is_empty()
    }

    /// Whether a project file may not change now: a check or a command of this workspace is
    /// running, or an owned API serves the project. A background command alone does not hold the
    /// files (audit 2026-11-29): it runs on its own thread like any program beside an editor, sees a
    /// changed file when it next reads it, and its end leaves the host's writes out of its own
    /// changes ([`Workspace::note_host_write`]). The one command beside it runs on this workspace,
    /// so no write can meet it.
    pub fn writes_held(&self) -> bool {
        let shared = self.shared();
        !shared.api_sessions.is_empty() || (shared.running && shared.background.is_none())
    }

    /// A project file the host is about to change (write, delete, undo): kept while a background
    /// command runs. Noted before the change, so the run's end never sees the change unnoted; a
    /// change that then fails only leaves the path out of the run's own comparison.
    pub(crate) fn note_host_write(&self, relative: &str) {
        if let Some(written) = self.shared().host_written.as_mut() {
            written.insert(relative.to_owned());
        }
    }

    /// The tokens of `self._migration_stages`.
    pub fn migration_stage_tokens(&self) -> Vec<String> {
        self.migration_stages.keys().cloned().collect()
    }

    /// `self._packaged_app`
    pub fn packaged_app(&self) -> Option<&Marker> {
        self.packaged_app.as_ref()
    }

    /// `self._verified`, in insertion order.
    pub fn verified_rows(&self) -> Vec<Row> {
        self.verified.iter().map(|(_, row)| row.clone()).collect()
    }

    /// `self._running` (read).
    pub fn running(&self) -> bool {
        self.shared().running
    }

    /// Set `self._running` (tests that patch it, and the run methods).
    pub fn set_running(&self, running: bool) {
        self.shared().running = running;
    }

    /// The sandbox state `_execute`, `_policy` and `_sweep` read, with the live lease ports.
    pub(crate) fn sandbox(&self) -> Sandbox {
        let lease_ports = self
            .lease_snapshot()
            .into_iter()
            .map(|row| row.port)
            .collect();
        Sandbox {
            root: self.root.clone(),
            host: Host {
                root: self.root_text.clone(),
                tools: self.tools.clone(),
                lease_ports,
            },
            sdk: self.sdk.clone(),
            arm64: cfg!(target_arch = "aarch64"),
        }
    }

    /// `str(self.root / relative)`.
    pub(crate) fn path_of(&self, relative: &str) -> String {
        PyPath::new(&self.root_text).join(relative).as_string()
    }

    // -----------------------------------------------------------------------------------------
    // Seal receipts

    pub(crate) fn read_seal_receipt(&self) -> Result<Option<Vec<u8>>> {
        match self
            .root
            .bytes(".earendel/app-seals.json", true, MAX_FILE_BYTES)
        {
            Ok(payload) => Ok(Some(payload)),
            Err(FsError::Workspace(WorkspaceError::FileNotFound)) => Ok(None),
            Err(FsError::Workspace(_)) => Err(WorkspaceError::InvalidAppReceipt.into()),
            Err(error) => Err(error.into()),
        }
    }

    /// `_validate_seal_receipt(payload)`: the receipt, or `invalid_app_receipt`.
    pub(crate) fn validate_seal_receipt(&self, payload: &[u8]) -> Result<Receipt> {
        validate_seal_receipt(payload, &self.root_text)
            .ok_or(Error::Workspace(WorkspaceError::InvalidAppReceipt))
    }

    pub(crate) fn restore_seal_receipt(&self, previous: Option<&[u8]>) -> Result<()> {
        match previous {
            None => self
                .root
                .parent(".earendel/app-seals.json", false, true, |parent, name| {
                    rustix::fs::unlinkat(parent, name, rustix::fs::AtFlags::empty())?;
                    Ok(())
                })?,
            Some(payload) => self
                .root
                .atomic(".earendel/app-seals.json", payload, true, 0o600)?,
        }
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Host facts

    /// `prerequisites()`. The plan actor puts this dict in its prompt, whose budget is pinned to
    /// the byte: programs only run_command uses are reported by commands() instead.
    pub fn prerequisites(&self) -> Prerequisites {
        Prerequisites {
            tools: self.tools.clone(),
            sandbox_available: self
                .tools
                .sandbox_exec
                .as_deref()
                .is_some_and(|p| !p.is_empty()),
            app_signing_available: executable_file("/usr/bin/codesign"),
            sdk: self.sdk.clone(),
            node_test_isolation_none: self.node_isolation_supported,
        }
    }

    /// `self._tools[name]` with Python truthiness.
    pub(crate) fn tool_path(&self, name: &str) -> Option<String> {
        self.tools
            .items()
            .into_iter()
            .find(|(key, _)| *key == name)
            .and_then(|(_, path)| path.map(str::to_owned))
    }

    /// `commands()['commands']`: which run_command programs are installed.
    pub fn command_availability(&self) -> BTreeMap<String, bool> {
        COMMAND_TOOLS
            .iter()
            .map(|(name, tool)| ((*name).to_owned(), self.tool_path(tool).is_some()))
            .collect()
    }

    /// `commands()`: which run_command programs are installed, and the package-install state (M2).
    pub fn commands(&self) -> Value {
        let commands: Map<String, Value> = self
            .command_availability()
            .into_iter()
            .map(|(k, v)| (k, Value::Bool(v)))
            .collect();
        let mirror = crate::toolchains::offline_packages();
        let install = if mirror.is_some() { "offline_mirror" } else { "unavailable_until_local_mirror" };
        let mut out = json!({"commands": commands, "package_install": install, "versions": self.tool_versions()});
        if let Some(dir) = mirror.map(|d| d.join("manifest.json")).filter(|m| m.is_file()) {
            out["mirror_manifest"] = json!(dir.to_string_lossy());
        }
        out
    }

    /// The version of each installed tool a job starts by name (`node`, `npm`, `python3`, `rustc`,
    /// `cargo`), as its own `--version` prints it; npm's from its package.json. Job 2026-11-29
    /// (20261129T221332791Z-fab8adc4) spent its first turns asking node, npm and jest for theirs.
    pub fn tool_versions(&self) -> Map<String, Value> {
        let mut out = Map::new();
        for (name, tool) in [("node", "node"), ("python3", "python"), ("rustc", "rustc"), ("cargo", "cargo")] {
            if let Some(version) = self.tool_path(tool).and_then(|path| tool_version(&path)) {
                out.insert(name.to_owned(), json!(version));
            }
        }
        if let Some(node) = self.tool_path("node") {
            let npm = crate::offline::npm_scripts(&node).into_iter().find(|(name, _)| *name == "npm");
            let version = npm.and_then(|(_, script)| {
                let package = Path::new(&script).parent()?.parent()?.join("package.json");
                let parsed: Value = serde_json::from_slice(&std::fs::read(package).ok()?).ok()?;
                parsed["version"].as_str().map(str::to_owned)
            });
            if let Some(version) = version {
                out.insert("npm".to_owned(), json!(version));
            }
        }
        out
    }

    /// `shell_programs()`: name -> path of every program run_shell's PATH offers: the run_command
    /// programs that are installed and the SHELL_TOOLS macOS ships in /bin, /usr/bin or /sbin.
    pub fn shell_programs(&self) -> BTreeMap<String, String> {
        let mut programs = BTreeMap::new();
        for (name, tool) in COMMAND_TOOLS {
            if let Some(path) = self.tool_path(tool) {
                programs.insert((*name).to_owned(), path);
            }
        }
        // npm and npx (scripts run by node) only with the offline cache: without it they cannot install.
        if crate::toolchains::offline_packages().is_some_and(|p| p.join("npm/cache").is_dir()) {
            if let Some(node) = self.tool_path("node") {
                for (name, script) in crate::offline::npm_scripts(&node) {
                    programs.insert(name.to_owned(), script);
                }
            }
        }
        // shellcheck, when Homebrew installed it: shell_check runs it at error severity (collaudo-unica).
        if let Some(found) = ["/opt/homebrew/bin/shellcheck", "/usr/local/bin/shellcheck"].into_iter().find(|p| executable_file(p)) {
            programs.insert("shellcheck".to_owned(), py_realpath(found));
        }
        // `sh` is the same shell: zsh started under that name emulates sh (run 1b: `sh -c "$c"` found no sh).
        programs.insert("sh".to_owned(), SHELL_COMMAND[0].to_owned());
        for name in SHELL_TOOLS {
            if let Some(found) = [format!("/bin/{name}"), format!("/usr/bin/{name}"), format!("/sbin/{name}")]
                .into_iter()
                .find(|path| executable_file(path))
            {
                programs.insert((*name).to_owned(), found);
            }
        }
        programs
    }

    /// The programs the host puts first on a protected or open command's PATH, name -> path: its
    /// own Python, node (with npm and npx), rustc, cargo, ffmpeg and ffprobe, where installed.
    pub fn terminal_programs(&self) -> BTreeMap<String, String> {
        let mut programs = BTreeMap::new();
        for (name, tool) in COMMAND_TOOLS.iter().chain([("cargo", "cargo")].iter()) {
            if let Some(path) = self.tool_path(tool) {
                programs.insert((*name).to_owned(), path);
            }
        }
        if let Some(node) = self.tool_path("node") {
            for (name, script) in crate::offline::npm_scripts(&node) {
                programs.insert(name.to_owned(), script);
            }
        }
        programs
    }

    /// `install_package(name, ecosystem)` when no offline mirror is installed on this Mac (the answer
    /// of [`Workspace::install_offline`] then, and of the helper's handle-less call).
    pub fn install_package(name: &str) -> Value {
        json!({"ok": false, "reason": "package_mirror_unavailable", "package": pycompat::text::head(name, 100),
               "detail": "The offline package mirror is not installed on this Mac (scripts/offline-packages.sh). Use the standard library and the installed tools listed by the host."})
    }

    /// Python cancels a task awaiting `run`, `run_command`, `run_shell`, `admission`,
    /// `observe_app` or `stage_migration` with `asyncio.CancelledError`; its process group is
    /// killed and the private state cleaned before the error propagates. Here the async host sets
    /// this event (for the next call) and sets it to abort: the call then returns
    /// [`Error::Aborted`] after the same cleanup.
    pub fn set_abort(&mut self, abort: Option<Event>) {
        self.abort = abort;
    }

    /// Install the constructor of the copied-data store (`DataStore(self.root)` in Python).
    pub fn set_data_store_factory(&mut self, factory: DataStoreFactory) {
        self.data_factory = Some(factory);
    }
}

/// `prerequisites()` as a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prerequisites {
    pub tools: Tools,
    pub sandbox_available: bool,
    pub app_signing_available: bool,
    pub sdk: Option<String>,
    pub node_test_isolation_none: bool,
}

impl Prerequisites {
    pub fn to_json(&self) -> Value {
        let mut tools = Map::new();
        tools.insert("python".into(), json!(self.tools.python));
        for (name, value) in [
            ("rustc", &self.tools.rustc),
            ("cargo", &self.tools.cargo),
            ("node", &self.tools.node),
            ("sandbox-exec", &self.tools.sandbox_exec),
            ("clang", &self.tools.clang),
        ] {
            tools.insert(name.into(), json!(value));
        }
        json!({
            "platform": "Darwin",
            "tools": tools,
            "sandbox_available": self.sandbox_available,
            "app_signing_available": self.app_signing_available,
            // sorted(LOOPBACK_PROFILES)
            "loopback_profiles": [CheckProfile::NodeTest, CheckProfile::PythonTest],
            "sdk": self.sdk,
            "runtime_child_processes": true,
            "node_test_isolation_none": self.node_test_isolation_none,
            "compiler_children": "trusted_rustc_clang_only",
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Seal receipt validation

/// A validated `.earendel/app-seals.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub files: Vec<Row>,
    pub packaged: Marker,
}

/// `type(value) is int` for a JSON number: written without fraction or exponent.
fn json_int(value: &Value) -> Option<i128> {
    let Value::Number(number) = value else {
        return None;
    };
    let text = number.to_string();
    if text.contains(['.', 'e', 'E']) {
        return None;
    }
    text.parse::<i128>().ok().or(Some(i128::MAX))
}

fn keys_are(map: &Map<String, Value>, keys: &[&str]) -> bool {
    map.len() == keys.len() && keys.iter().all(|key| map.contains_key(*key))
}

/// Python's `Path(app).stem` for `build/<name>.app`.
fn app_stem(app: &str) -> &str {
    crate::paths::py_stem(app.rsplit('/').next().unwrap_or(app))
}

/// `_validate_seal_receipt`'s checks; `None` is `invalid_app_receipt`.
pub fn validate_seal_receipt(payload: &[u8], root: &str) -> Option<Receipt> {
    // `json.loads(bytes)` decodes UTF-8 with or without a BOM (UTF-16/32 receipts, which
    // Python would also accept, are refused here: the host only ever writes ASCII JSON).
    let payload = payload.strip_prefix(b"\xef\xbb\xbf").unwrap_or(payload);
    let text = std::str::from_utf8(payload).ok()?;
    let data: Value = serde_json::from_str(text).ok()?;
    let data = data.as_object()?;
    if !keys_are(data, &["version", "root", "files", "packaged"])
        || json_int(&data["version"]) != Some(1)
        || data["root"].as_str() != Some(root)
    {
        return None;
    }
    let files = data["files"].as_array()?;
    if !(3..=MAX_FILES).contains(&files.len()) {
        return None;
    }
    let sha = pycompat::pyre!("[0-9a-f]{64}");
    let file_path = pycompat::pyre!(r"build/([A-Za-z0-9][A-Za-z0-9 _-]{0,63})\.app/Contents/(.+)");
    let mut rows = Vec::new();
    let mut paths: HashSet<String> = HashSet::new();
    let mut total: i128 = 0;
    for row in files {
        let row = row.as_object()?;
        if !keys_are(
            row,
            &["path", "bytes", "sha256", "kind", "executable", "mode"],
        ) {
            return None;
        }
        let path = row["path"].as_str()?;
        if paths.contains(path) {
            return None;
        }
        let bytes = json_int(&row["bytes"])?;
        if !(0..=MAX_ARCHIVE_BYTES as i128).contains(&bytes) {
            return None;
        }
        let sha256 = row["sha256"].as_str()?;
        if !sha.is_fullmatch(sha256) || row["kind"].as_str() != Some("artifact") {
            return None;
        }
        let executable = row["executable"].as_bool()?;
        let mode = json_int(&row["mode"])?;
        if mode != if executable { 0o755 } else { 0o644 } {
            return None;
        }
        let found = file_path.fullmatch(path)?;
        let (name, inner) = (found.group(1)?, found.group(2)?);
        let binary = format!("MacOS/{name}");
        if ![
            binary.as_str(),
            "Info.plist",
            "_CodeSignature/CodeResources",
        ]
        .contains(&inner)
            || executable != (inner == binary)
        {
            return None;
        }
        paths.insert(path.to_owned());
        total += bytes;
        rows.push(Row {
            path: path.to_owned(),
            bytes: bytes as u64,
            sha256: sha256.to_owned(),
            kind: Kind::Artifact,
            executable,
            mode: Some(mode as u32),
        });
    }
    if total > MAX_ARCHIVE_BYTES as i128 {
        return None;
    }
    for path in &paths {
        let app = path.split("/Contents/").next().unwrap_or(path);
        let required = [
            format!("{app}/Contents/MacOS/{}", app_stem(app)),
            format!("{app}/Contents/Info.plist"),
            format!("{app}/Contents/_CodeSignature/CodeResources"),
        ];
        if !required.iter().all(|r| paths.contains(r)) {
            return None;
        }
    }
    let marker = data["packaged"].as_object()?;
    if !keys_are(marker, &["path", "executable", "info", "build_sha256"]) {
        return None;
    }
    let path = marker["path"].as_str()?;
    if !pycompat::pyre!(r"build/[A-Za-z0-9][A-Za-z0-9 _-]{0,63}\.app").is_fullmatch(path) {
        return None;
    }
    let executable = format!("{path}/Contents/MacOS/{}", app_stem(path));
    let info = format!("{path}/Contents/Info.plist");
    if marker["executable"].as_str() != Some(executable.as_str())
        || marker["info"].as_str() != Some(info.as_str())
        || !paths.contains(&executable)
        || !paths.contains(&info)
    {
        return None;
    }
    let build_sha256 = marker["build_sha256"].as_str()?;
    if !sha.is_fullmatch(build_sha256) {
        return None;
    }
    Some(Receipt {
        files: rows,
        packaged: Marker {
            path: path.to_owned(),
            executable,
            info,
            build_sha256: build_sha256.to_owned(),
        },
    })
}
