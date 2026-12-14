//! The process: `earendel-host` serves the task module on 47321; `earendel-host check` runs its
//! self-check. [`tool`] holds the commands the app runs instead of the shipped Python scripts
//! (removed 2026-10-30): `revision`, `resident`, `diagnostics export`.
//!
//! The host reads its plug-in sources from the scripts folder: `EARENDEL_SCRIPTS_DIR`, else the
//! executable's folder when it holds `write_file_tool.py`, else `../Resources` next to it (the app
//! bundle).
//!
//! Two variables exist for differential runs only, never set by the app:
//! `EARENDEL_TEST_TASK_LOOP_PORT` (listen elsewhere than 47321) and
//! `EARENDEL_TEST_DIAGNOSTICS_OLLAMA` (where `diagnostics.sample` reads Ollama, instead of the
//! engine's address, earendel-address).

use super::adapters::{NativeCommands, NativeSessions};
use super::pins::NativePins;
use super::services::{IdleVerification, NativeHeavy, NativeResident, NativeRouteModel, NativeSampler, NoRuntime, Services, Verification};
use super::state::{lock, Diagnostics, Host, TcpExchanger};
use super::{module_revision, LISTEN};

/// The port this host listens on: 47321, or `EARENDEL_TEST_TASK_LOOP_PORT` for an isolated host
/// (the chat's allowed origins follow it, chat protocol §2).
pub fn listen_port() -> u16 {
    std::env::var("EARENDEL_TEST_TASK_LOOP_PORT").ok().and_then(|p| p.parse::<u16>().ok()).unwrap_or(LISTEN.1)
}
use crate::resident_model::io::{self, HttpRequest, PyResult};
use crate::runtime_diagnostics as rd;
use earendel_data::pyjson::Val;
use std::path::PathBuf;
use std::sync::Arc;

/// `diagnostics` I/O with the test redirection of the engine's address.
pub struct HostSeams;

impl rd::Seams for HostSeams {
    fn urlopen(&self, request: &HttpRequest) -> PyResult<Vec<u8>> {
        let engine = earendel_address::url();
        if let Some(rest) = request.url.strip_prefix(engine.as_str()) {
            if let Ok(base) = std::env::var("EARENDEL_TEST_DIAGNOSTICS_OLLAMA") {
                let mut moved = request.clone();
                moved.url = format!("{}{rest}", base.trim_end_matches('/'));
                return io::native_urlopen(&moved);
            }
            if io::refuse_live_ollama(earendel_address::port()) {
                return Err(io::PyExc::new("URLError", format!("test isolation: {engine} is the live engine")));
            }
        }
        io::native_urlopen(request)
    }
}

/// The folder of the files the host reads beside itself (`REVISION_SOURCES`): the app's Resources.
pub fn scripts_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("EARENDEL_SCRIPTS_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let exe = std::env::current_exe().ok().and_then(|p| p.canonicalize().ok()).unwrap_or_default();
    let here = exe.parent().map(PathBuf::from).unwrap_or_default();
    if here.join("write_file_tool.py").is_file() {
        return here;
    }
    let resources = here.join("../Resources");
    if resources.join("write_file_tool.py").is_file() {
        return resources;
    }
    here
}

/// What this crate cannot provide itself (verification belongs to `earendel-verify`, which
/// depends on this crate; the developer runtime is being ported).
pub struct Extras {
    pub verification: Box<dyn Verification>,
    pub runtime: Box<dyn super::services::DeveloperRuntime>,
}

impl Extras {
    /// The production extras: the Rust developer runtime on the native env.
    pub fn native(scripts: &std::path::Path) -> Extras {
        Extras { verification: Box::new(IdleVerification), runtime: Box::new(super::runtime_env::NativeRuntime::new(native_sessions(scripts))) }
    }
    /// Without the developer runtime (project requests are refused before any effect).
    pub fn without_runtime() -> Extras {
        Extras { verification: Box::new(IdleVerification), runtime: Box::new(NoRuntime) }
    }
}

