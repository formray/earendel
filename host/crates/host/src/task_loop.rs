//! The window talks to this module. The module talks to the local chat.
//!
//! A turn ends when the assistant message is done, a visible answer is present,
//! and no tool call is still open. A stop inside the thought, or after a tool
//! with nothing shown to the user, is not the end of the turn. Tool success is
//! only a completed tool result, never the wording of the reply. Each step is
//! written on this Mac. There is a ceiling.
//!
//! Port of `scripts/task_loop.py` (seam S4). The process entry is `bin/earendel-host.rs`, a
//! drop-in for `python3 task_loop.py`: same port, routes, environment and startup.
//!
//! Concurrency follows the Python module (rust-migration README §2.2 item 9): one tokio
//! current-thread runtime with a `LocalSet`; turn state lives in [`state::Host`] and is only
//! touched between awaits. File and process work goes through `spawn_blocking`; the modules
//! ported as blocking traits (`chat_commands`, `developer_sessions::handle_control`) run there
//! and reach the loop's `exchange` through `Handle::block_on`.
//!
//! Submodules:
//!
//! - [`view`][self::view]: what a saved reply shows (`visible`, `assess`, `snapshot`, ...), pure;
//! - [`web`][self::web]: `urllib.parse` as the module uses it, pure;
//! - [`http`][self::http]: the hand-written HTTP/1.1 reader/writer, `exchange`, `tunnel`;
//! - [`state`][self::state]: `ACTIVE`, `ROUTING`, `LAST`, turns, Python task emulation;
//! - [`turns`][self::turns]: begin/forward/schedule/stop/cancel;
//! - [`recall`][self::recall]: waiting for the saved reply and settling it;
//! - [`completion`][self::completion]: `/api/chat/completions` (routing, file actions, commands, developer jobs);
//! - [`handle`][self::handle]: one connection, `serve`, the health payload;
//! - [`services`][self::services]: the modules task_loop calls through traits (developer runtime,
//!   verification, skill pins) and the native adapters for chat commands and sessions.

pub mod adapters;
pub mod app;
pub mod artifacts;
pub mod project_server;
pub mod check;
pub mod completion;
mod project_turn;
pub mod handle;
pub mod http;
pub mod identity;
pub mod learn_source;
pub mod pins;
pub mod prewarm;
pub mod recall;
pub mod runtime_env;
pub mod services;
pub mod state;
pub mod testing;
pub mod turns;
pub mod view;
pub mod web;
pub mod workspace;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod artifacts_tests;
#[cfg(test)]
mod job_chat_tests;

pub use state::Host;

/// `LISTEN = ("127.0.0.1", 47321)`
pub const LISTEN: (&str, u16) = ("127.0.0.1", 47321);
pub const STEP_WAIT: f64 = 300.0;
pub const CONNECT_TIMEOUT: f64 = 5.0;
pub const CHAT_TIMEOUT: f64 = 20.0;
pub const COMPLETION_TIMEOUT: f64 = 300.0;
pub const HEALTH_TIMEOUT: f64 = 2.0;
pub const POLL_FIRST: f64 = 0.4;
pub const POLL_MAX: f64 = 2.0;
pub const MODULE_VERSION: &str = "2026-09-26.2";
pub const MODULE_PATH: &str = "/earendel/task-loop";
pub const WINDOW_HEADER: &str = "x-earendel-window";
pub const LOCAL_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "::1"];
pub const COMPLETIONS: [&str; 2] = ["/api/chat/completions", "/api/v1/chat/completions"];
/// Hop-by-hop headers never forwarded (plus `accept-encoding`: bodies are rewritten).
pub const HOP: [&str; 9] =
    ["connection", "keep-alive", "proxy-authenticate", "proxy-authorization", "te", "trailers", "transfer-encoding", "upgrade", "accept-encoding"];

/// The files beside the host whose bytes, with the host's own, make `MODULE_REVISION`, in order:
/// the chat's plug-in sources the host pins into Open WebUI (`pins.rs`), the macOS support file and
/// the verification suites. The Python host is no longer shipped (2026-10-30); `mac-setup.sh` asks
/// `earendel-host revision` for the same value.
pub const REVISION_SOURCES: [&str; 12] = [
    "developer_intent.py", "frontend_prototype.py", "file_contract.py", "write_file_tool.py", "calculator.py",
    "rea_intent.py", "reasoning.py", "context_budget.py", "see_image_filter.py",
    "developer-support/earendel_macos.rs", "verification-fixtures/quick-v1.json", "verification-fixtures/extended-v1.json",
];

/// `MODULE_REVISION`: sha256 of this executable followed by the listed files in `scripts`, so a
/// new host or new plug-in sources both read as a new revision. A missing file is an error (the
/// caller exits).
pub fn module_revision(scripts: &std::path::Path) -> std::io::Result<String> {
    let mut all = std::fs::read(std::env::current_exe()?)?;
    for name in REVISION_SOURCES {
        all.extend(std::fs::read(scripts.join(name))?);
    }
    Ok(pycompat::text::sha256_hex(&all))
}

/// `int(os.environ.get(name, default))`; Python fails at import on a value `int()` refuses,
/// this keeps the default.
pub fn env_int(name: &str, default: i64) -> i64 {
    std::env::var(name).ok().and_then(|v| web::py_int(&v, 10)).map(|v| v.clamp(i64::MIN as i128, i64::MAX as i128) as i64).unwrap_or(default)
}

