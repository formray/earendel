//! Runs: `check_identity`, `_commands`, `_input`, `_probe` with its cache, `run`, `command_argv`,
//! `run_command`, `run_shell` and `admission`.
//!
//! Every child goes through [`Sandbox::execute`] (`ffi::spawn`). Python's coroutines become
//! blocking calls: where Python awaited `_probe`/`_execute`, these block the calling thread.

use crate::check_profile::CheckProfile;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::{json, Value};

use crate::exec::{uuid4_hex, Event, ExecError, Outcome, Request, Sweep};
use crate::paths::parts;
use crate::policy::{self, Options, Writes};
use crate::ports::TestPorts;
use crate::probe;
use crate::sweep::py_realpath;
use crate::workspace::{
    digest, Error, Prerequisites, Result, Row, Workspace, CHILD_PROFILES, COMMAND_TOOLS,
    LOOPBACK_PROFILES, MAX_COMMAND_ARGS, MAX_COMMAND_ARG_CHARS, MAX_SHELL_CHARS,
    SHELL_COMMAND,
};
use crate::{WorkspaceError, MAX_ARCHIVE_BYTES};

/// Stands for the run's private folder in the `diagnose` command; replaced at run time.
const DIAGNOSE_PRIVATE: &str = "@private@";
/// macOS's shasum and the interpreter its first line names.
const SHASUM: &str = "/usr/bin/shasum";
const SHASUM_INTERPRETER: &str = "/usr/bin/perl";

/// A Cargo.toml that names a crate: an entry under `[dependencies]`, `[dev-dependencies]` or
/// `[build-dependencies]`, or a `[dependencies.<name>]` table.
pub fn declares_dependencies(manifest: &str) -> bool {
    let mut inside = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            let section = line.trim_matches(|c| c == '[' || c == ']').trim();
            let kind = section.split('.').next().unwrap_or("");
            if ["dependencies", "dev-dependencies", "build-dependencies"].contains(&kind) && section.contains('.') {
                return true;
            }
            inside = ["dependencies", "dev-dependencies", "build-dependencies"].contains(&section);
        } else if inside && !line.is_empty() && !line.starts_with('#') && line.contains('=') {
            return true;
        }
    }
    false
}

/// `node -e RUNNER_SUMMARY <report> <runner> <args…>`: runs jest or vitest with the same node, then
/// prints their JSON report's counts as node --test does («ℹ tests N», «ℹ fail N»). A suite that could
/// not load counts as a failure; the runner's exit code is the wrapper's.
const RUNNER_SUMMARY: &str = "const {spawnSync}=require('child_process'),fs=require('fs');\
const [report,...args]=process.argv.slice(1);try{fs.unlinkSync(report)}catch{}\
const r=spawnSync(process.execPath,args,{stdio:'inherit'});let s;try{s=JSON.parse(fs.readFileSync(report,'utf8'))}catch{}\
if(s){console.log('\\u2139 tests '+(s.numTotalTests||0));console.log('\\u2139 fail '+((s.numFailedTests||0)+(s.numRuntimeErrorTestSuites||0)))}\
try{fs.unlinkSync(report)}catch{}process.exit(r.status===null?1:r.status)";

/// The language `diagnose` checks a file in, by its suffix.
pub fn diagnose_language(path: &str) -> Option<&'static str> {
    let suffix = path.rsplit_once('.').map(|(_, s)| s)?;
    Some(match suffix {
        "rs" => "rust",
        "py" => "python",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "swift" => "swift",
        _ => return None,
    })
}

/// Xcode's `swiftc`, inside /Applications/Xcode.app where the profile allows exec (the
/// /usr/bin shim is not allowed); looked up once. Not resolved: `swiftc` is a link to
/// `swift-frontend`, which acts as the driver only under its own name.
fn swiftc() -> Option<String> {
    static CELL: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    CELL.get_or_init(|| {
        let output = crate::host::run(&["/usr/bin/xcrun", "--find", "swiftc"], Some(&[("PATH", "/usr/bin:/bin")]), std::time::Duration::from_secs(5)).ok()?;
        let found = String::from_utf8(output.stdout).ok()?.trim().to_owned();
        (output.code == 0 && found.starts_with('/') && Path::new(&found).is_file()).then_some(found)
    })
    .clone()
}

/// Swift's module cache, kept between runs: a cold cache costs 15 s for Foundation and 97 s for
/// SwiftUI, a warm one about 1 s (measured 2026-10-29). Only compilers write it (diagnose runs
/// no project code), and only the system SDK's modules are built into it.
fn diagnose_module_cache() -> Option<String> {
    let directory = probe::host_temp_dir().ok()?.join("earendel-diagnose-module-cache");
    match std::fs::create_dir(&directory) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists
            && std::fs::symlink_metadata(&directory).ok()?.is_dir() => {}
        Err(_) => return None,
    }
    Some(py_realpath(&directory.to_string_lossy()))
}

/// The dict a run returns: `{'ok', 'exit_code', 'stdout', 'stderr', 'timed_out', 'cancelled'}`
/// plus, depending on the path, `'artifacts'`, `'reason'`, `'prerequisites'`, `'commands'`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub ok: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub cancelled: bool,
    pub artifacts: Option<Vec<Row>>,
    pub reason: Option<String>,
    pub prerequisites: Option<Prerequisites>,
    /// `commands()['commands']` (a name → installed map) or, for run_shell, the sorted names.
    pub commands: Option<Value>,
    /// What a program that starts outside the project (Rust tests, a window app) left in its
    /// working directory; set only when something was left.
    pub working_directory_writes: Option<Vec<String>>,
    /// Where a command ran when not in the strict sandbox: "protected" or "open".
    pub backend: Option<&'static str>,
    /// Cargo built this executable locally, but it does not fit in the project download.
    pub local_executable: Option<String>,
}

impl Report {
    /// `base`: nothing ran; `artifacts: []` when the method's base has it.
    pub fn base(artifacts: bool) -> Report {
        Report {
            artifacts: artifacts.then(Vec::new),
            ..Report::default()
        }
    }

    pub fn with_reason(mut self, reason: impl Into<String>) -> Report {
        self.reason = Some(reason.into());
        self
    }

    pub fn from_outcome(outcome: &Outcome) -> Report {
        Report {
            ok: outcome.ok,
            exit_code: outcome.exit_code,
            stdout: outcome.stdout.clone(),
            stderr: outcome.stderr.clone(),
            timed_out: outcome.timed_out,
            cancelled: outcome.cancelled,
            reason: outcome.reason.map(str::to_owned),
            ..Report::default()
        }
    }

    pub fn to_json(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("ok".into(), json!(self.ok));
        map.insert("exit_code".into(), json!(self.exit_code));
        map.insert("stdout".into(), json!(self.stdout));
        map.insert("stderr".into(), json!(self.stderr));
        map.insert("timed_out".into(), json!(self.timed_out));
        map.insert("cancelled".into(), json!(self.cancelled));
        if let Some(artifacts) = &self.artifacts {
            map.insert(
                "artifacts".into(),
                Value::Array(artifacts.iter().map(Row::to_json).collect()),
            );
        }
        if let Some(reason) = &self.reason {
            map.insert("reason".into(), json!(reason));
        }
        if let Some(prerequisites) = &self.prerequisites {
            map.insert("prerequisites".into(), prerequisites.to_json());
        }
        if let Some(commands) = &self.commands {
            map.insert("commands".into(), commands.clone());
        }
        if let Some(names) = &self.working_directory_writes {
            map.insert("working_directory_writes".into(), json!(names));
        }
        if let Some(path) = &self.local_executable {
            map.insert("local_executable".into(), json!(path));
        }
        if let Some(backend) = self.backend {
            map.insert("backend".into(), json!(backend));
        }
        Value::Object(map)
    }
}

/// `check_identity`'s answer: the raw `(profile, path)` or the identity of equivalent checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    /// `(profile, path)` unchanged.
    Raw,
    /// `(profile, tuple(tuple(argv) for argv in commands))`
    Rust(String, Vec<Vec<String>>),
    /// `(profile, path or 'tests')`
    Python(String, String),
    /// `(profile, tuple(files))`
    Node(String, Vec<String>),
}

/// A command line as the caller sent it: a list of strings, or anything else (the JSON boundary
/// for Python's `isinstance(argv, (list, tuple))` / `isinstance(a, str)` checks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Argv {
    Strings(Vec<String>),
    Invalid,
}

/// `stdin=`: `None`, bytes, or a value of another type (refused with `invalid_command_input`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Input {
    #[default]
    None,
    Bytes(Vec<u8>),
    Invalid,
}

/// A positive number of seconds, infinity included (no wall limit); the JSON boundary passes NaN
/// for a non-number or a bool. Founder decision 2026-11-29: no fixed wall-clock ceiling cuts a run
/// that still prints or computes (the old ceiling was 600 s); a dead or silent and idle run is
/// stopped by [`IDLE_STOP_S`] instead.
fn valid_timeout(timeout: f64) -> bool {
    timeout > 0.0
}

/// A command or check that printed nothing and whose processes used no CPU time for this long is
/// stopped (`exec::IDLE_STOPPED`): it is waiting for something that does not come (input, a
/// server or a timer it started and never closed). One that prints or computes is never stopped.
pub const IDLE_STOP_S: f64 = 300.0;

/// [`Workspace::protected_fence`]: what a protected command runs with.
pub(crate) struct ProtectedFence {
    /// The real paths of the programs it may start, swept after it.
    pub(crate) programs: BTreeSet<String>,
    pub(crate) policy: String,
    pub(crate) env_set: Vec<(String, String)>,
    pub(crate) cargo_config: Option<String>,
}

/// Present while the host makes the project's venv ([`Workspace::ensure_python`]).
const VENV_MAKING: &str = ".earendel/venv-making";

/// `Path.mkdir()` (mode 0o777 under the umask; fails when it exists).
pub(crate) fn mkdir(path: &Path) -> Result<()> {
    std::fs::create_dir(path).map_err(Error::from)
}

impl Workspace {
    /// Keep a private list of module members bound to the last seal. The paths in this hint
    /// are never opened. Only a member still in the guarded source manifest, with its exact
    /// previous hash, can accompany a change to that same module.
    fn swift_module_files(&self, changes: &[(String, String)]) -> Result<BTreeMap<String, String>> {
        let mut files: BTreeMap<_, _> = changes.iter().cloned().collect();
        let Some(seal) = self.seal_receipt.as_deref() else { return Ok(files) };
        let Ok(payload) = self.root.bytes(".earendel/swift-module.json", true, crate::MAX_FILE_BYTES) else { return Ok(files) };
        let Ok((id, prior)) = serde_json::from_slice::<(String, BTreeMap<String, String>)>(&payload) else { return Ok(files) };
        if id != digest(seal) || !files.keys().any(|name| prior.contains_key(name)) {
            return Ok(files);
        }
        let current: BTreeMap<_, _> = self.source_hashes()?.into_iter().collect();
        for (path, hash) in prior {
            if !files.contains_key(&path) && path.ends_with(".swift") && current.get(&path) == Some(&hash) {
                files.insert(path, hash);
            }
        }
        Ok(files)
    }