fn native_sessions(scripts: &std::path::Path) -> NativeSessions {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
    NativeSessions { python: super::state::host_python(), support_dir: scripts.join("developer-support"), runner: exe_dir.join("earendel-migrate") }
}

/// The host's project controller and its preview resources: the very ones the task module's
/// `/earendel/projects` routes use (one per process, made by whichever asks first, from the same
/// settings), for the chat's review, undo and redo of a job (contract §4.6).
pub fn native_controller() -> (&'static crate::developer_sessions::ProjectSessions, &'static crate::developer_sessions::native::NativeResources) {
    native_sessions(&scripts_dir()).controller()
}

/// The diagnostics store of this process (`STORE`, `SESSION`, `identifiers()`).
pub fn diagnostics(scripts: &std::path::Path) -> Arc<Diagnostics> {
    let directory = std::env::var_os("EARENDEL_DIAGNOSTICS_DIR").filter(|d| !d.is_empty()).map(PathBuf::from);
    let context = crate::chat_context::Profile::from_env().map(|p| Val::Int(p.chat_num_ctx.into())).unwrap_or(Val::Int(262144.into()));
    Arc::new(Diagnostics {
        store: std::sync::Mutex::new(rd::Store::new(directory, Val::Int((rd::MAX_BYTES as i64).into()), rd::AGE)),
        session: io::uuid4_hex(),
        build: rd::Build { here: scripts.to_path_buf(), python_version: std::env::var("EARENDEL_PYTHON_VERSION").unwrap_or_default(), context_tokens: context },
        seams: Box::new(HostSeams),
    })
}

/// The services of the production process.
pub fn services(scripts: &std::path::Path, extras: Extras) -> Services {
    Services {
        runtime: extras.runtime,
        verification: extras.verification,
        pins: Box::new(NativePins { scripts: scripts.to_path_buf() }),
        commands: Box::new(NativeCommands),
        sessions: Box::new(native_sessions(scripts)),
        heavy: Box::new(NativeHeavy),
        route_model: Box::new(NativeRouteModel),
        sampler: Box::new(NativeSampler { seams: Box::new(HostSeams) }),
        resident: Box::new(NativeResident),
    }
}

/// `asyncio.run(serve())`, or `check()`.
/// `earendel-host revision` (the value `/earendel/task-loop` reports, for `mac-setup.sh`),
/// `earendel-host resident hold|warm [MODEL]|note MODEL|check` (was `resident_model.py`) and
/// `earendel-host diagnostics export --destination D [--validation-run-id ID]` (was
/// `runtime_diagnostics.py export`). None for any other command line.
pub fn tool(args: &[String]) -> Option<i32> {
    let rest = args.get(2..).unwrap_or(&[]);
    match args.get(1).map(String::as_str)? {
        "revision" => Some(match module_revision(&scripts_dir()) {
            Ok(revision) => {
                println!("{revision}");
                0
            }
            Err(error) => {
                eprintln!("FileNotFoundError: {error}");
                1
            }
        }),
        "resident" => Some(match crate::resident_model::main(rest) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("{}: {}", error.kind(), error.message);
                1
            }
        }),
        "diagnostics" => Some(diagnostics_export(rest)),
        _ => None,
    }
}

fn diagnostics_export(args: &[String]) -> i32 {
    let (mut destination, mut run_id) = (None, None);
    let mut items = args.iter();
    if items.next().map(String::as_str) != Some("export") {
        eprintln!("usage: earendel-host diagnostics export --destination D [--validation-run-id ID]");
        return 2;
    }
    while let Some(arg) = items.next() {
        match (arg.as_str(), items.next()) {
            ("--destination", Some(value)) => destination = Some(PathBuf::from(value)),
            ("--validation-run-id", Some(value)) => run_id = Some(value.clone()),
            _ => {
                eprintln!("usage: earendel-host diagnostics export --destination D [--validation-run-id ID]");
                return 2;
            }
        }
    }
    let Some(destination) = destination else {
        eprintln!("usage: earendel-host diagnostics export --destination D [--validation-run-id ID]");
        return 2;
    };
    let build = diagnostics(&scripts_dir()).build.clone();
    rd::main(&destination, run_id.as_deref(), &build)
}