/// `STEP_CEILING = int(os.environ.get("EARENDEL_TASK_STEPS", "6"))`
pub fn step_ceiling() -> i64 {
    env_int("EARENDEL_TASK_STEPS", 6)
}

/// `RECALL_BUDGET = int(os.environ.get("EARENDEL_RECALL_BUDGET", "900"))`
/// How long a chat turn that has no deadline of its own is waited for. A turn with a deadline is
/// never cut by this budget (founder, 2026-11-29: a slow model is never cut, only a dead engine is):
/// its deadline moves while it streams or the engine works on it (reasoning::extend, engine_holds).
pub fn recall_budget() -> i64 {
    env_int("EARENDEL_RECALL_BUDGET", 900)
}

// ---------------------------------------------------------------------------------------------
// Python exceptions as values

/// A Python exception the port raises or catches by class (`except (OSError, ValueError)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail {
    pub kind: &'static str,
    pub msg: String,
}

/// Python's exception tree for the classes this module meets.
const PARENTS: [(&str, &str); 22] = [
    ("PermissionError", "OSError"),
    ("NotADirectoryError", "OSError"),
    ("IsADirectoryError", "OSError"),
    ("FileExistsError", "OSError"),
    ("TypeError", "Exception"),
    ("AttributeError", "Exception"),
    ("TimeoutError", "OSError"),
    ("ConnectionError", "OSError"),
    ("ConnectionResetError", "ConnectionError"),
    ("ConnectionRefusedError", "ConnectionError"),
    ("ConnectionAbortedError", "ConnectionError"),
    ("BrokenPipeError", "ConnectionError"),
    ("FileNotFoundError", "OSError"),
    ("UnicodeError", "ValueError"),
    ("UnicodeDecodeError", "UnicodeError"),
    ("UnicodeEncodeError", "UnicodeError"),
    ("JSONDecodeError", "ValueError"),
    ("KeyError", "LookupError"),
    ("IndexError", "LookupError"),
    ("OSError", "Exception"),
    ("ValueError", "Exception"),
    ("LookupError", "Exception"),
];

impl Fail {
    pub fn new(kind: &'static str, msg: impl Into<String>) -> Fail {
        Fail { kind, msg: msg.into() }
    }
    pub fn value(msg: impl Into<String>) -> Fail {
        Fail::new("ValueError", msg)
    }
    pub fn type_error(msg: impl Into<String>) -> Fail {
        Fail::new("TypeError", msg)
    }
    pub fn timeout() -> Fail {
        Fail::new("TimeoutError", "")
    }
    /// `isinstance(error, kind)`.
    pub fn is(&self, kind: &str) -> bool {
        if kind == "Exception" {
            return true;
        }
        let mut current = self.kind;
        loop {
            if current == kind {
                return true;
            }
            match PARENTS.iter().find(|(child, _)| *child == current) {
                Some((_, parent)) => current = parent,
                None => return false,
            }
        }
    }
    pub fn is_any(&self, kinds: &[&str]) -> bool {
        kinds.iter().any(|k| self.is(k))
    }
    /// `type(error).__name__` as `step_line` reads it.
    pub fn name(&self) -> &str {
        self.kind
    }
    pub fn from_io(error: &std::io::Error) -> Fail {
        use std::io::ErrorKind as K;
        let kind = match error.kind() {
            K::ConnectionReset => "ConnectionResetError",
            K::ConnectionRefused => "ConnectionRefusedError",
            K::ConnectionAborted => "ConnectionAbortedError",
            K::BrokenPipe => "BrokenPipeError",
            K::TimedOut => "TimeoutError",
            K::NotFound => "FileNotFoundError",
            _ => "OSError",
        };
        Fail::new(kind, error.to_string())
    }
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.kind, self.msg)
    }
}

pub type Res<T> = Result<T, Fail>;

/// `time.monotonic()` (the clock `reasoning` deadlines use).
pub fn monotonic() -> f64 {
    crate::resident_model::io::monotonic()
}

/// A class name from another module's error (a `String`) as this module's `&'static str`.
pub fn kind_static(name: &str) -> &'static str {
    const KNOWN: [&str; 24] = [
        "TimeoutError", "ConnectionError", "ConnectionResetError", "ConnectionRefusedError", "ConnectionAbortedError",
        "BrokenPipeError", "FileNotFoundError", "UnicodeError", "UnicodeDecodeError", "UnicodeEncodeError", "JSONDecodeError",
        "KeyError", "IndexError", "OSError", "ValueError", "LookupError", "TypeError", "AttributeError", "RecursionError",
        "RuntimeError", "PermissionError", "NotADirectoryError", "IsADirectoryError", "FileExistsError",
    ];
    KNOWN.iter().find(|k| **k == name).copied().unwrap_or("Exception")
}

/// A `"Kind: message"` error string (the core modules' `Err(String)`) as a [`Fail`].
pub fn fail_of_string(error: &str) -> Fail {
    match error.split_once(": ") {
        Some((kind, msg)) if kind_static(kind) != "Exception" => Fail::new(kind_static(kind), msg),
        _ => Fail::value(error),
    }
}

/// A [`crate::resident_model::io::PyExc`] (host leaves' exceptions) as a [`Fail`].
pub fn fail_of_exc(e: crate::resident_model::io::PyExc) -> Fail {
    let kind = if e.is("OSError") && kind_static(e.kind()) == "Exception" { "OSError" } else { kind_static(e.kind()) };
    Fail::new(kind, e.message.clone())
}