    /// A one-module SwiftUI or AppKit application. Only use this job's source snapshots. Never adopt a
    /// binary, compiler arguments, installer, plist or signature supplied by the project.
    pub fn package_swift_app(&mut self, changes: &[(String, String)], cancel: &Event) -> Result<bool> {
        let files = self.swift_module_files(changes)?;
        let mut sources = Vec::new();
        let mut entry = None;
        let main = pycompat::pyre!(r"(?m)^\s*@main\s+(?:public\s+)?struct\s+([A-Za-z][A-Za-z0-9_]{0,63})\s*:\s*(?:SwiftUI\.)?App\b");
        for (path, hash) in &files {
            if !path.ends_with(".swift") || path.split('/').any(|p| matches!(p.to_ascii_lowercase().as_str(),
                "build" | "target" | "tests" | "test" | "packages" | "vendor")) {
                continue;
            }
            let source = self.read_file(path)?;
            if digest(source.as_bytes()) != *hash {
                return Err(WorkspaceError::ArtifactChanged.into());
            }
            let parent = Path::new(path).parent();
            for found in main.finditer(&source) {
                let Some(name) = found.group(1) else { return Ok(false) };
                let name = name.strip_suffix("App").filter(|s| !s.is_empty()).unwrap_or(name);
                if entry.replace((parent, name.to_owned(), None)).is_some() {
                    return Ok(false);
                }
            }
            if source.lines().any(|line| matches!(line.trim(), "import AppKit" | "import Cocoa"))
                && source.contains("NSApplication.shared") && source.contains(".run()") && !source.contains("@main") {
                let title = pycompat::pyre!(r#"(?m)^\s*[\w.]+\.title\s*=\s*"([a-zA-Z0-9][a-zA-Z0-9 _-]{0,47})""#);
                let name = title.search(&source).and_then(|m| m.group(1)).unwrap_or("Progetto");
                if entry.replace((parent, name.to_owned(), Some(path))).is_some() {
                    return Ok(false);
                }
            }
            sources.push((parent, source, path, hash));
        }
        let Some((parent, mut name, script)) = entry else { return Ok(false) };
        sources.retain(|(dir, ..)| *dir == parent);
        let app = format!("build/{name}.app");
        let target = self.root.path().join(&app);
        // A project may have already built its own copy. Leave that one untouched.
        // Use a distinct sealed output and the original display name for the download.
        if (target.exists() || crate::files::is_symlink(&target)) && self.check_app(&app, true).is_err() {
            if crate::files::is_symlink(&target) || !target.join("Contents/MacOS").is_dir() || name.len() > 53 {
                return Ok(false);
            }
            name.push_str(" - Earendel");
            let alternate = format!("build/{name}.app");
            let other = self.root.path().join(&alternate);
            if (other.exists() || crate::files::is_symlink(&other)) && self.check_app(&alternate, true).is_err() {
                return Ok(false);
            }
        }
        let (Some(compiler), Some(sdk), Some(cache)) = (swiftc(), self.sdk.clone(), diagnose_module_cache()) else {
            return Ok(false);
        };
        if cancel.is_set() || !self.sandbox_ready() || self.begin(true).is_none() {
            return Ok(false);
        }
        let relative = format!(".earendel-tmp/swift-{}", uuid4_hex());
        let private = PathBuf::from(self.path_of(&relative));
        let binary = format!("{relative}/app");
        let built = (|| -> Result<bool> {
            self.root.mkdir(&relative)?;
            if !self.probe(&private, false, false, true, false)? { return Ok(false); }
            let mut command = vec![compiler, "-sdk".into(), sdk,
                "-module-name".into(), "EarendelApplication".into(), "-module-cache-path".into(), cache.clone(),
                "-o".into(), self.path_of(&binary)];
            if script.is_none() { command.push("-parse-as-library".into()); }
            for (index, (_, source, original, _)) in sources.iter().enumerate() {
                let path = if script == Some(*original) { format!("{relative}/main.swift") } else { format!("{relative}/Source{index}.swift") };
                self.root.atomic(&path, source.as_bytes(), true, 0o600)?;
                command.push(self.path_of(&path));
            }
            let mut policy = self.policy_text(&private, &Options { compiler: true, writes: Writes::Private, ..Options::default() })?;
            policy.push_str(&format!("\n(allow file-read* file-write* (subpath {}))", policy::quote(&cache)));
            let mut request = Request::new(command, policy, &private, f64::INFINITY);
            request.cancel = self.stop_events(Some(cancel));
            request.idle_limit = Some(self.idle_stop_s);
            request.idle_lifted = self.idle_lifted.clone();
            request.cwd = Some(private.clone());
            let outcome = self.execute(request)?;
            if !outcome.ok || cancel.is_set() || self.lease_cancelled() { return Ok(false); }
            self.record_artifact(&binary)?;
            Ok(true)
        })();
        self.end();
        let result = built.and_then(|built| {
            if !built || cancel.is_set() { return Ok(false); }
            let mut module = BTreeMap::new();
            for (_, _, path, hash) in sources {
                if digest(self.read_file(path)?.as_bytes()) != *hash {
                    return Err(WorkspaceError::ArtifactChanged.into());
                }
                module.insert(path, hash);
            }
            self.package_executable(&name, &binary, Some(cancel))?;
            if let Some(seal) = &self.seal_receipt {
                let receipt = json!([digest(seal), module]).to_string();
                self.atomic_checked(".earendel/swift-module.json", receipt.as_bytes(), true, 0o600)?;
            }
            Ok(true)
        });
        self.verified.remove(&binary);
        let _ = std::fs::remove_dir_all(&private);
        result
    }

    /// The `_execute` stop events: `cancel_event` and `self._lease_cancel`, whichever exist.
    pub(crate) fn stop_events(&self, cancel: Option<&Event>) -> Vec<Event> {
        let mut events: Vec<Event> = cancel.cloned().into_iter().collect();
        if let Some(lease_cancel) = self.shared().lease_cancel.clone() {
            events.push(lease_cancel);
        }
        events
    }

    /// `await self._execute(...)`, with `ExecError` mapped to what Python lets escape.
    pub(crate) fn execute(&self, mut request: Request<'_>) -> Result<Outcome> {
        #[cfg(test)]
        {
            let mut hooks = self.hooks.lock().unwrap_or_else(|e| e.into_inner());
            hooks.execute_calls += 1;
            if let Some(hook) = hooks.execute.as_mut() {
                return Ok(hook(&request.argv));
            }
        }
        let task_abort = request.abort.is_none() && self.abort.is_some();
        if task_abort {
            request.abort = self.abort.clone();
        }
        self.sandbox()
            .execute(request)
            .map_err(|error| match error {
                ExecError::Policy(error) => Error::from(error),
                ExecError::Value => Error::Value,
                // The task was cancelled, or an enclosing `asyncio.timeout` fired (stage_migration:
                // Python's TimeoutError).
                ExecError::Aborted if task_abort => Error::Aborted,
                ExecError::Aborted => Error::Timeout,
                // Not used by the workspace (no spawn callbacks).
                ExecError::Callback(_) => Error::Value,
            })
    }

    /// `self._policy(private, **options)`
    pub(crate) fn policy_text(&self, private: &Path, options: &Options) -> Result<String> {
        Ok(self.sandbox().policy(private, options)?)
    }

    /// `await self._probe(private, loopback, gui, compiler, children)`: prove the profile's sandbox
    /// on this Mac with owned canaries (cached per flags and live leases).
    pub(crate) fn probe(
        &self,
        private: &Path,
        loopback: bool,
        gui: bool,
        compiler: bool,
        children: bool,
    ) -> Result<bool> {
        self.probe_with(private, loopback, gui, compiler, children, None)
    }

    /// `_probe` with the run interrupted when `abort` is set (an enclosing `asyncio.timeout`).
    pub(crate) fn probe_with(
        &self,
        private: &Path,
        loopback: bool,
        gui: bool,
        compiler: bool,
        children: bool,
        abort: Option<&Event>,
    ) -> Result<bool> {
        #[cfg(test)]
        if let Some(verdict) = self.hooks.lock().unwrap_or_else(|e| e.into_inner()).probe {
            return Ok(verdict);
        }
        let key = (
            loopback,
            gui,
            compiler,
            children,
            if loopback {
                self.lease_snapshot()
            } else {
                Vec::new()
            },
        );
        if self.shared().probe_cache.contains(&key) {
            return Ok(true);
        }
        // Owned canaries only; never inspect personal files to demonstrate denial.
        let outer = probe::TemporaryDirectory::canary()?;
        let outside = outer.0.join("private.txt");
        std::fs::write(&outside, "controlled canary")?;
        let target = outer.0.join("forbidden.txt");
        let code = probe::probe_code(
            &outside.to_string_lossy(),
            &target.to_string_lossy(),
            compiler,
        );
        let probe_private = private.join(format!("probe-{}", uuid4_hex()));
        mkdir(&probe_private)?;
        let policy = self.policy_text(
            &probe_private,
            &Options {
                loopback,
                gui,
                compiler,
                children,
                ..Options::default()
            },
        )?;
        let argv = vec![
            self.tools.python.clone(),
            "-I".into(),
            "-B".into(),
            "-c".into(),
            code,
        ];
        let mut request = Request::new(argv, policy, &probe_private, 10.0);
        request.cancel = self.stop_events(None);
        request.abort = abort.cloned();
        let result = self.execute(request)?;
        let verified = probe::verified(
            result.ok,
            &result.stdout,
            compiler,
            children,
            &outside,
            &target,
        );
        if verified {
            self.shared().probe_cache.insert(key);
        }
        Ok(verified)
    }

    /// `_input(path, default)`: a source symlink or absent entrypoint never reaches a subprocess.
    fn input(&self, path: &str, default: &str) -> Result<String> {
        let selected = if path.is_empty() { default } else { path };
        parts(selected, false)?;
        self.source_bytes(selected)?;
        Ok(self.path_of(selected))
    }

    /// `check_identity(profile, path)`: read-only identity of equivalent checks, never an
    /// execution permit.
    ///
    /// Node test identities retain the exact ordered file arguments produced by _commands, so a
    /// multi-file suite never aliases one of its members. Rust identities retain every argv in
    /// the full command sequence, so the default entrypoint aliases main.rs without conflating
    /// build and test. Invalid inputs keep their raw identity and still reach run's original
    /// rejection; this method neither executes nor changes check authority.
    pub fn check_identity(&self, profile: &str, path: &str) -> Identity {
        let Some(profile @ (CheckProfile::NodeTest | CheckProfile::PythonTest | CheckProfile::RustBuild | CheckProfile::RustTest)) = CheckProfile::from_name(profile) else {
            return Identity::Raw;
        };
        let identity = || -> Result<Identity> {
            // run admits the whole source tree before resolving commands.
            // Preserve that rejection for foreign/symlink/binary entries.
            self.sources()?;
            let (commands, _) = self.commands_for_with(profile, path, None)?;
            if profile == CheckProfile::RustBuild || profile == CheckProfile::RustTest {
                return Ok(Identity::Rust(profile.as_str().to_owned(), commands));
            }
            if profile == CheckProfile::PythonTest {
                return Ok(Identity::Python(
                    profile.as_str().to_owned(),
                    if path.is_empty() {
                        "tests".into()
                    } else {
                        path.into()
                    },
                ));
            }
            let prefix = format!("{}/", self.root_text);
            // jest or vitest through the summary wrapper: the runner and the path asked.
            if commands[0].get(1).is_some_and(|arg| arg == "-e") {
                let runner = if commands[0].iter().any(|arg| arg.ends_with("/vitest.mjs")) { "vitest" } else { "jest" };
                return Ok(Identity::Node(profile.as_str().to_owned(), vec![runner.to_owned(), path.to_owned()]));
            }
            // The files after the runner's own flags (`--test`, `--test-isolation=none`, `--test-force-exit`).
            let files = commands[0][1..]
                .iter()
                .filter(|value| !value.starts_with("--"))
                .map(|value| {
                    value
                        .strip_prefix(&prefix)
                        .map(str::to_owned)
                        .ok_or(Error::Value)
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Identity::Node(profile.as_str().to_owned(), files))
        };
        identity().unwrap_or(Identity::Raw)
    }

    /// `_commands(profile, path)`: the fixed command sequence of a profile and the artifacts it
    /// produces.
    pub fn commands_for(
        &self,
        profile: &str,
        path: &str,
    ) -> Result<(Vec<Vec<String>>, Vec<&'static str>)> {
        let profile = CheckProfile::from_name(profile).ok_or(WorkspaceError::UnknownProfile)?;
        self.commands_for_with(profile, path, self.cargo_registries(profile))
    }

    /// Where a cargo check's crates come from: at a tolerant level (a job's protected or open
    /// terminal, whose commands fetch from crates.io) the registries through the proxy while the Mac
    /// is online, so the checks at finish build what the terminal built; else the offline mirror.
    pub(crate) fn cargo_registries(&self, profile: CheckProfile) -> Option<u16> {
        let fenced = self.terminal.tolerant() && !self.open();
        (matches!(profile, CheckProfile::CargoBuild | CheckProfile::CargoTest) && fenced).then(|| self.registries.resolve()).flatten()
    }

    /// The open level: the Mac's own terminal, whose checks run the project's own commands.
    fn open(&self) -> bool {
        self.terminal == crate::terminal::Terminal::Open
    }

    /// A check at the open level (founder decision 2026-11-30): the project's own command, as a
    /// developer types it in the project folder: `cargo test` / `cargo build`, `npm test` when
    /// package.json has a test script, pytest or unittest with the project's own venv. None for a
    /// profile that runs as at every level.
    fn open_commands(&self, profile: CheckProfile, path: &str) -> Result<Option<Vec<Vec<String>>>> {
        match profile {
            CheckProfile::CargoBuild | CheckProfile::CargoTest => {
                let cargo = self.tool_path("cargo").ok_or(WorkspaceError::CargoDisabledUntrustedBuildScripts)?;
                let mut command = vec![cargo, if profile == CheckProfile::CargoTest { "test" } else { "build" }.to_string(), "--quiet".into()];
                if profile == CheckProfile::CargoBuild {
                    command.push("--bins".into());
                }
                Ok(Some(vec![command]))
            }
            CheckProfile::NodeTest if path.is_empty() => {
                let Some(args) = self.default_npm_test_args()? else { return Ok(None); };
                let npm = self.tool_path("node")
                    .and_then(|node| Path::new(&node).parent().map(|dir| dir.join("npm")))
                    .filter(|npm| npm.is_file())
                    .map(|npm| npm.to_string_lossy().into_owned())
                    .or_else(|| crate::workspace::which_in("npm", &crate::terminal::open_path()));
                let npm = npm.ok_or(WorkspaceError::MissingNpm)?;
                Ok(Some(vec![std::iter::once(npm).chain(args).collect()]))
            }
            CheckProfile::NodeTest | CheckProfile::NodeCheck | CheckProfile::PythonCheck | CheckProfile::PythonTest | CheckProfile::RustBuild | CheckProfile::RustTest
            | CheckProfile::ShellCheck | CheckProfile::ShellTest | CheckProfile::LaunchGui | CheckProfile::LaunchCli | CheckProfile::Diagnose
            | CheckProfile::ScriptSyntax | CheckProfile::CheckWeb | CheckProfile::CheckStaticFile | CheckProfile::CheckMedia | CheckProfile::Recipe | CheckProfile::SqliteMigrate => Ok(None),
        }
    }

    /// The project's own venv at the open level, as a developer makes it: `.venv`, `venv` or `build/venv`.
    fn open_venv_python(&self) -> Option<String> {
        [".venv", "venv", "build/venv"].iter().map(|dir| format!("{}/{dir}/bin/python", self.root_text)).find(|python| Path::new(python).is_file())
    }

    /// [`Workspace::commands_for`] with the registry proxy's port for a cargo check (`None`: the
    /// offline mirror).
    pub(crate) fn commands_for_with(
        &self,
        profile: CheckProfile,
        path: &str,
        registries: Option<u16>,
    ) -> Result<(Vec<Vec<String>>, Vec<&'static str>)> {
        if self.open() {
            if let Some(commands) = self.open_commands(profile, path)? {
                return Ok((commands, vec![]));
            }
        }
        let build = self.path_of("build");
        let tool = |name: &str| self.tool_path(name);
        match profile {
            CheckProfile::RustBuild | CheckProfile::RustTest => {
                let rustc = tool("rustc").ok_or(WorkspaceError::MissingRustc)?;
                let clang = match (tool("clang"), self.sdk.as_deref().filter(|s| !s.is_empty())) {
                    (Some(clang), Some(_)) => clang,
                    _ => return Err(WorkspaceError::MissingMacosSdk.into()),
                };
                // A Cargo-style layout keeps its entry in src/main.rs (build 22, m3: «file_not_found»).
                let default = if path.is_empty() && self.source_bytes("main.rs").is_err() && self.source_bytes("src/main.rs").is_ok() { "src/main.rs" } else { "main.rs" };
                let source = self.input(path, default)?;
                let binary = format!(
                    "{build}/{}",
                    if profile == CheckProfile::RustTest {
                        "tests"
                    } else {
                        "app"
                    }
                );
                let command = vec![
                    rustc,
                    "--edition=2021".into(),
                    source,
                    "-o".into(),
                    binary.clone(),
                    "-C".into(),
                    format!("linker={clang}"),
                ];
                if profile == CheckProfile::RustTest {
                    let mut test = command;
                    test.push("--test".into());
                    return Ok((vec![test, vec![binary]], vec![]));
                }
                Ok((vec![command], vec!["build/app"]))
            }
            CheckProfile::Diagnose => Ok((self.diagnose_commands(path)?, vec![])),
            // Cargo only for a package that runs no external code at compile time (no dependencies,
            // no build.rs, no proc macro, no .cargo config: coordinator, 2026-11-25), offline, on the
            // copy [`Workspace::stage_cargo_package`] left in build/cargo, with its own CARGO_HOME
            // (the run's private home), rustc and the linker the rustc profile uses. With
            // `registries` (a tolerant level, online) the crates come from crates.io through the proxy.
            CheckProfile::CargoBuild | CheckProfile::CargoTest => {
                let cargo = tool("cargo").ok_or(WorkspaceError::CargoDisabledUntrustedBuildScripts)?;
                let rustc = tool("rustc").ok_or(WorkspaceError::MissingRustc)?;
                let clang = match (tool("clang"), self.sdk.as_deref().filter(|s| !s.is_empty())) {
                    (Some(clang), Some(_)) => clang,
                    _ => return Err(WorkspaceError::MissingMacosSdk.into()),
                };
                let verb = if profile == CheckProfile::CargoTest { "test" } else { "build" };
                let mut command = vec![cargo, verb.into()];
                if registries.is_none() {
                    command.push("--offline".into());
                }
                command.extend([
                    "--quiet".into(),
                    "--manifest-path".into(), format!("{build}/{CARGO_DIR}/Cargo.toml"),
                    "--target-dir".into(), format!("{build}/{CARGO_TARGET}"),
                    "--config".into(), format!("build.rustc={}", toml_string(&rustc)),
                    "--config".into(), format!("target.aarch64-apple-darwin.linker={}", toml_string(&clang)),
                ]);
                // Online at a tolerant level, crates.io through the proxy. Otherwise dependencies come only
                // from the curated mirror, a directory source cargo checks file by file against its pinned
                // checksums; a crate not there is cargo's «no matching package».
                if let Some(port) = registries {
                    command.push("--config".into());
                    command.push(format!("http.proxy={}", toml_string(&format!("127.0.0.1:{port}"))));
                } else if let Some(packages) = crate::toolchains::offline_packages().filter(|p| crate::toolchains::has_ecosystem(p, "cargo")) {
                    let vendor = packages.join("cargo/vendor").to_string_lossy().into_owned();
                    command.push("--config".into());
                    command.push("source.crates-io.replace-with=\"earendel-offline\"".into());
                    command.push("--config".into());
                    command.push(format!("source.earendel-offline.directory={}", toml_string(&vendor)));
                } else if self.source_bytes("Cargo.toml").ok().is_some_and(|b| declares_dependencies(&String::from_utf8_lossy(&b))) {
                    // The crates are not here (yet): say so, not cargo's «failed to download».
                    let answer = crate::offline::not_in_place(&crate::toolchains::mirror_dir(), "cargo", "");
                    return Err(if answer["reason"] == "package_mirror_downloading" { WorkspaceError::PackageMirrorDownloading } else { WorkspaceError::PackageMirrorUnavailable }.into());
                }
                if profile == CheckProfile::CargoBuild {
                    command.push("--bins".into());
                }
                Ok((vec![command], vec![]))
            }
            CheckProfile::PythonCheck => {
                let sources = if path.is_empty() {
                    self.sources()?
                        .into_iter()
                        .filter(|row| row.path.ends_with(".py"))
                        .map(|row| self.path_of(&row.path))
                        .collect()
                } else {
                    vec![self.input(path, path)?]
                };
                if sources.is_empty() {
                    return Err(WorkspaceError::MissingPythonSource.into());
                }
                let code = "import pathlib,sys; [compile(pathlib.Path(p).read_text(encoding=\"utf-8\"),p,\"exec\") for p in sys.argv[1:]]";
                let mut command = vec![
                    self.tools.python.clone(),
                    "-I".into(),
                    "-B".into(),
                    "-c".into(),
                    code.into(),
                ];
                command.extend(sources);
                Ok((vec![command], vec![]))
            }
            CheckProfile::PythonTest => {
                let target = if path.is_empty() { "tests" } else { path };
                parts(target, false)?;
                let full = self.root.path().join(target);
                // Accept an explicit test module separately from its suite.
                // Discovery with a filename pattern would also execute matching
                // modules from nested packages.
                let single = full.is_file()
                    && target.ends_with(".py")
                    && full.file_stem().and_then(|s| s.to_str()).is_some_and(|stem| {
                        (stem.starts_with("test") || stem.ends_with("_test"))
                            && stem.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    });
                if (!full.is_dir() && !single) || crate::files::is_symlink(&full) {
                    return Err(WorkspaceError::MissingTests.into());
                }
                // pytest when the project's venv has it (it also runs unittest classes), else unittest:
                // a request for pytest tests got unittest ones three times in two days of live tests
                // (2026-11-25/26), because this check knew unittest only.
                let code = r#"import os,sys,unittest,importlib.util
root,target=sys.argv[1:3]
sys.path.insert(0,root)
if importlib.util.find_spec('pytest'):
    import pytest
    sys.exit(int(pytest.main(['-q','-p','no:cacheprovider','--rootdir',root,target])))
if os.path.isfile(target):
    sys.path.insert(0,os.path.dirname(target))
    name=os.path.splitext(os.path.basename(target))[0]
    spec=importlib.util.spec_from_file_location(name,target)
    module=importlib.util.module_from_spec(spec)
    sys.modules[name]=module
    spec.loader.exec_module(module)
    suite=unittest.defaultTestLoader.loadTestsFromModule(module)
else:
    suite=unittest.defaultTestLoader.discover(target)
count=suite.countTestCases()
result=unittest.TextTestRunner(verbosity=2).run(suite)
sys.exit(0 if count and result.wasSuccessful() else 1)"#;
                let venv = if self.open() { self.open_venv_python() } else { crate::offline::venv_python(&self.root_text, &self.tools.python) };
                let python = venv.unwrap_or_else(|| self.tools.python.clone());
                Ok((
                    vec![vec![
                        python,
                        "-I".into(),
                        "-B".into(),
                        "-c".into(),
                        code.into(),
                        self.root_text.clone(),
                        self.path_of(target),
                    ]],
                    vec![],
                ))
            }
            CheckProfile::NodeCheck | CheckProfile::NodeTest => {
                let node = tool("node").ok_or(WorkspaceError::MissingNode)?;
                if profile == CheckProfile::NodeCheck {
                    return Ok((
                        vec![vec![node, "--check".into(), self.input(path, "main.js")?]],
                        vec![],
                    ));
                }
                if let Some(command) = self.node_runner_command(&node, path)? {
                    return Ok((vec![command], vec![]));
                }
                if !self.node_isolation_supported {
                    return Err(WorkspaceError::NodeTestRequiresIsolationNone.into());
                }
                if !path.is_empty() {
                    // A folder of the project runs the JavaScript test files inside it (collaudo-app,
                    // build 8: «tests» was read as a file and refused).
                    let folder = format!("{}/", path.trim_end_matches('/'));
                    let inside: Vec<String> = self
                        .sources()?
                        .into_iter()
                        .filter(|row| row.path.starts_with(&folder) && [".js", ".cjs", ".mjs"].iter().any(|s| row.path.ends_with(s)))
                        .map(|row| self.path_of(&row.path))
                        .collect();
                    if !inside.is_empty() {
                        parts(path.trim_end_matches('/'), false)?;
                        let mut command = vec![node, "--test".into(), "--test-isolation=none".into(), "--test-force-exit".into()];
                        command.extend(inside);
                        return Ok((vec![command], vec![]));
                    }
                    return Ok((
                        vec![vec![
                            node,
                            "--test".into(),
                            "--test-isolation=none".into(), "--test-force-exit".into(),
                            self.input(path, path)?,
                        ]],
                        vec![],
                    ));
                }
                let tests: Vec<String> = self
                    .sources()?
                    .into_iter()
                    .filter(|row| {
                        [".test.js", ".test.cjs", ".test.mjs"]
                            .iter()
                            .any(|s| row.path.ends_with(s))
                    })
                    .map(|row| self.path_of(&row.path))
                    .collect();
                if tests.is_empty() {
                    return Err(WorkspaceError::MissingTests.into());
                }
                let mut command = vec![node, "--test".into(), "--test-isolation=none".into(), "--test-force-exit".into()];
                command.extend(tests);
                Ok((vec![command], vec![]))
            }
            CheckProfile::LaunchGui | CheckProfile::LaunchCli => {
                if !path.is_empty() {
                    return Err(WorkspaceError::ProfilePathForbidden.into());
                }
                if profile == CheckProfile::LaunchGui {
                    if let Some(packaged) = self.packaged_app.clone() {
                        self.check_app(&packaged.path, false)?;
                        if digest(&self.check_artifact("build/app", false)?)
                            != packaged.build_sha256
                        {
                            return Err(WorkspaceError::StaleAppBundle.into());
                        }
                        return Ok((vec![vec![self.path_of(&packaged.executable)]], vec![]));
                    }
                }
                self.check_artifact("build/app", false)?;
                Ok((vec![vec![format!("{build}/app")]], vec![]))
            }
            CheckProfile::ShellCheck | CheckProfile::ShellTest | CheckProfile::ScriptSyntax | CheckProfile::CheckWeb | CheckProfile::CheckStaticFile | CheckProfile::CheckMedia | CheckProfile::Recipe | CheckProfile::SqliteMigrate => Err(WorkspaceError::UnknownProfile.into()),
        }
    }

    /// node_test with the project's own runner (collaudo-02b1e52a n3, 2026-11-26: jest tests were run
    /// by `node --test`, failed, and were rewritten for node:test). vitest when it is installed and
    /// a test file imports it or the test script names it; jest when it is installed and the test
    /// script names it or no test file imports node:test. The runner writes its JSON report, and a
    /// small node wrapper prints «ℹ tests N» and «ℹ fail N», the summary node_test's evidence reads;
    /// the runner's exit code is the check's.
    fn node_runner_command(&self, node: &str, path: &str) -> Result<Option<Vec<String>>> {
        // Where the job installed them: `npm install` typed in the project's terminal writes
        // node_modules/ beside package.json (live 2026-11-27: jest was there, the check ran
        // `node --test` and failed on «describe is not defined»); install_package writes build/node_modules.
        let found = ["node_modules", "build/node_modules"]
            .iter()
            .map(|dir| self.root.path().join(dir))
            .find(|modules| !crate::files::is_symlink(modules) && (modules.join("vitest/vitest.mjs").is_file() || modules.join("jest/bin/jest.js").is_file()));
        let Some(modules) = found else { return Ok(None) };
        let vitest = modules.join("vitest/vitest.mjs");
        let jest = modules.join("jest/bin/jest.js");
        let script = self
            .root
            .read("package.json", false)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| v.pointer("/scripts/test").and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_default();
        let is_test = |p: &str| {
            let name = p.rsplit('/').next().unwrap_or(p);
            [".js", ".cjs", ".mjs", ".ts", ".cts", ".mts", ".jsx", ".tsx"].iter().any(|s| name.ends_with(s))
                && (name.contains(".test.") || name.contains(".spec.") || p.contains("__tests__/") || p.starts_with("tests/") || p.starts_with("test/"))
        };
        let texts: Vec<String> = self
            .sources()?
            .into_iter()
            .filter(|row| is_test(&row.path))
            .filter_map(|row| self.source_bytes(&row.path).ok().map(|b| String::from_utf8_lossy(&b).into_owned()))
            .collect();
        let imports = |name: &str| texts.iter().any(|t| [format!("from '{name}'"), format!("from \"{name}\""), format!("require('{name}')"), format!("require(\"{name}\")")].iter().any(|i| t.contains(i.as_str())));
        let named = |name: &str| script.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).any(|w| w == name);
        let report = self.path_of("build/.earendel-test-report.json");
        let mut command = vec![node.to_owned(), "-e".into(), RUNNER_SUMMARY.into(), report.clone()];
        if vitest.is_file() && (imports("vitest") || named("vitest")) {
            command.extend([
                vitest.to_string_lossy().into_owned(),
                "run".into(),
                "--root".into(),
                self.root_text.clone(),
                // Its caches would go to node_modules/ at the project root, where a source listing refuses them.
                "--no-cache".into(),
                "--no-fsModuleCache".into(),
                // Not the copies the job keeps under build/ (build/try, build/recipe-src); one file at
                // a time, so servers of two files never race for the same leased port.
                "--exclude=build/**".into(),
                "--no-file-parallelism".into(),
                "--reporter=default".into(),
                "--reporter=json".into(),
                format!("--outputFile={report}"),
            ]);
        } else if jest.is_file() && (named("jest") || !imports("node:test")) {
            command.extend([jest.to_string_lossy().into_owned(), "--ci".into(), "--runInBand".into(), "--forceExit".into(), "--json".into(), format!("--outputFile={report}")]);
            // Not the copies the job keeps under build/ (build/try, build/recipe-src).
            command.extend(["--testPathIgnorePatterns=/node_modules/".into(), "--testPathIgnorePatterns=<rootDir>/build/".into()]);
            let configured = ["jest.config.js", "jest.config.ts", "jest.config.mjs", "jest.config.cjs", "jest.config.json", "package.json"]
                .iter()
                .any(|name| self.source_bytes(name).is_ok());
            if !configured {
                // Without a config jest climbs above the project looking for one and stops with an error.
                command.push(format!("--config={}", json!({"rootDir": self.root_text})));
            }
        } else {
            return Ok(None);
        }
        if !path.is_empty() {
            parts(path.trim_end_matches('/'), false)?;
            command.push(self.path_of(path.trim_end_matches('/')));
        }
        Ok(Some(command))
    }

    /// The `diagnose` profile: the compiler's own fast check of one written source file, which
    /// writes nothing in the project. Errors only; no language server stays running.
    /// Rust: the crate through `main.rs` when it exists (as rust_build compiles it), type-checked
    /// with its tests and no code generation. Python: `compile()` (syntax only; no pyflakes is
    /// bundled). C/C++: `clang -fsyntax-only` with the project root on the include path. Swift:
    /// `swiftc -typecheck` of every Swift file of the project, as `swiftc *.swift` builds them.
    fn diagnose_commands(&self, path: &str) -> Result<Vec<Vec<String>>> {
        let language = diagnose_language(path).ok_or(WorkspaceError::UnknownProfile)?;
        let file = self.input(path, path)?;
        let sdk = || self.sdk.clone().filter(|s| !s.is_empty()).ok_or(WorkspaceError::MissingMacosSdk);
        let clang = || self.tool_path("clang").ok_or(WorkspaceError::MissingMacosSdk);
        let sources = || -> Result<Vec<String>> { Ok(self.sources()?.into_iter().map(|row| row.path).collect()) };
        let command = match language {
            "rust" => {
                let rustc = self.tool_path("rustc").ok_or(WorkspaceError::MissingRustc)?;
                let root = if path != "main.rs" && sources()?.iter().any(|p| p == "main.rs") { self.input("main.rs", "main.rs")? } else { file };
                vec![
                    rustc,
                    "--edition=2021".into(),
                    "--test".into(),
                    "--error-format=short".into(),
                    "--cap-lints=allow".into(),
                    format!("--emit=metadata={DIAGNOSE_PRIVATE}/check.rmeta"),
                    root,
                ]
            }
            "python" => {
                let code = r#"import sys
source = sys.argv[1]
try:
    compile(open(source, encoding="utf-8").read(), source, "exec")
except (SyntaxError, ValueError) as e:
    where = f"{getattr(e, 'filename', None) or source}:{getattr(e, 'lineno', None) or 1}:{getattr(e, 'offset', None) or 1}"
    print(f"{where}: error: {getattr(e, 'msg', None) or e}", file=sys.stderr)
    sys.exit(1)"#;
                vec![self.tools.python.clone(), "-I".into(), "-B".into(), "-c".into(), code.into(), file]
            }
            "c" | "cpp" => {
                let cpp = language == "cpp"
                    || (path.ends_with(".h") && sources()?.iter().any(|p| [".cpp", ".cc", ".cxx", ".hpp", ".hh", ".hxx"].iter().any(|s| p.ends_with(s))));
                let mut command = vec![clang()?, "-x".into(), if cpp { "c++" } else { "c" }.into()];
                if cpp {
                    command.push("-std=gnu++20".into());
                }
                command.extend([
                    "-fsyntax-only".into(),
                    "-fno-color-diagnostics".into(),
                    "-fno-caret-diagnostics".into(),
                    "-isysroot".into(),
                    sdk()?,
                    "-I".into(),
                    self.root_text.clone(),
                    file,
                ]);
                command
            }
            _ => {
                let swiftc = swiftc().ok_or(WorkspaceError::MissingMacosSdk)?;
                let cache = diagnose_module_cache().ok_or(WorkspaceError::MissingMacosSdk)?;
                let mut command = vec![swiftc, "-typecheck".into(), "-sdk".into(), sdk()?, "-module-cache-path".into(), cache];
                command.extend(sources()?.into_iter().filter(|p| p.ends_with(".swift")).map(|p| self.path_of(&p)));
                command
            }
        };
        Ok(vec![command])
    }

    /// Mark the workspace running with a fresh lease-cancel event (`self._running = True;
    /// self._lease_cancel = asyncio.Event()`), or `None` when busy.
    pub(crate) fn begin(&self, lease_cancel: bool) -> Option<()> {
        let mut state = self.shared();
        if state.running || !state.api_sessions.is_empty() {
            return None;
        }
        state.running = true;
        if lease_cancel {
            state.lease_cancel = Some(Event::new());
        }
        Some(())
    }

    /// Begin a `run_command_as`: alone, as the background command (a `command_runner` twin), or
    /// as the one command beside a running background command; `None` when busy.
    fn begin_command(&self) -> Option<Slot> {
        let mut state = self.shared();
        if !state.api_sessions.is_empty() {
            return None;
        }
        if self.live.is_some() && self.terminal == crate::terminal::Terminal::Open {
            // Never join an exclusive run, a fenced lease or a closing group.
            if state.running && !state.open_services.iter().any(Option::is_some) {
                return None;
            }
            let index = state.open_services.iter().position(Option::is_none)?;
            if !state.running {
                state.running = true;
                state.background = Some((Vec::new(), None, true));
                state.host_written = Some(HashSet::new());
            }
            state.open_services[index] = Some(std::time::SystemTime::now());
            state.open_starts = state.open_starts.wrapping_add(1);
            return Some(Slot::OpenService(index));
        }
        if !state.running {
            state.running = true;
            if self.live.is_some() {
                state.background = Some((Vec::new(), None, false));
                state.host_written = Some(HashSet::new());
                return Some(Slot::Background);
            }
            return Some(Slot::Alone);
        }
        // Only while the background run holds its place (and its ports): not before it started, nor
        // once it is ending.
        let leased = state.background.as_ref().is_some_and(|(_, _, holding)| *holding);
        if self.live.is_none() && leased && state.beside.is_none() {
            state.beside = Some(None);
            state.beside_stop = Some(Event::new());
            return Some(Slot::Beside);
        }
        None
    }

    /// The end of a run [`Self::begin_command`] began: the workspace stays running while the
    /// other of a background command and the one beside it lasts.
    fn end_command(&self, slot: Slot) {
        let mut state = self.shared();
        match slot {
            Slot::Alone => state.running = false,
            Slot::Background | Slot::OpenService(_) => {
                state.background = None;
                state.host_written = None;
                state.running = state.beside.is_some();
            }
            Slot::Beside => {
                state.beside = None;
                state.beside_stop = None;
                state.running = state.background.is_some();
            }
        }
    }

    /// Before the background run gives its ports back: stop the command beside it, whose policy
    /// may connect to them, and wait for it to end (its process group is killed at once).
    fn stop_beside(&self) {
        // In one critical section: no command may begin beside it from now on, and the one that
        // runs is stopped.
        let stop = {
            let mut state = self.shared();
            if let Some((ports, _, holding)) = state.background.as_mut() {
                ports.clear();
                *holding = false;
            }
            state.beside_stop.clone()
        };
        let Some(stop) = stop else { return };
        stop.set();
        let asked = std::time::Instant::now();
        while self.shared().beside.is_some() && asked.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// The `finally` of the lease-cancelling runs: release leases, forget the event, not running.
    pub(crate) fn end(&self) {
        self.release_loopback_leases();
        let mut state = self.shared();
        state.lease_cancel = None;
        state.running = false;
    }

    fn lease_cancelled(&self) -> bool {
        self.shared()
            .lease_cancel
            .as_ref()
            .is_some_and(Event::is_set)
    }

    fn sandbox_ready(&self) -> bool {
        self.tool_path("sandbox-exec").is_some()
    }

    /// `async run(profile, path, cancel_event, timeout)`: one fixed check profile in its sandbox.
    /// `timeout` NaN stands for a non-number argument.
    pub fn run(
        &mut self,
        profile: &str,
        path: &str,
        cancel: Option<&Event>,
        timeout: f64,
    ) -> Result<Report> {
        let base = Report::base(true);
        if !valid_timeout(timeout) {
            return Ok(base.with_reason("invalid_profile_or_timeout"));
        }
        let profile = match CheckProfile::from_name(profile) {
            Some(p @ (CheckProfile::ShellCheck | CheckProfile::ShellTest)) => return self.run_shell_profile(p, path, cancel, timeout),
            Some(p @ (CheckProfile::NodeCheck | CheckProfile::NodeTest | CheckProfile::PythonCheck | CheckProfile::PythonTest | CheckProfile::RustBuild |
                CheckProfile::RustTest | CheckProfile::CargoBuild | CheckProfile::CargoTest | CheckProfile::LaunchGui | CheckProfile::LaunchCli | CheckProfile::Diagnose)) => p,
            None | Some(CheckProfile::ScriptSyntax | CheckProfile::CheckWeb | CheckProfile::CheckStaticFile | CheckProfile::CheckMedia | CheckProfile::Recipe | CheckProfile::SqliteMigrate) =>
                return Ok(base.with_reason("invalid_profile_or_timeout")),
        };
        if self.terminal != crate::terminal::Terminal::Open && !self.sandbox_ready() {
            return Ok(Report {
                prerequisites: Some(self.prerequisites()),
                ..base.with_reason("sandbox_unavailable")
            });
        }
        if self.begin(true).is_none() {
            return Ok(base.with_reason("workspace_busy"));
        }
        let private = PathBuf::from(self.path_of(&format!(".earendel-tmp/{}", uuid4_hex())));
        let mut ports: Option<TestPorts> = None;
        let result = self.run_steps(profile, path, cancel, timeout, &private, &mut ports);
        if let Some(ports) = ports.as_mut() {
            ports.close();
        }
        let _ = std::fs::remove_dir_all(&private);
        self.end();
        match result {
            Ok(report) => Ok(report),
            Err(Error::Workspace(error)) => Ok(Report {
                prerequisites: Some(self.prerequisites()),
                ..base.with_reason(error.code())
            }),
            Err(Error::Os(_)) => Ok(Report {
                prerequisites: Some(self.prerequisites()),
                ..base.with_reason("workspace_io_error")
            }),
            Err(error) => Err(error),
        }
    }

    /// `shell_check` and `shell_test` (collaudo-unica, 2026-11-25), run through run_shell's sandbox
    /// (its PATH has bash, zsh and the Unix tools a script calls). shell_check: every `.sh`, `.bash`
    /// and `.zsh` source (or `path`) through `bash -n`, or `zsh -n` for a zsh script, then shellcheck
    /// at error severity on the bash ones when it is installed; every error is reported, not only the
    /// first. shell_test: each script of `tests/` (or `path`), which runs the script on test data.
    fn run_shell_profile(&mut self, profile: CheckProfile, path: &str, cancel: Option<&Event>, timeout: f64) -> Result<Report> {
        const SCRIPTS: [&str; 3] = [".sh", ".bash", ".zsh"];
        let is_script = |p: &str| SCRIPTS.iter().any(|s| p.ends_with(s));
        let folder = if profile == CheckProfile::ShellTest { format!("{}/", if path.is_empty() { "tests" } else { path.trim_end_matches('/') }) } else { String::new() };
        let mut files: Vec<String> = self
            .sources()?
            .into_iter()
            .map(|row| row.path)
            .filter(|p| is_script(p) && if profile == CheckProfile::ShellTest { p.starts_with(&folder) } else { path.is_empty() || p == path })
            .collect();
        files.sort();
        if files.is_empty() {
            let reason = if profile == CheckProfile::ShellTest { "missing_tests" } else { "missing_shell_source" };
            return Ok(Report::base(true).with_reason(reason));
        }
        // Validate the entire suite before its first side effect. A syntax
        // check never runs the script and may inspect a program for use later
        // on the person's own files.
        if profile == CheckProfile::ShellTest {
            for file in &files {
                let source = self.read_file(file)?;
                if crate::command_risk::outside_project(&source, self.root()) {
                    return Ok(Report::base(true).with_reason(WorkspaceError::CommandPathOutsideProject.code()));
                }
            }
        }
        let zsh = |p: &str| p.ends_with(".zsh") || self.source_bytes(p).ok().is_some_and(|t| String::from_utf8_lossy(&t).lines().next().is_some_and(|l| l.starts_with("#!") && l.contains("zsh")));
        let quote = |p: &str| format!("'{}'", p.replace('\'', "'\\''"));
        // Protected (also Ask) deliberately omits Homebrew from PATH. Invoke
        // only the tool already resolved by the host, without widening PATH.
        let shellcheck = self.shell_programs().get("shellcheck").map(|path| {
            if self.terminal == crate::terminal::Terminal::Protected { quote(path) } else { "shellcheck".to_owned() }
        });
        let mut line = String::from("rc=0");
        for file in &files {
            let shell = if zsh(file) { "zsh" } else { "bash" };
            if profile == CheckProfile::ShellCheck {
                line.push_str(&format!("; {shell} -n {} || rc=1", quote(file)));
                if let Some(tool) = shellcheck.as_ref().filter(|_| shell == "bash") {
                    line.push_str(&format!("; {tool} --severity=error --format=gcc {} || rc=1", quote(file)));
                }
            } else {
                line.push_str(&format!("; echo '== {}'; {shell} {} || rc=1", file.replace('\'', ""), quote(file)));
            }
        }
        line.push_str("; exit $rc");
        self.run_shell(Some(&line), cancel, timeout, &Input::None)
    }

    fn run_steps(
        &mut self,
        profile: CheckProfile,
        path: &str,
        cancel: Option<&Event>,
        timeout: f64,
        private: &Path,
        ports: &mut Option<TestPorts>,
    ) -> Result<Report> {
        let base = Report::base(true);
        self.root.mkdir(&format!(
            ".earendel-tmp/{}",
            private
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        ))?;
        if cancel.is_some_and(Event::is_set) {
            return Ok(Report {
                cancelled: true,
                ..base.with_reason("cancelled")
            });
        }
        let before = self.source_hashes()?;
        let cargo = profile == CheckProfile::CargoBuild || profile == CheckProfile::CargoTest;
        // The fenced levels build a checked copy; the open level builds the project as it is.
        if cargo && !self.open() {
            self.stage_cargo_package()?;
        }
        let registries = self.cargo_registries(profile);
        let (commands, produced) = self.commands_for_with(profile, path, registries)?;
        let (loopback, gui) = (
            LOOPBACK_PROFILES.contains(&profile.as_str()),
            profile == CheckProfile::LaunchGui,
        );
        let children = CHILD_PROFILES.contains(&profile.as_str());
        // At the open level a check runs as the open commands do, without the sandbox (audit
        // 2026-11-29: a test that worked as a command failed as a check, and the build at finish
        // ran offline); its report says so, and the job's delivery note too.
        let open = self.terminal == crate::terminal::Terminal::Open;
        if !open && !self.probe(private, loopback, gui, false, children)? {
            if self.lease_cancelled() || cancel.is_some_and(Event::is_set) {
                return Ok(Report {
                    cancelled: true,
                    ..base.with_reason("cancelled")
                });
            }
            return Ok(base.with_reason("sandbox_probe_failed"));
        }
        let rust = profile == CheckProfile::RustBuild || profile == CheckProfile::RustTest || cargo;
        let diagnose = profile == CheckProfile::Diagnose;
        if !open && (rust || diagnose) && !self.probe(private, false, false, true, false)? {
            return Ok(base.with_reason("sandbox_probe_failed"));
        }
        let mut result = base.clone();
        if loopback && !open {
            let lease = TestPorts::lease()?;
            self.last_test_ports = lease.ports.clone();
            *ports = Some(lease);
        }
        let start = Instant::now();
        for (index, command) in commands.into_iter().enumerate() {
            let remaining = timeout - start.elapsed().as_secs_f64();
            if remaining <= 0.0 {
                return Ok(Report {
                    timed_out: true,
                    ..base.with_reason("timeout")
                });
            }
            let step_private = private.join(format!("step-{index}"));
            mkdir(&step_private)?;
            let compiler = (rust && index == 0) || diagnose;
            let step_text = step_private.to_string_lossy().into_owned();
            let command: Vec<String> = if diagnose { command.into_iter().map(|arg| arg.replace(DIAGNOSE_PRIVATE, &step_text)).collect() } else { command };
            // A program the person double-clicks starts in "/", and the job's own checks must not
            // pass only because they ran from the project folder (2026-10-29 S4, LEARNINGS): the
            // Rust test binary and a window app start in an empty folder of their own. It stays
            // inside the workspace, where the leftover sweep recognises the run's processes.
            let outside = (profile == CheckProfile::RustTest && index == 1) || profile == CheckProfile::LaunchGui;
            let working = outside.then(|| step_private.join("cwd"));
            if let Some(working) = &working {
                mkdir(working)?;
            }
            let test_ports: Vec<i64> = ports.as_ref().map(|p| p.ports.iter().map(|&port| i64::from(port)).collect()).unwrap_or_default();
            let writes = if diagnose { Writes::Private } else { Writes::Workspace };
            let mut policy = self.policy_text(&step_private, &Options { loopback, gui, compiler, children, test_ports, writes, ..Options::default() })?;
            if let Some(cache) = command.iter().position(|arg| arg == "-module-cache-path").and_then(|at| command.get(at + 1)).filter(|_| diagnose) {
                policy.push_str(&format!("\n(allow file-read* file-write* (subpath {}))", policy::quote(cache)));
            }
            for line in registries.map(crate::registry_proxy::policy_lines).unwrap_or_default() {
                policy.push('\n');
                policy.push_str(&line);
            }
            let mut request = Request::new(command, policy, &step_private, remaining);
            request.idle_limit = Some(self.idle_stop_s);
            request.idle_lifted = self.idle_lifted.clone();
            // The open terminal's test runs end at their summary when something keeps them alive.
            request.summary_stop = open.then_some(SUMMARY_QUIET_S);
            request.registries = registries;
            request.cancel = self.stop_events(cancel);
            request.sweep = if children && !open { Sweep::Homes } else { Sweep::No };
            request.test_ports = ports.as_mut();
            request.leased_listen = !open;
            request.cwd = working.clone();
            if open {
                request.open = true;
                request.env_set.push(("PATH".into(), crate::terminal::open_path()));
            }
            let outcome = self.execute(request)?;
            result = Report {
                artifacts: Some(Vec::new()),
                backend: open.then_some("open"),
                ..Report::from_outcome(&outcome)
            };
            if let Some(names) = working.as_deref().and_then(left_behind) {
                if result.ok {
                    result = Report {
                        ok: false,
                        ..result.with_reason("working_directory_writes")
                    };
                }
                result.working_directory_writes = Some(names);
            }
            if !outcome.ok {
                break;
            }
        }
        if self.source_hashes()? != before {
            self.invalidate_artifacts();
            // Where commands may write in the project, so may the tests a check runs (a program
            // that keeps its data file beside itself): the journal shows what changed.
            if !self.terminal.tolerant() {
                return Ok(Report {
                    ok: false,
                    artifacts: Some(Vec::new()),
                    ..result.with_reason("sources_changed")
                });
            }
        }
        if result.ok && profile == CheckProfile::CargoBuild {
            // The program is build/app, as with rustc, so the person runs it the same way.
            if let Some(binary) = self.cargo_binary() {
                let export_budget = self.build_export_budget(&self.sources()?);
                match self.root.bytes(&binary, true, export_budget) {
                    Ok(payload) => {
                        self.root.atomic("build/app", &payload, true, 0o755)?;
                        self.record_artifact("build/app")?;
                    }
                    Err(crate::fsops::FsError::Workspace(WorkspaceError::FileTooLarge)) => {
                        // Cargo succeeded. Its own output stays runnable in the project, even
                        // when the ZIP can only carry the sources. Retire any previous app seals.
                        // Drop the reserved copy too: a later shell invocation of build/app
                        // must never start the old executable. Unlink only this entry, no links
                        // followed and no directory removed.
                        self.root.parent("build/app", false, true, |parent, name| {
                            match rustix::fs::unlinkat(parent, name, rustix::fs::AtFlags::empty()) {
                                Ok(()) | Err(rustix::io::Errno::NOENT) => Ok(()),
                                Err(error) => Err(error.into()),
                            }
                        })?;
                        self.invalidate_artifacts();
                        result.local_executable = Some(binary);
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        }
        if result.ok {
            for relative in produced {
                self.record_artifact(relative)?;
            }
        }
        for relative in self.verified.keys().cloned().collect::<Vec<_>>() {
            self.check_artifact(&relative, false)?;
        }
        Ok(Report {
            artifacts: Some(self.artifacts()?),
            ..result
        })
    }

    /// Copies the project's sources into build/cargo (cargo writes Cargo.lock beside the manifest, and a
    /// project file the run changed would void it), with an empty `[workspace]` so cargo does not look
    /// above the project; refused unless the package is std-only ([`cargo_refusal`]).
    pub fn stage_cargo_package(&mut self) -> Result<()> {
        let rows = self.sources()?;
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        for row in &rows {
            files.push((row.path.clone(), self.source_bytes(&row.path)?));
        }
        let manifest = files.iter().find(|(p, _)| p == "Cargo.toml").map(|(_, b)| String::from_utf8_lossy(b).into_owned());
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        if cargo_refusal(&paths, manifest.as_deref()).is_some() {
            return Err(WorkspaceError::CargoDisabledUntrustedBuildScripts.into());
        }
        // The previous copy goes first (a deleted source must not build); a link is removed, never followed.
        let staged = self.root.path().join(format!("build/{CARGO_DIR}"));
        match staged.symlink_metadata() {
            Ok(info) if info.file_type().is_dir() => std::fs::remove_dir_all(&staged)?,
            Ok(_) => std::fs::remove_file(&staged)?,
            Err(_) => {}
        }
        for (path, payload) in &files {
            let payload = if path == "Cargo.toml" {
                let mut text = String::from_utf8_lossy(payload).into_owned();
                // A package whose source is a root main.rs (no src/, no target named): that file is its binary.
                let root_main = paths.contains(&"main.rs") && !paths.contains(&"src/main.rs") && !text.contains("[[bin]]");
                if root_main {
                    if let Some(name) = cargo_names(&text).into_iter().next() {
                        text.push_str(&format!("\n[[bin]]\nname = {}\npath = \"main.rs\"\n", toml_string(&name)));
                    }
                }
                text.push_str("\n[workspace]\n");
                text.into_bytes()
            } else {
                payload.clone()
            };
            self.root.atomic(&format!("build/{CARGO_DIR}/{path}"), &payload, true, 0o600)?;
        }
        Ok(())
    }

    /// The package's one binary in the cargo target folder (its name, or the single `[[bin]]`).
    fn cargo_binary(&self) -> Option<String> {
        let manifest = self.source_bytes("Cargo.toml").ok()?;
        let manifest = String::from_utf8_lossy(&manifest).into_owned();
        let name = cargo_names(&manifest).into_iter().last()?;
        let relative = if self.open() { format!("target/debug/{name}") } else { format!("build/{CARGO_TARGET}/debug/{name}") };
        self.root.path().join(&relative).is_file().then_some(relative)
    }

    /// `command_argv(argv)`: validate one allowlisted program invocation; arguments are data,
    /// never a shell line.
    pub fn command_argv(&self, argv: &Argv) -> Result<Vec<String>> {
        let Argv::Strings(argv) = argv else {
            return Err(WorkspaceError::InvalidCommand.into());
        };
        if argv.is_empty()
            || argv.len() > MAX_COMMAND_ARGS + 1
            || !argv.iter().all(|a| {
                !a.is_empty() && a.chars().count() <= MAX_COMMAND_ARG_CHARS && !a.contains('\0')
            })
        {
            return Err(WorkspaceError::InvalidCommand.into());
        }
        let (name, args) = (argv[0].as_str(), &argv[1..]);
        let tool = if name == "build/app" {
            // The project's own built program (after rust_build), run like any allowlisted tool.
            let app = self.root.path().join("build").join("app");
            if crate::files::is_symlink(&app) || !app.is_file() {
                return Err(WorkspaceError::MissingBuiltProgram.into());
            }
            self.path_of("build/app")
        } else {
            let Some((_, kind)) = COMMAND_TOOLS.iter().find(|(n, _)| *n == name) else {
                return Err(WorkspaceError::CommandNotAllowed.into());
            };
            match self.tool_path(kind) {
                Some(tool) if *kind == "python" => crate::offline::venv_python(&self.root_text, &tool).unwrap_or(tool),
                Some(tool) => tool,
                None => {
                    return Err(match *kind {
                        "python" => WorkspaceError::MissingPython,
                        "node" => WorkspaceError::MissingNode,
                        "rustc" => WorkspaceError::MissingRustc,
                        "ffmpeg" => WorkspaceError::MissingFfmpeg,
                        _ => WorkspaceError::MissingFfprobe,
                    }
                    .into())
                }
            }
        };
        for arg in args {
            let pieces = pycompat::pyre!(r"[=,:]").split_str(arg, 0);
            if arg.contains("://")
                || arg.starts_with('~')
                || pieces.iter().any(|piece| piece.starts_with('/'))
                || pieces
                    .iter()
                    .any(|piece| piece.split('/').any(|part| part == ".."))
            {
                return Err(WorkspaceError::CommandPathOutsideProject.into());
            }
        }
        let python = COMMAND_TOOLS
            .iter()
            .any(|(n, kind)| *n == name && *kind == "python");
        let mut command = vec![tool];
        if python {
            command.extend(["-I".to_owned(), "-B".to_owned()]);
        }
        command.extend(args.iter().cloned());
        Ok(command)
    }

    /// `async run_command(argv, cancel_event, timeout, cwd, file_limit, stdin)`: run one
    /// allowlisted program in the project sandbox: no network, reads the project, writes only in
    /// build/ (sources change only through the guarded writer). `cwd` is a directory inside the
    /// workspace (the chat sandbox runs in build/); argument paths are relative to it and still
    /// may not leave the workspace. `file_limit` `None` is a non-integer argument.
    pub fn run_command(
        &mut self,
        argv: &Argv,
        cancel: Option<&Event>,
        timeout: f64,
        cwd: &str,
        file_limit: Option<i128>,
        stdin: &Input,
    ) -> Result<Report> {
        // In the protected and open terminals a program with arguments is a command line like any
        // other: the same PATH, the same Python, no refused argument paths.
        if let (true, Argv::Strings(words)) = (self.terminal.tolerant(), argv) {
            if !words.is_empty() && words.iter().all(|w| !w.contains('\0')) {
                let mut line = words.iter().map(|w| crate::terminal::shell_quote(w)).collect::<Vec<_>>().join(" ");
                if !cwd.is_empty() {
                    if parts(cwd, true).is_err() {
                        return Ok(Report::base(true).with_reason("invalid_command_directory"));
                    }
                    line = format!("cd {} && {line}", crate::terminal::shell_quote(cwd));
                }
                return self.run_shell(Some(&line), cancel, timeout, stdin);
            }
        }
        self.run_command_as(
            argv,
            cancel,
            timeout,
            cwd,
            file_limit,
            stdin,
            false,
            &BTreeMap::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    /// `extra`: programs added to the shell's PATH (name -> path) with exec and reads of their
    /// install folders (`recipe::exec_roots`); only the host's recipe runs pass any.
    pub(crate) fn run_command_as(
        &mut self,
        argv: &Argv,
        cancel: Option<&Event>,
        timeout: f64,
        cwd: &str,
        file_limit: Option<i128>,
        stdin: &Input,
        shell: bool,
        extra: &BTreeMap<String, String>,
    ) -> Result<Report> {
        let base = Report::base(true);
        if !valid_timeout(timeout) {
            return Ok(base.with_reason("invalid_timeout"));
        }
        let validated = (|| -> Result<(Vec<String>, u64, Option<Vec<u8>>)> {
            let command = match (shell, argv) {
                (true, Argv::Strings(argv)) => argv.clone(),
                _ => self.command_argv(argv)?,
            };
            if !cwd.is_empty() {
                let pieces = parts(cwd, true)?;
                let full = self.root.path().join(cwd);
                if pieces[0] != "build" || !full.is_dir() || crate::files::is_symlink(&full) {
                    return Err(WorkspaceError::InvalidCommandDirectory.into());
                }
            }
            let limit = match file_limit {
                Some(limit) if 0 < limit && limit <= 1024 * 1024 * 1024 => limit as u64,
                _ => return Err(WorkspaceError::InvalidFileLimit.into()),
            };
            let input = match stdin {
                Input::None => None,
                Input::Bytes(bytes) if bytes.len() <= 1024 * 1024 => Some(bytes.clone()),
                _ => return Err(WorkspaceError::InvalidCommandInput.into()),
            };
            Ok((command, limit, input))
        })();
        let (command, file_limit, stdin) = match validated {
            Ok(values) => values,
            Err(Error::Workspace(error)) => {
                let commands = self.commands()["commands"].clone();
                return Ok(Report {
                    commands: Some(commands),
                    ..base.with_reason(error.code())
                });
            }
            Err(error) => return Err(error),
        };
        let open = shell && self.terminal == crate::terminal::Terminal::Open;
        if !open && !self.sandbox_ready() {
            return Ok(Report {
                prerequisites: Some(self.prerequisites()),
                ..base.with_reason("sandbox_unavailable")
            });
        }
        let Some(slot) = self.begin_command() else {
            return Ok(base.with_reason("workspace_busy"));
        };
        let private_name = uuid4_hex();
        let private = PathBuf::from(self.path_of(&format!(".earendel-tmp/{private_name}")));
        // The shell's PATH: links to the allowed programs, in host-owned .earendel/ (never
        // writable by the sandbox), so a run cannot add a program to it.
        let shell_bin =
            shell.then(|| PathBuf::from(self.path_of(&format!(".earendel/bin-{}", uuid4_hex()))));
        let mut ports: Option<TestPorts> = None;
        let rustc = matches!(argv, Argv::Strings(a) if a.first().is_some_and(|n| COMMAND_TOOLS.iter().any(|(name, kind)| name == n && *kind == "rustc")));
        let result = self.command_steps(
            &command,
            cancel,
            timeout,
            cwd,
            file_limit,
            stdin,
            &private_name,
            &private,
            shell_bin.as_deref(),
            rustc,
            &mut ports,
            extra,
            slot,
        );
        // Only the last open service closes the shared foreground slot.
        // Retire its index and close admission in the same critical section.
        let last = if let Slot::OpenService(index) = slot {
            let mut state = self.shared();
            state.open_services[index] = None;
            let last = state.open_services.iter().all(Option::is_none);
            if last {
                if let Some((_, _, holding)) = state.background.as_mut() {
                    *holding = false;
                }
            }
            last
        } else {
            true
        };
        if last && matches!(slot, Slot::Background | Slot::OpenService(_)) {
            self.stop_beside();
        }
        if let Some(ports) = ports.as_mut() {
            ports.close();
        }
        let _ = std::fs::remove_dir_all(&private);
        if let Some(shell_bin) = &shell_bin {
            let _ = std::fs::remove_dir_all(shell_bin);
        }
        if last {
            self.end_command(slot);
        }
        match result {
            Ok(report) => Ok(report),
            Err(Error::Workspace(error)) => Ok(Report {
                prerequisites: Some(self.prerequisites()),
                ..base.with_reason(error.code())
            }),
            Err(Error::Os(_)) => Ok(Report {
                prerequisites: Some(self.prerequisites()),
                ..base.with_reason("workspace_io_error")
            }),
            Err(error) => Err(error),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn command_steps(
        &mut self,
        command: &[String],
        cancel: Option<&Event>,
        timeout: f64,
        cwd: &str,
        file_limit: u64,
        stdin: Option<Vec<u8>>,
        private_name: &str,
        private: &Path,
        shell_bin: Option<&Path>,
        rustc: bool,
        ports: &mut Option<TestPorts>,
        extra: &BTreeMap<String, String>,
        slot: Slot,
    ) -> Result<Report> {
        let base = Report::base(true);
        self.root.mkdir(&format!(".earendel-tmp/{private_name}"))?;
        let before = self.source_hashes()?;
        let terminal = if shell_bin.is_some() { self.terminal } else { crate::terminal::Terminal::Strict };
        let open = terminal == crate::terminal::Terminal::Open;
        if !open && !self.probe(private, false, false, false, true)? {
            return Ok(base.with_reason("sandbox_probe_failed"));
        }
        let step = private.join("command");
        mkdir(&step)?;
        // Ports are leased only behind the fence; the open terminal's programs listen where they like.
        let mut test_ports: Vec<i64> = Vec::new();
        if !open {
            let lease = TestPorts::lease()?;
            self.last_test_ports = lease.ports.clone();
            test_ports = lease.ports.iter().map(|&p| i64::from(p)).collect();
            *ports = Some(lease);
        }
        let mut env_set: Vec<(String, String)> = Vec::new();
        let mut cargo_config = None;
        // pip, npm and cargo download from the official registries through the host's proxy in the
        // protected terminal while the Mac is online; else the offline mirror (strict: always).
        let registries = (terminal == crate::terminal::Terminal::Protected && shell_bin.is_some()).then(|| self.registries.resolve()).flatten();
        let (sweep, policy) = match shell_bin {
            // The open terminal: the person's own PATH and environment, nothing of the host's built.
            Some(_) if open => {
                // The person's own PATH, nothing of the host's in front of it (founder decision
                // 2026-11-29): `node`, `python3`, `cargo` are what their Terminal finds.
                env_set.push(("PATH".into(), crate::terminal::open_path()));
                (Sweep::No, String::new())
            }
            Some(shell_bin) if terminal.tolerant() => {
                let fence = self.protected_fence(shell_bin, &step, extra, &test_ports, registries)?;
                env_set.extend(fence.env_set);
                cargo_config = fence.cargo_config;
                (Sweep::Programs(fence.programs), fence.policy)
            }
            Some(shell_bin) => {
                let mut programs = self.shell_programs();
                programs.extend(
                    extra
                        .iter()
                        .map(|(name, path)| (name.clone(), path.clone())),
                );
                {
                    use std::os::unix::fs::DirBuilderExt;
                    std::fs::DirBuilder::new().mode(0o700).create(shell_bin)?;
                }
                for (name, path) in &programs {
                    std::os::unix::fs::symlink(path, shell_bin.join(name))?;
                }
                let mut real: BTreeSet<String> =
                    programs.values().map(|path| py_realpath(path)).collect();
                // shasum is a Perl script: its interpreter may run, though `perl` is not on the PATH
                // (command_risk treats perl as code that overwrites files).
                if programs.get("shasum").is_some_and(|path| path == SHASUM) {
                    real.insert(SHASUM_INTERPRETER.to_owned());
                }
                let host = self.sandbox().host;
                let listed: Vec<&String> = real.iter().collect();
                let mut policy = policy::shell_policy(
                    &host,
                    &crate::policy::PyPath::new(&step.to_string_lossy()).as_string(),
                    &listed,
                    &test_ports,
                )?;
                for root in crate::recipe::exec_roots(extra.values()) {
                    policy.push_str(&format!(
                        "\n(allow process-exec (subpath {0}))\n(allow file-read* (subpath {0}))",
                        policy::quote(&root)
                    ));
                }
                (Sweep::Programs(real), policy)
            }
            None => {
                let options = Options {
                    children: true,
                    writes: Writes::Build,
                    compiler: rustc,
                    test_ports,
                    ..Options::default()
                };
                (Sweep::Homes, self.policy_text(&step, &options)?)
            }
        };
        let mut policy = policy;
        let mut beside_stop = None;
        {
            let mut state = self.shared();
            let marker = policy::policy_marker(&policy);
            match slot {
                Slot::Alone | Slot::OpenService(_) => {}
                Slot::Background => {
                    state.background = Some((if open { Vec::new() } else { self.last_test_ports.clone() }, marker, true));
                }
                Slot::Beside => {
                    // Connect only, to the background command's ports: its server holds them.
                    for port in state.background.as_ref().map(|(p, _, _)| p.clone()).unwrap_or_default() {
                        policy.push_str(&format!("\n(allow network-outbound (remote tcp {}))", policy::quote(&format!("localhost:{port}"))));
                    }
                    state.beside = Some(policy::policy_marker(&policy));
                    beside_stop = state.beside_stop.clone();
                }
            }
        }
        let mut request = Request::new(command.to_vec(), policy, &step, timeout);
        // The other run's processes (the background server, or the command beside it) are not
        // this run's leftovers.
        let shared = self.shared.clone();
        request.spare = Some(Box::new(move || {
            let state = shared.lock().unwrap_or_else(|e| e.into_inner());
            let beside = state.beside.clone().flatten();
            state.background.as_ref().and_then(|(_, m, _)| m.clone()).into_iter().chain(beside).collect()
        }));
        request.cancel = self.stop_events(cancel);
        let own_stops = request.cancel.clone();
        request.cancel.extend(beside_stop.clone());
        request.sweep = sweep;
        request.cwd = (!cwd.is_empty()).then(|| self.root.path().join(cwd));
        // A normal terminal writes files of any size, as on the Mac (audit 2026-11-29: a download, a
        // model's weights or a database stopped at 64 MB); the project folder bounds what it uses.
        request.file_limit = if terminal.tolerant() { libc::RLIM_INFINITY } else { file_limit };
        request.stdin = stdin;
        request.test_ports = ports.as_mut();
        request.leased_listen = true;
        request.path = shell_bin.map(|p| p.to_string_lossy().into_owned());
        request.live = self.live.clone();
        request.env_set = env_set;
        request.cargo_config = cargo_config;
        request.registries = registries;
        request.open = open;
        request.leased_listen = !open;
        request.idle_limit = Some(self.idle_stop_s);
        request.idle_lifted = self.idle_lifted.clone();
        request.summary_stop = open.then_some(SUMMARY_QUIET_S);
        let outcome = self.execute(request)?;
        let mut result = Report {
            artifacts: Some(Vec::new()),
            backend: terminal.tolerant().then(|| terminal.backend()),
            ..Report::from_outcome(&outcome)
        };
        // Stopped because the background run ended (stop_beside), not by its caller: a failed
        // command with its reason, never a cancel, which ends the whole job (live 2026-11-03).
        if result.cancelled && beside_stop.as_ref().is_some_and(Event::is_set) && !own_stops.iter().any(Event::is_set) {
            result = Report { ok: false, cancelled: false, ..result.with_reason("background_ended") };
        }
        self.repair_modes();
        let changed = self.changed_since(&before)?;
        if terminal.tolerant() {
            // A command may change the project here: the journal compares the files before and
            // after it. What was built from the old sources is no longer current.
            if changed {
                self.invalidate_artifacts();
            }
            return Ok(Report { artifacts: Some(self.artifacts()?), ..result });
        }
        if changed {
            self.invalidate_artifacts();
            return Ok(Report {
                ok: false,
                artifacts: Some(Vec::new()),
                ..result.with_reason("sources_changed")
            });
        }
        Ok(Report {
            artifacts: Some(self.artifacts()?),
            ..result
        })
    }

    /// What a command at the protected level runs with ([`crate::terminal`]): links to the host's
    /// programs in `shell_bin` (made here), its PATH and git settings, cargo's settings when offline,
    /// and its policy for a run whose private folder is `step`.
    pub(crate) fn protected_fence(
        &self,
        shell_bin: &Path,
        step: &Path,
        extra: &BTreeMap<String, String>,
        test_ports: &[i64],
        registries: Option<u16>,
    ) -> Result<ProtectedFence> {
        // The host's own programs first, as links in host-owned .earendel/ (a run cannot add
        // one), with pip and pytest bound to the same Python; then the Mac's own folders.
        let mut programs = self.terminal_programs();
        programs.extend(extra.iter().map(|(name, path)| (name.clone(), path.clone())));
        {
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().mode(0o700).create(shell_bin)?;
        }
        for (name, path) in &programs {
            std::os::unix::fs::symlink(path, shell_bin.join(name))?;
        }
        for (name, body) in crate::terminal::python_shims() {
            use std::os::unix::fs::PermissionsExt as _;
            let shim = shell_bin.join(name);
            std::fs::write(&shim, body)?;
            std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o700))?;
        }
        let real: BTreeSet<String> = programs.values().map(|path| py_realpath(path)).collect();
        // A toolchain's other programs (rustdoc, rustfmt, clippy) stand beside cargo.
        let beside: Vec<String> = ["cargo", "rustc"]
            .iter()
            .filter_map(|name| programs.get(*name))
            .filter_map(|path| Path::new(&py_realpath(path)).parent().map(|dir| dir.to_string_lossy().into_owned()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        // The compiler and git by their real folders: the /usr/bin shims ask xcodebuild where
        // they are, which the sandbox cannot answer (`cc` and `git` stopped with exit 72).
        let mut beside = beside;
        if let Some(clang) = self.tool_path("clang") {
            beside.extend(Path::new(&clang).parent().map(|dir| dir.to_string_lossy().into_owned()));
            if let Some((developer, _)) = clang.split_once("/Toolchains/") {
                beside.push(format!("{developer}/usr/bin"));
            }
        }
        let shims = shell_bin.to_string_lossy().into_owned();
        let rest = beside.iter().cloned().chain([crate::terminal::SYSTEM_PATH.to_owned()]).collect::<Vec<_>>().join(":");
        let mut env_set = vec![("PATH".into(), crate::terminal::path(&self.root_text, Some(&shims), &rest))];
        // git's --global settings and identity last from one command to the next.
        env_set.extend(crate::terminal::git_config(&self.root).map(|config| ("GIT_CONFIG_GLOBAL".to_owned(), config)));
        let rustc = self.tool_path("rustc");
        let linker = self.tool_path("clang").filter(|_| self.sdk.as_deref().is_some_and(|s| !s.is_empty()));
        // Online, cargo's settings come from the environment (exec.rs, with the project's own
        // CARGO_HOME): no file of the host's in a folder commands may write.
        let cargo_config = registries.is_none().then(|| {
            let vendor = crate::toolchains::offline_packages()
                .filter(|p| crate::toolchains::has_ecosystem(p, "cargo"))
                .map(|p| p.join("cargo/vendor").to_string_lossy().into_owned());
            crate::terminal::cargo_config(vendor.as_deref(), rustc.as_deref(), linker.as_deref())
        });
        let host = self.sandbox().host;
        let listed: Vec<&String> = real.iter().collect();
        let roots = crate::recipe::exec_roots(programs.values());
        let policy = crate::terminal::protected_policy(
            &host,
            &crate::policy::PyPath::new(&step.to_string_lossy()).as_string(),
            &listed,
            &roots,
            test_ports,
            registries,
        )?;
        Ok(ProtectedFence { programs: real, policy, env_set, cargo_config })
    }

    /// `async run_shell(script, cancel_event, timeout, stdin)`: one command line through sh
    /// (SHELL_COMMAND) in run_command's sandbox: pipes, redirects, here-documents, VAR=value and
    /// && work. Programs come only from shell_programs() (a private PATH; exec is allowed by
    /// path), it reads the project and writes only in build/, and has no network. `script`
    /// `None` is a non-`str` argument.
    pub fn run_shell(
        &mut self,
        script: Option<&str>,
        cancel: Option<&Event>,
        timeout: f64,
        stdin: &Input,
    ) -> Result<Report> {
        let Some(script) = script.filter(|s| !s.is_empty() && !s.contains('\0')) else {
            return Ok(Report::base(true).with_reason("invalid_command"));
        };
        if script.chars().count() > MAX_SHELL_CHARS {
            return Ok(Report::base(true).with_reason("command_too_long"));
        }
        // npm --offline needs a writable cache: the curated one is cloned into build/ first. A
        // failed clone shows as npm's own ENOTCACHED.
        if crate::offline::mentions_npm(script) {
            if let Some(packages) = crate::toolchains::offline_packages() {
                let _ = crate::offline::ensure_npm_cache(&packages, &self.root_text);
            }
        }
        // Not on a background twin: its setup run would take the background slot and publish its own
        // leased ports as the command's (audit 2026-11-29). The owner prepares it first
        // ([`Workspace::prepare_background`]).
        // At the open level `python3` is the person's own, as in their Terminal: no venv of the host's.
        if self.terminal == crate::terminal::Terminal::Protected && self.live.is_none() {
            self.ensure_python(script, cancel);
        }
        let mut argv: Vec<String> = SHELL_COMMAND.iter().map(|s| (*s).to_owned()).collect();
        // A private TMPDIR under a volume such as "External SSD" can turn
        // one unquoted cleanup operand into several unrelated paths. On
        // these lines use zsh's native single-word parameter expansion.
        // Do not change the submitted script, globs or ordinary sh commands.
        if self.root_text.contains([' ', '\t', '\n'])
            && pycompat::pyre!(r"\$\{?(?:TMPDIR|TMP|TEMP)\b").is_search(script)
        {
            argv.splice(argv.len() - 1..argv.len() - 1, ["+o".to_owned(), "shwordsplit".to_owned()]);
        }
        argv.push(script.to_owned());
        let result = self.run_command_as(
            &Argv::Strings(argv),
            cancel,
            timeout,
            "",
            Some(MAX_ARCHIVE_BYTES as i128),
            stdin,
            true,
            &BTreeMap::new(),
        )?;
        if crate::toolchains::offline_packages().is_some() {
            crate::offline::repair_venvs(&self.root_text, &self.tools.python);
        }
        // The shell's own report of a program it could not find (127) or was not allowed to start (126).
        let refused = !pycompat::pyre!(
            r"^zsh:\d+: (?:command not found|operation not permitted): (.+)$",
            pycompat::re::M
        )
        .finditer(&result.stderr)
        .is_empty();
        // In the protected and open terminals a missing program is what the shell says, as on any Mac.
        if refused && matches!(result.exit_code, Some(126) | Some(127)) && !self.terminal.tolerant() {
            let names: Vec<Value> = self
                .shell_programs()
                .into_keys()
                .map(Value::String)
                .collect();
            return Ok(Report {
                commands: Some(Value::Array(names)),
                ..result.with_reason("command_not_allowed")
            });
        }
        Ok(result)
    }

    /// The project's one Python (`build/venv`), made before the first command that uses Python in a
    /// protected terminal (at the open level `python3` is the person's own), so `python3`, `pip` and `pytest` are the same interpreter from
    /// the start (pytest comes from the offline mirror when it is there). The venv is made with the
    /// host's interpreter by its real path, so it never records a run's private PATH folder. A
    /// failure is left for the command itself to show.
    pub(crate) fn ensure_python(&mut self, script: &str, cancel: Option<&Event>) {
        let python = self.tools.python.clone();
        let venv = self.path_of(&format!("{}/bin/python", crate::offline::VENV));
        // A venv the host began and did not finish (a stop, a crash) is made again: its python may be
        // there without pip or pytest (audit 2026-11-29: it was never rebuilt). The mark is in the
        // host's own folder, which no command writes; a venv the model made has none.
        let making = self.path_of(VENV_MAKING);
        if Path::new(&making).exists() && !crate::files::is_symlink(Path::new(&self.path_of(crate::offline::VENV))) {
            let _ = std::fs::remove_dir_all(self.path_of(crate::offline::VENV));
            let _ = std::fs::remove_file(&making);
        }
        if python.is_empty() || Path::new(&venv).exists() || crate::files::is_symlink(Path::new(&self.path_of(crate::offline::VENV))) {
            return;
        }
        let uses = crate::terminal::mentions_python(script) || self.sources().is_ok_and(|rows| rows.iter().any(|row| row.path.ends_with(".py")));
        if !uses {
            return;
        }
        let quote = crate::terminal::shell_quote;
        let mut line = format!("{} -m venv {}", quote(&py_realpath(&python)), crate::offline::VENV);
        if let Some(wheels) = crate::toolchains::offline_packages().and_then(|p| crate::offline::wheelhouse(&p, &python)) {
            let listed = crate::toolchains::offline_packages().is_some_and(|p| crate::offline::find(&p, &python, "pytest", "pip").is_ok());
            if listed {
                line.push_str(&format!(
                    " && {}/bin/python -m pip install --quiet --no-index --find-links {} pytest",
                    crate::offline::VENV,
                    quote(&wheels.to_string_lossy())
                ));
            }
        }
        let mut argv: Vec<String> = SHELL_COMMAND.iter().map(|s| (*s).to_owned()).collect();
        argv.push(line);
        let _ = self.root.atomic(VENV_MAKING, b"making build/venv\n", true, 0o600);
        // No wall clock (founder decision 2026-11-29; it had 180 s): the idle stop ends a hang.
        let made = self.run_command_as(&Argv::Strings(argv), cancel, f64::INFINITY, "", Some(MAX_ARCHIVE_BYTES as i128), &Input::None, true, &BTreeMap::new());
        if made.is_ok_and(|report| report.ok) {
            let _ = std::fs::remove_file(&making);
        }
    }

    /// Whether the sources differ from `before`, leaving out the files the host itself changed while
    /// a background command ran ([`Workspace::note_host_write`]): those are not the command's.
    fn changed_since(&self, before: &[(String, String)]) -> Result<bool> {
        let after = self.source_hashes()?;
        let written = self.shared().host_written.clone().unwrap_or_default();
        if written.is_empty() {
            return Ok(after != before);
        }
        let mine = |rows: &[(String, String)]| rows.iter().filter(|(path, _)| !written.contains(path)).cloned().collect::<Vec<_>>();
        Ok(mine(&after) != mine(before))
    }

    /// What `run_shell` prepares before a command line, done on this workspace before a background
    /// twin ([`Workspace::command_runner`]) runs `script`: the project's venv, made by a run of its
    /// own, so the twin's only run is the model's command and the ports it publishes are its own.
    pub fn prepare_background(&mut self, script: &str, cancel: Option<&Event>) {
        if self.terminal == crate::terminal::Terminal::Protected {
            self.ensure_python(script, cancel);
        }
    }

    /// One command line in the open terminal whatever this workspace's level (the person said yes
    /// to this one command in «Ask»); the level is put back afterwards.
    pub fn run_shell_open(&mut self, script: Option<&str>, cancel: Option<&Event>, timeout: f64, stdin: &Input) -> Result<Report> {
        let level = self.terminal;
        self.terminal = crate::terminal::Terminal::Open;
        let result = self.run_shell(script, cancel, timeout, stdin);
        self.terminal = level;
        result
    }

    /// `install_package(name, ecosystem)` with the offline mirror: a listed Python package goes into
    /// the job's venv (`build/venv`, made first), a listed npm package into `build/node_modules`, both
    /// through run_shell (same sandbox, no network); a crate needs no install, the answer is the
    /// Cargo.toml line. A name not listed: `not_available_offline` with the closest listed names.
    pub fn install_offline(&mut self, name: &str, ecosystem: &str, cancel: Option<&Event>, timeout: f64) -> Result<Value> {
        // npm runs on Node: without it the answer says so (first-install review, 2026-11-26: it was
        // «zsh: command not found: npm»).
        let no_node = |package: &str| {
            json!({"ok": false, "reason": "missing_node", "package": pycompat::text::head(package, 100),
                   "detail": "Node.js is not installed on this Mac, so npm packages cannot be installed in this job. Write the program in Python, whose libraries are here, or say in one sentence in finish that a Node.js request will offer to download Node.js."})
        };
        let asked = crate::offline::requested(ecosystem);
        if asked == Some("npm") && self.tool_path("node").is_none() {
            return Ok(no_node(name));
        }
        // A job's terminal (protected or open) while the Mac is online: from the official registries
        // (founder, 2026-11-29), where the commands themselves would fetch it too.
        if self.terminal.tolerant() && self.registries.resolve().is_some() {
            return self.install_from_registry(name, asked, cancel, timeout);
        }
        // Each ecosystem of the mirror is there or not on its own (the first start downloads Python
        // first): one not there yet says how far its download is.
        let packages = crate::toolchains::offline_packages();
        let in_place = |eco: &str| packages.as_deref().is_some_and(|p| crate::offline::in_place(p, &self.tools.python, eco));
        let waiting = |eco: &str, package: &str| crate::offline::not_in_place(packages.as_deref().unwrap_or(&crate::toolchains::mirror_dir()), eco, package);
        if let Some(eco) = asked.filter(|eco| !in_place(eco)) {
            return Ok(waiting(eco, name));
        }
        let Some(packages) = packages.clone() else {
            return Ok(waiting("pip", name));
        };
        let (ecosystem, found, version) = match crate::offline::find(&packages, &self.tools.python, name, ecosystem) {
            Ok(found) => found,
            Err(answer) => return Ok(answer),
        };
        if ecosystem == "npm" && self.tool_path("node").is_none() {
            return Ok(no_node(&found));
        }
        if !in_place(&ecosystem) {
            return Ok(waiting(&ecosystem, &found));
        }
        let quoted = |s: &str| format!("'{}'", s.replace('\'', ""));
        let (line, use_hint) = match ecosystem.as_str() {
            "pip" => {
                let make = if Path::new(&self.path_of(&format!("{}/bin/python", crate::offline::VENV))).exists() {
                    String::new()
                } else {
                    format!("python3 -m venv {} && ", crate::offline::VENV)
                };
                (format!("{make}{}/bin/python -m pip install --quiet {}", crate::offline::VENV, quoted(&found)),
                 format!("{v}/bin/python main.py (run_command and run_check use {v} when it exists; list it in requirements.txt)", v = crate::offline::VENV))
            }
            "npm" => (format!("npm install --prefix {} --no-audit --no-fund {}", crate::offline::NODE_PREFIX, quoted(&format!("{found}@{version}"))),
                      format!("require('{found}') works from the project (NODE_PATH={}/node_modules); its programs are in build/node_modules/.bin", crate::offline::NODE_PREFIX)),
            _ => {
                return Ok(json!({"ok": true, "ecosystem": "cargo", "package": found, "version": version,
                    "line": format!("{found} = \"{version}\""),
                    "detail": "Crates need no install: add this line to Cargo.toml [dependencies]; cargo_build takes it from the offline mirror."}));
            }
        };
        let result = self.run_shell(Some(&line), cancel, timeout, &Input::None)?;
        let tail = |text: &str| pycompat::text::tail(text, 1500).to_owned();
        Ok(json!({"ok": result.ok, "ecosystem": ecosystem, "package": found, "version": version,
            "command": line, "exit_code": result.exit_code, "reason": result.reason,
            "stdout": tail(&result.stdout), "stderr": tail(&result.stderr), "use": use_hint}))
    }

    /// `install_package` from the official registries (a job's terminal, online): pip into
    /// the project's venv, npm into build/node_modules, a crate as the line for Cargo.toml. The
    /// ecosystem is the one asked for, else the mirror's row for that name, else the answer asks.
    fn install_from_registry(&mut self, name: &str, asked: Option<&'static str>, cancel: Option<&Event>, timeout: f64) -> Result<Value> {
        let name = name.trim();
        let package = pycompat::text::head(name, 100);
        // One requirement, never an option or a second word for the shell or the installer.
        let valid = !name.is_empty() && name.len() <= 200 && !name.starts_with('-')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-@/=<>!~[],+*^".contains(c));
        if !valid {
            return Ok(json!({"ok": false, "reason": "invalid_package_name", "package": package,
                "detail": "Give one package name, optionally with a version (pandas==3.1, express@5): no spaces, options or other words."}));
        }
        let bare = crate::offline::bare_name(name);
        // A name the local copy holds for another Python (none, or other wheels, for this one) is a pip
        // package all the same: it comes
        // from PyPI for this job's Python (item 8 of 2026-11-29: it answered «ecosystem_needed»).
        let ecosystem = asked.map(str::to_owned).or_else(|| {
            let packages = crate::toolchains::offline_packages()?;
            match crate::offline::find(&packages, &self.tools.python, name, "") {
                Ok((eco, _, _)) => Some(eco),
                Err(_) if !crate::offline::python_tags_listing(&packages, &crate::offline::bare_name(name)).is_empty() => Some("pip".to_owned()),
                Err(_) => None,
            }
        });
        let Some(ecosystem) = ecosystem else {
            return Ok(json!({"ok": false, "reason": "ecosystem_needed", "package": package,
                "detail": format!("Say which registry {bare} comes from: ecosystem pip, npm or cargo, then ask again.")}));
        };
        if ecosystem == "npm" && self.tool_path("node").is_none() {
            return Ok(json!({"ok": false, "reason": "missing_node", "package": package,
                "detail": "Node.js is not installed on this Mac, so npm packages cannot be installed in this job. Write the program in Python, or say in one sentence in finish that a Node.js request will offer to download Node.js."}));
        }
        let (line, use_hint) = match ecosystem.as_str() {
            "pip" => {
                let make = if Path::new(&self.path_of(&format!("{}/bin/python", crate::offline::VENV))).exists() {
                    String::new()
                } else {
                    format!("python3 -m venv {} && ", crate::offline::VENV)
                };
                (format!("{make}{}/bin/python -m pip install --quiet '{name}'", crate::offline::VENV),
                 format!("{v}/bin/python main.py (run_command and run_check use {v} when it exists; list it in requirements.txt)", v = crate::offline::VENV))
            }
            "npm" => (format!("npm install --prefix {} --no-audit --no-fund '{name}'", crate::offline::NODE_PREFIX),
                      format!("require('{bare}') works from the project (NODE_PATH={}/node_modules); list it in package.json", crate::offline::NODE_PREFIX)),
            _ => {
                return Ok(json!({"ok": true, "ecosystem": "cargo", "package": bare, "source": "registry",
                    "line": format!("{bare} = \"*\""),
                    "detail": format!("Crates need no install: add this line under [dependencies] in Cargo.toml (or a version in place of *); cargo and the cargo checks download it from crates.io.")}));
            }
        };
        let result = self.run_shell(Some(&line), cancel, timeout, &Input::None)?;
        let tail = |text: &str| pycompat::text::tail(text, 1500).to_owned();
        let mut answer = json!({"ok": result.ok, "ecosystem": ecosystem, "package": bare, "source": "registry",
            "command": line, "exit_code": result.exit_code, "reason": result.reason,
            "stdout": tail(&result.stdout), "stderr": tail(&result.stderr), "use": use_hint});
        if !result.ok {
            answer["detail"] = json!(format!("{bare} did not install from the {ecosystem} registry: read stderr (a wrong name or version is the registry's «no matching distribution» or «404»). Fix the name, choose another library, or do without it and say so in the delivery."));
        }
        Ok(answer)
    }

    /// `async admission()`: prove deny-read/write/external policies before admitting model
    /// execution.
    pub fn admission(&mut self) -> Result<Value> {
        if !self.sandbox_ready() {
            return Ok(
                json!({"ok": false, "reason": "sandbox_unavailable", "prerequisites": self.prerequisites().to_json()}),
            );
        }
        if self.begin(true).is_none() {
            return Ok(json!({"ok": false, "reason": "workspace_busy"}));
        }
        let name = uuid4_hex();
        let private = PathBuf::from(self.path_of(&format!(".earendel-tmp/{name}")));
        let result = (|| -> Result<bool> {
            self.root.mkdir(&format!(".earendel-tmp/{name}"))?;
            self.sources()?;
            for (index, (loopback, gui, compiler)) in [
                (false, false, false),
                (true, false, false),
                (false, true, false),
                (false, false, true),
            ]
            .into_iter()
            .enumerate()
            {
                let probe_private = private.join(index.to_string());
                mkdir(&probe_private)?;
                if !self.probe(&probe_private, loopback, gui, compiler, false)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })();
        let _ = std::fs::remove_dir_all(&private);
        self.end();
        let prerequisites = self.prerequisites().to_json();
        match result {
            Ok(true) => Ok(json!({"ok": true, "prerequisites": prerequisites,
                "probes": ["outside_read_denied", "outside_write_denied", "external_network_denied", "runtime_fork_denied"],
                "gui_verified": false})),
            Ok(false) | Err(Error::Workspace(_)) | Err(Error::Os(_)) => Ok(
                json!({"ok": false, "reason": "sandbox_probe_failed", "prerequisites": prerequisites}),
            ),
            Err(error) => Err(error),
        }
    }
}

/// The entries a run left in its own working directory (sorted, at most 10, folders with a
/// trailing "/"), or None when it left nothing.
pub(crate) fn left_behind(working: &Path) -> Option<Vec<String>> {
    let mut names: Vec<String> = std::fs::read_dir(working)
        .ok()?
        .filter_map(|entry| entry.ok())
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                format!("{name}/")
            } else {
                name
            }
        })
        .collect();
    names.sort();
    names.truncate(10);
    (!names.is_empty()).then_some(names)
}

/// Which run a `run_command_as` is ([`Workspace::begin_command`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slot {
    Alone,
    Background,
    OpenService(usize),
    Beside,
}

/// Where cargo runs: the copy of the package, and its target folder (both under build/).
/// How long a test run at the open level may sit silent and idle after its final summary before the
/// host ends it ([`crate::exec::Request::summary_stop`]).
pub const SUMMARY_QUIET_S: f64 = 10.0;

pub const CARGO_DIR: &str = "cargo";
pub const CARGO_TARGET: &str = "cargo-target";

/// A TOML basic string.
fn toml_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Why cargo may not build this package here, or None. Dependencies and dev-dependencies are plain
/// registry requirements only (a version, or a table of version, features, default-features,
/// optional, package), resolved from the curated offline mirror, whose crates alone may run build
/// scripts or proc macros. Refused: path, git or registry sources, build-dependencies, the package's
/// own build.rs, `build =`, `links`, proc-macro, a `.cargo` config, a workspace, patch or replace.
pub fn cargo_refusal(paths: &[&str], manifest: Option<&str>) -> Option<&'static str> {
    let Some(manifest) = manifest else { return Some("no_cargo_toml") };
    if paths.iter().any(|p| *p == "build.rs" || p.starts_with(".cargo/") || *p == ".cargo") {
        return Some(if paths.contains(&"build.rs") { "build_script" } else { "cargo_config" });
    }
    let mut section = String::new();
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            section = line.trim_matches(|c| c == '[' || c == ']').trim().to_lowercase();
            if section.starts_with("workspace") || section.starts_with("patch") || section.starts_with("replace") {
                return Some("workspace_or_patch");
            }
            // `[dependencies.serde]` is a dependency even before its keys.
            if section.contains("dependencies.") {
                return Some("dependencies");
            }
            continue;
        }
        let key = line.split('=').next().unwrap_or("").trim().trim_matches('"').to_lowercase();
        let value = line.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
        let plain = |section: &str| matches!(section, "dependencies" | "dev-dependencies");
        if section.ends_with("build-dependencies") || key.contains("build-dependencies") {
            return Some("dependencies");
        }
        if section.ends_with("dependencies") || key.ends_with("dependencies") || key.contains("dependencies.") {
            // `name = "1.2"` or `name = { version = "…", features = […] }` under [dependencies].
            let table_ok = |v: &str| {
                let inner = v.trim_start_matches('{').trim_end_matches('}');
                inner.split(',').filter(|p| p.contains('=')).all(|p| {
                    matches!(p.split('=').next().unwrap_or("").trim(), "version" | "features" | "default-features" | "default_features" | "optional" | "package")
                }) && !inner.is_empty()
            };
            let registry = plain(&section) && (value.starts_with('"') || (value.starts_with('{') && value.ends_with('}') && table_ok(value)));
            if !registry {
                return Some("dependencies");
            }
            continue;
        }
        if (section == "package" && (key == "build" || key == "links" || key == "workspace")) || key == "proc-macro" || key == "proc_macro" || key == "cargo-features" {
            return Some("build_script");
        }
    }
    None
}

/// The binary names a manifest declares: the package name, then any `[[bin]]` names.
pub fn cargo_names(manifest: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut section = String::new();
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            section = line.trim_matches(|c| c == '[' || c == ']').trim().to_string();
            continue;
        }
        if let Some(value) = line.strip_prefix("name").map(str::trim).and_then(|r| r.strip_prefix('=')) {
            let value = value.trim().trim_matches('"').to_string();
            if section == "package" && names.is_empty() {
                names.push(value);
            } else if section == "bin" {
                names = vec![value];
            }
        }
    }
    names
}