pub fn main_with(args: &[String], extras: Option<Extras>) -> i32 {
    if let Some(code) = tool(args) {
        return code;
    }
    if args.get(1).map(String::as_str) == Some("check") {
        return match super::check::check() {
            Ok(()) => {
                println!("ok");
                0
            }
            Err(message) => {
                eprintln!("AssertionError: {message}");
                1
            }
        };
    }
    // First of all: the web search key must exist before anything starts the chat server, which
    // reads it (docs/architecture.md, web search).
    crate::web_search::prepare();
    let scripts = scripts_dir();
    let extras = extras.unwrap_or_else(|| Extras::native(&scripts));
    let revision = match module_revision(&scripts) {
        Ok(r) => r,
        Err(error) => {
            eprintln!("FileNotFoundError: {error} (sources in {})", scripts.display());
            return 1;
        }
    };
    let diagnostics = diagnostics(&scripts);
    let services = services(&scripts, extras);
    let host = Host::new(diagnostics, services, Box::new(TcpExchanger), revision, scripts);
    host.services.verification.attach(&host);
    // The new chat's jobs start under the same admission as the Open WebUI chat's.
    crate::chat_v1::set_admission(host.admission.clone());
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(r) => r,
        Err(error) => {
            eprintln!("{error}");
            return 1;
        }
    };
    *lock(&host.runtime) = Some(runtime.handle().clone());
    let port = listen_port();
    // The job's sandboxed runs are recorded so a crash or a Force Quit leaves nothing behind: the
    // runs a host that is gone left are swept now, in the background (audit 2026-11-29).
    earendel_sandbox::live::set_ledger(crate::connectors::support_dir().join("Runs"));
    std::thread::spawn(|| {
        let swept = earendel_sandbox::live::sweep_orphans_now();
        if swept.orphans > 0 {
            eprintln!("[earendel-host] runs left by an earlier host: {} swept, host files removed in {} projects", swept.orphans, swept.roots.len());
        }
    });
    // macOS Vision's OCR compiled before any job needs it (view_image, scanned pages), off the start.
    earendel_media::warm_ocr_in_background();
    // A delivered page's own server that a host killed with SIGKILL left running is stopped now.
    if let Some(record) = super::project_server::record_file() {
        super::project_server::stop_leftover(&record);
    }
    // The chat without Docker (EARENDEL_OPENWEBUI_DIR): this host runs Open WebUI and stops it.
    let _chat = crate::chat_server::start_from_env();
    // A signal ends the job's runs with the host, with or without the chat.
    crate::chat_server::on_host_signals(None);
    // Started by the app (EARENDEL_HOST_FOLLOW): Quit stops the host and, through it, the chat.
    crate::app_watch::follow_from_env();
    // Earendel's own chat (/earendel/chat/v1) beside Open WebUI: storage, recovery, documents.
    {
        let _inside = runtime.enter();
        crate::chat_v1::start();
    }
    // The first question finds the classifier's prompt already in Light's slot.
    crate::chat_agent::prime_router_in_background();
    // The engine learns this host's open jobs (none yet): a crashed host's jobs hold it no longer.
    super::runtime_env::declare_engine_jobs_in_background(port);
    let local = tokio::task::LocalSet::new();
    let served = local.block_on(&runtime, async move {
        // Typing in Earendel's own chat stops the app's own check, as the old page's ping did.
        crate::chat_v1::watch_activity(host.clone());
        super::handle::serve(host, (LISTEN.0, port)).await
    });
    match served {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}
