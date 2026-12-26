//! `Workspace._execute` and `Workspace._environment`: one program under `sandbox-exec -f <policy>`.
//!
//! Python's semantics, kept exactly: a new session, the four rlimits of its `preexec_fn`, only
//! `pass_fds` inherited (here every other descriptor is closed by `POSIX_SPAWN_CLOEXEC_DEFAULT`,
//! see [`crate::ffi::spawn`]), stdout and stderr drained separately into head and tail within
//! [`MAX_OUTPUT_BYTES`], the direct child observed by its own exit (descendants may hold the
//! pipes), the whole process group killed after every run, the leftover sweep before the output is
//! drained, and the result fields and their mapping as Python returns them.
//!
//! The call is blocking (an async host runs it on a blocking thread). Python's `cancel_event`
//! and the workspace `_lease_cancel` are [`Event`]s in [`Request::cancel`]; Python's task
//! cancellation (`asyncio.CancelledError`) is [`Request::abort`], answered with
//! [`ExecError::Aborted`] after the same cleanup.

use std::collections::BTreeSet;
use std::ffi::CString;
use std::io;
use std::os::fd::{AsFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags};
use rustix::io::Errno;
use rustix::process::{Pid, Signal, WaitOptions};

use crate::fsops::{FsError, Root};
use crate::policy::{self, Host, Options, PyPath};
use crate::ports::TestPorts;
use crate::{ffi, sweep, WorkspaceError, MAX_ARCHIVE_BYTES, TEST_PORTS_ENV};

/// Node preload for runs with leased ports (collaudo 2026-11-26). The sandbox lets a server listen
/// only on the leased ports of 127.0.0.1 and [::1]: `listen(0)` (supertest) got EPERM, and a leased
/// port with no host (Express's `app.listen(port)`) got EADDRINUSE on the wildcard address, which
/// the host's guard sockets hold so nothing reaches the LAN. So `listen()`, `listen(0)` and
/// `listen({port: 0})` take a leased port no open server of this process holds, the least recently
/// taken one, and a listen on a leased port with no host binds 127.0.0.1. A fixed port that is not
/// leased (Express on 3000, audit 2026-11-29), on a loopback or any address, is served the same way
/// on a leased one: the program says which on stderr once, and a client of the same program that
/// connects to the fixed port on a loopback address reaches it. A port comes back once its server
/// has closed and the loop has read the closed connections (a client's kept-alive connection must
/// not meet the next server there); a listen that finds every port held waits for one, up to five
/// seconds, then goes through unchanged. A path, a handle or another address is left alone. No
/// error listener is added: a failed listen throws as before.
const LEASED_PORTS_PRELOAD: &str = "'use strict';\n\
const net = require('net');\n\
const leased = (process.env.EARENDEL_TEST_PORTS || '').split(',').map(Number).filter((p) => p > 0).reverse();\n\
if (leased.length && !net.Server.prototype.__earendelLeased) {\n\
  const original = net.Server.prototype.listen;\n\
  const connect = net.Socket.prototype.connect;\n\
  const held = new Set();\n\
  const used = new Map();\n\
  const mapped = new Map();\n\
  const said = new Set();\n\
  const waiting = [];\n\
  let tick = 0;\n\
  const loopback = '127.0.0.1';\n\
  const any = (v) => v === undefined || v === null || v === 0 || v === '0';\n\
  const local = (h) => h === undefined || h === null || ['', '0.0.0.0', '::', '127.0.0.1', 'localhost', '::1'].includes(h);\n\
  const free = () => leased.filter((p) => !held.has(p)).sort((a, b) => (used.get(a) || 0) - (used.get(b) || 0))[0];\n\
  const bind = (server, form, first, args, port) => {\n\
    if (form === 'none') args.unshift(port, loopback);\n\
    else if (form === 'positional') { args[0] = port; if (typeof args[1] !== 'string') args.splice(1, 0, loopback); else if (['', '0.0.0.0', '::'].includes(args[1])) args[1] = loopback; }\n\
    else args[0] = { ...first, port, host: first.host && !['', '0.0.0.0', '::'].includes(first.host) ? first.host : loopback };\n\
    return original.apply(server, args);\n\
  };\n\
  const take = (server, form, first, args, asked) => {\n\
    const port = free();\n\
    if (!port) return false;\n\
    held.add(port);\n\
    used.set(port, ++tick);\n\
    if (asked) {\n\
      mapped.set(asked, port);\n\
      if (!said.has(asked)) { said.add(asked); process.stderr.write(`earendel: port ${asked} is served on 127.0.0.1:${port} in this job (only the ports in $EARENDEL_TEST_PORTS listen here)\\n`); }\n\
    }\n\
    server.once('close', () => setImmediate(() => setImmediate(() => {\n\
      held.delete(port);\n\
      if (asked && mapped.get(asked) === port) mapped.delete(asked);\n\
      const next = waiting.shift();\n\
      if (next) { clearTimeout(next.timer); if (!take(...next.call)) original.apply(next.call[0], next.call[3]); }\n\
    })));\n\
    bind(server, form, first, args, port);\n\
    return true;\n\
  };\n\
  net.Server.prototype.__earendelLeased = true;\n\
  net.Server.prototype.listen = function (...args) {\n\
    const first = args[0];\n\
    let form = null;\n\
    if (args.length === 0 || typeof first === 'function') form = 'none';\n\
    else if (typeof first === 'number' || typeof first === 'string' && /^\\d+$/.test(first)) form = 'positional';\n\
    else if (first && typeof first === 'object' && !(first instanceof net.Server) && !first._handle && first.fd === undefined && first.path === undefined) form = 'options';\n\
    if (!form) return original.apply(this, args);\n\
    const port = form === 'none' ? 0 : form === 'positional' ? Number(first) : first.port;\n\
    const host = form === 'positional' ? (typeof args[1] === 'string' ? args[1] : undefined) : form === 'options' ? first.host : undefined;\n\
    let asked = 0;\n\
    if (!any(port)) {\n\
      if (leased.includes(Number(port))) return bind(this, form, first, args, Number(port));\n\
      if (!local(host)) return original.apply(this, args);\n\
      asked = Number(port);\n\
    }\n\
    if (take(this, form, first, args, asked)) return this;\n\
    const call = [this, form, first, args, asked];\n\
    const entry = { call, timer: setTimeout(() => { waiting.splice(waiting.indexOf(entry), 1); original.apply(this, args); }, 5000) };\n\
    waiting.push(entry);\n\
    return this;\n\
  };\n\
  const redirect = (o) => (o && typeof o === 'object' && o.port !== undefined && mapped.has(Number(o.port)) && local(o.host) ? { ...o, port: mapped.get(Number(o.port)) } : o);\n\
  net.Socket.prototype.connect = function (...args) {\n\
    if (mapped.size) {\n\
      if (Array.isArray(args[0])) args[0][0] = redirect(args[0][0]);\n\
      else if (typeof args[0] === 'object') args[0] = redirect(args[0]);\n\
      else if (mapped.has(Number(args[0])) && local(typeof args[1] === 'string' ? args[1] : undefined)) args[0] = mapped.get(Number(args[0]));\n\
    }\n\
    return connect.apply(this, args);\n\
  };\n\
}\n";

/// The Python side of [`LEASED_PORTS_PRELOAD`] (audit 2026-11-29: Flask on 5000, FastAPI on 8000 and
/// `python3 -m http.server` failed with EPERM): a `sitecustomize` on the run's PYTHONPATH wraps
/// `socket.bind` so a port that is not leased (or port 0), on a loopback or any address, is bound on
/// a free leased port of 127.0.0.1 (as a mapped address on an IPv6 socket, so a dual-stack server
/// such as http.server's answers 127.0.0.1), said once on stderr, and `connect` of the same
/// program to the asked port on a loopback address reaches it; a leased port asked on any address
/// binds 127.0.0.1, where the host's guard sockets do not answer EADDRINUSE. The project's or the venv's own
/// sitecustomize is loaded after it.
const LEASED_PORTS_SITECUSTOMIZE: &str = r#"import os as _os, socket as _socket, sys as _sys
_leased = [int(p) for p in _os.environ.get('EARENDEL_TEST_PORTS', '').split(',') if p.strip().isdigit()]
if _leased and not getattr(_socket.socket, '_earendel_leased', False):
    _bind, _connect, _connect_ex = _socket.socket.bind, _socket.socket.connect, _socket.socket.connect_ex
    _local = ('', '0.0.0.0', '::', '127.0.0.1', 'localhost', '::1')
    _mapped, _said = {}, set()

    def _leased_bind(self, address):
        inet = self.family in (_socket.AF_INET, _socket.AF_INET6) and self.type == _socket.SOCK_STREAM and isinstance(address, tuple) and len(address) >= 2
        # IPv6 (http.server's dual-stack server): the IPv4 loopback as a mapped address, so a client
        # of 127.0.0.1 reaches it as it would reach the wildcard.
        loop = '::ffff:127.0.0.1' if self.family == _socket.AF_INET6 else '127.0.0.1'
        # The host's guard sockets hold the leased ports' wildcard address: a loopback bind beside
        # them needs SO_REUSEADDR (node sets it on every server), and any address binds loopback.
        def _share():
            try:
                self.setsockopt(_socket.SOL_SOCKET, _socket.SO_REUSEADDR, 1)
                if self.family == _socket.AF_INET6:
                    self.setsockopt(_socket.IPPROTO_IPV6, _socket.IPV6_V6ONLY, 0)
            except OSError:
                pass
        if inet and address[0] in _local and address[1] in _leased:
            _share()
            host = loop if address[0] in ('', '0.0.0.0', '::') else address[0]
            return _bind(self, (host, address[1]) + tuple(address[2:]))
        if inet and address[0] in _local and isinstance(address[1], int) and address[1] not in _leased:
            _share()
            error = None
            # The same order as node's preload: the last leased port first.
            target = '::1' if address[0] == '::1' else loop
            for port in reversed(_leased):
                try:
                    _bind(self, (target, port) + tuple(address[2:]))
                except OSError as e:
                    error = e
                    continue
                if address[1]:
                    _mapped[address[1]] = port
                    if address[1] not in _said:
                        _said.add(address[1])
                        _sys.stderr.write('earendel: port %d is served on 127.0.0.1:%d in this job (only the ports in $EARENDEL_TEST_PORTS listen here)\n' % (address[1], port))
                        _sys.stderr.flush()
                return None
            raise error
        return _bind(self, address)

    def _redirect(address):
        if isinstance(address, tuple) and len(address) >= 2 and address[0] in _local and address[1] in _mapped:
            return (address[0], _mapped[address[1]]) + tuple(address[2:])
        return address

    _socket.socket.bind = _leased_bind
    _socket.socket.connect = lambda self, address: _connect(self, _redirect(address))
    _socket.socket.connect_ex = lambda self, address: _connect_ex(self, _redirect(address))
    _socket.socket._earendel_leased = True

def _next_sitecustomize():
    import importlib.machinery, importlib.util
    here = _os.path.dirname(_os.path.abspath(__file__))
    path = [d for d in _sys.path if _os.path.abspath(d or '.') != here]
    spec = importlib.machinery.PathFinder.find_spec('sitecustomize', path)
    if spec is not None and spec.loader is not None:
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)

_next_sitecustomize()
"#;

/// Writes [`LEASED_PORTS_SITECUSTOMIZE`] in the run's private folder and gives the PYTHONPATH that
/// loads it, for a run whose servers listen on leased ports.
pub(crate) fn leased_python_path(private: &Path) -> io::Result<String> {
    let folder = private.join("earendel-python");
    mkdir_private(&folder)?;
    std::fs::write(folder.join("sitecustomize.py"), LEASED_PORTS_SITECUSTOMIZE)?;
    Ok(path_text(&folder))
}

/// `MAX_OUTPUT_BYTES = 32768`: the most a run's stdout (and, separately, stderr) keeps.
pub const MAX_OUTPUT_BYTES: usize = 32768;
/// How long the output may still be read after the program ended (`asyncio.wait(drains, timeout=10)`).
pub const DRAIN_SECONDS: u64 = 10;

// ---------------------------------------------------------------------------------------------
// Events

#[derive(Default)]
struct Wake {
    state: Mutex<WakeState>,
    signal: Condvar,
}

#[derive(Default)]
struct WakeState {
    exited: Option<i32>,
}

impl Wake {
    fn notify(&self) {
        let _held = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.signal.notify_all();
    }
}

#[derive(Default)]
struct EventInner {
    set: AtomicBool,
    watchers: Mutex<Vec<Weak<Wake>>>,
}

/// A settable flag a run watches (`asyncio.Event`): setting it wakes every run that watches it.
#[derive(Clone, Default)]
pub struct Event(Arc<EventInner>);

impl Event {
    pub fn new() -> Event {
        Event::default()
    }

    pub fn set(&self) {
        self.0.set.store(true, Ordering::SeqCst);
        let watchers = self.0.watchers.lock().unwrap_or_else(|e| e.into_inner());
        for watcher in watchers.iter().filter_map(Weak::upgrade) {
            watcher.notify();
        }
    }

    pub fn is_set(&self) -> bool {
        self.0.set.load(Ordering::SeqCst)
    }

    fn watch(&self, wake: &Arc<Wake>) {
        let mut watchers = self.0.watchers.lock().unwrap_or_else(|e| e.into_inner());
        watchers.retain(|w| w.strong_count() > 0);
        watchers.push(Arc::downgrade(wake));
    }
}

impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Event({})", self.is_set())
    }
}

// ---------------------------------------------------------------------------------------------
// Output capture

/// The last bytes a run printed, stdout and stderr in arrival order, while it runs: a job's
/// background command reads them in parts. `seen` counts every byte, so a reader that fell more
/// than [`Live::KEEP`] behind knows how much it missed.
#[derive(Debug, Default)]
pub struct Live {
    tail: std::collections::VecDeque<u8>,
    seen: usize,
    process_group: Option<i32>,
    input_requested: bool,
    input: Option<OwnedFd>,
}

pub type LiveOutput = Arc<Mutex<Live>>;

impl Live {
    /// What is kept of a run's output for reading in parts (audit 2026-11-29: 64 KiB, so a long build
    /// log could not be read in full). A ring buffer: dropping the oldest bytes moves nothing else.
    pub const KEEP: usize = 4 * 1024 * 1024;

    /// Opt in before starting one Open command. A supplied stdin takes precedence.
    pub fn enable_input(&mut self) {
        if self.process_group.is_none() {
            self.input_requested = true;
        }
    }

    /// A single nonblocking write below PIPE_BUF: the whole line or no bytes.
    pub fn submit_line(&mut self, line: &str) -> io::Result<()> {
        const LIMIT: usize = 480;
        const _: () = assert!(LIMIT < libc::PIPE_BUF);
        if line.len() > LIMIT || line.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        let writer = self.input.as_ref().ok_or(io::ErrorKind::NotConnected)?;
        let mut bytes = [b'\n'; LIMIT + 1];
        bytes[..line.len()].copy_from_slice(line.as_bytes());
        match rustix::io::write(writer, &bytes[..=line.len()]) {
            Ok(n) if n == line.len() + 1 => Ok(()),
            Ok(_) => Err(io::Error::from(io::ErrorKind::WriteZero)),
            Err(error) => {
                if error == Errno::PIPE {
                    self.close_input();
                }
                Err(error.into())
            }
        }
    }

    /// Drop the only writer to signal EOF. A close racing startup also cancels the opt-in.
    pub fn close_input(&mut self) -> bool {
        self.input_requested = false;
        self.input.take().is_some()
    }

    /// Only while the runner owns this command. Never use a saved group to stop a process.
    pub fn process_group(&self) -> Option<i32> {
        self.process_group
    }

    /// Snapshot a bounded tail, with its absolute end in the stream. No read cursor moves.
    pub fn tail_bytes(&self, limit: usize) -> (Vec<u8>, usize) {
        let start = self.tail.len().saturating_sub(limit);
        (self.tail.range(start..).copied().collect(), self.seen)
    }

    pub fn push(&mut self, chunk: &[u8]) {
        self.seen += chunk.len();
        self.tail.extend(chunk.iter().copied());
        if self.tail.len() > Self::KEEP {
            let excess = self.tail.len() - Self::KEEP;
            self.tail.drain(..excess);
        }
    }

    /// What arrived after the first `from` bytes: (text, the next `from`, bytes no longer kept).
    pub fn since(&self, from: usize) -> (String, usize, usize) {
        let (bytes, next, missed) = self.bytes_since(from);
        (String::from_utf8_lossy(&bytes).into_owned(), next, missed)
    }

    /// [`Live::since`] as raw bytes, so a reader that shows only part of them can count what it showed.
    pub fn bytes_since(&self, from: usize) -> (Vec<u8>, usize, usize) {
        let kept_from = self.seen - self.tail.len();
        let start = from.clamp(kept_from, self.seen);
        (self.tail.range(start - kept_from..).copied().collect(), self.seen, start.saturating_sub(from.min(self.seen)))
    }
}

/// One output stream's `drain`: the first and the last `MAX_OUTPUT_BYTES / 2` bytes and the count.
#[derive(Debug, Clone, Default)]
pub struct Capture {
    head: Vec<u8>,
    tail: Vec<u8>,
    seen: usize,
}

impl Capture {
    const HALF: usize = MAX_OUTPUT_BYTES / 2;

    pub fn push(&mut self, chunk: &[u8]) {
        self.seen += chunk.len();
        let take = Self::HALF.saturating_sub(self.head.len()).min(chunk.len());
        self.head.extend_from_slice(&chunk[..take]);
        self.tail.extend_from_slice(chunk);
        if self.tail.len() > Self::HALF {
            let excess = self.tail.len() - Self::HALF;
            self.tail.drain(..excess);
        }
    }

    /// The text `drain` returns: everything when it fits, else both ends around
    /// `\n[... N bytes omitted ...]\n`. Invalid UTF-8 becomes U+FFFD (`decode('utf-8', 'replace')`
    /// is `String::from_utf8_lossy`, measured); it may expand, so each end is trimmed by original
    /// bytes until its decoded text fits its share of the budget.
    pub fn text(&self) -> String {
        if self.seen <= MAX_OUTPUT_BYTES {
            let overlap = (self.head.len() + self.tail.len()).saturating_sub(self.seen);
            let mut joined = self.head.clone();
            joined.extend_from_slice(&self.tail[overlap.min(self.tail.len())..]);
            let decoded = String::from_utf8_lossy(&joined).into_owned();
            if decoded.len() <= MAX_OUTPUT_BYTES {
                return decoded;
            }
        }
        // Reserve space for the omission count and retain both ends.
        let budget = ((MAX_OUTPUT_BYTES - 128) / 2) as i64;
        let piece = |raw: &[u8], first: bool| -> (usize, String) {
            let mut raw = raw;
            loop {
                let decoded = String::from_utf8_lossy(raw).into_owned();
                let excess = decoded.len() as i64 - budget;
                if excess <= 0 {
                    return (raw.len(), decoded);
                }
                let remove = (((excess + 2) / 3).max(1) as usize).min(raw.len());
                raw = if first {
                    &raw[..raw.len() - remove]
                } else {
                    &raw[remove..]
                };
            }
        };
        let (first, first_text) = piece(&self.head, true);
        let (last, last_text) = piece(&self.tail, false);
        let omitted = self.seen as i64 - first as i64 - last as i64;
        format!("{first_text}\n[... {omitted} bytes omitted ...]\n{last_text}")
    }
}

// ---------------------------------------------------------------------------------------------
// Request and result

/// `sweep=`: False, True (the allowed homes only) or a set of real program paths (run_shell).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Sweep {
    #[default]
    No,
    Homes,
    Programs(BTreeSet<String>),
}

/// What the spawn callback (`_on_spawn`) may fail with: an `OSError` becomes the result reason
/// `process_unavailable`; anything else propagates after the process group is killed and reaped.
#[derive(Debug)]
pub enum CallbackError {
    Os(io::Error),
    Other(Box<dyn std::error::Error + Send + Sync>),
}

type OnSpawn<'a> = Box<dyn FnMut(i32) -> Result<(), CallbackError> + 'a>;

/// The arguments of `_execute(argv, policy, private, timeout, cancel_event, *, _inherited_fds,
/// _on_spawn, sweep, cwd, file_limit, stdin, probe_env, test_ports, path)`.
pub struct Request<'a> {
    pub argv: Vec<String>,
    pub policy: String,
    pub private: PathBuf,
    pub timeout: f64,
    /// `cancel_event` and `self._lease_cancel` (whichever exist).
    pub cancel: Vec<Event>,
    /// Python's task cancellation.
    pub abort: Option<Event>,
    /// Host descriptors the child keeps; it has them as 3, 4, … in this order
    /// ([`crate::ffi::INHERITED_BASE`]), below its descriptor limit.
    pub inherited_fds: Vec<RawFd>,
    pub on_spawn: Option<OnSpawn<'a>>,
    pub sweep: Sweep,
    pub cwd: Option<PathBuf>,
    pub file_limit: u64,
    pub stdin: Option<Vec<u8>>,
    pub probe_env: Vec<(String, String)>,
    /// The Workspace's runs (checks, commands): node servers that ask for any port get a leased one
    /// ([`LEASED_PORTS_PRELOAD`]). Off for the bare sandbox, whose own rules stay what they are.
    pub leased_listen: bool,
    pub test_ports: Option<&'a mut TestPorts>,
    pub path: Option<String>,
    /// Where the output also goes while the run lasts (a background command), besides the capture.
    pub live: Option<LiveOutput>,
    /// The run markers of another run beside this one, read at sweep time: its processes are
    /// not this run's leftovers.
    pub spare: Option<Box<dyn Fn() -> Vec<String> + Send + 'a>>,
    /// Variables set after the run's environment is built (the protected terminal's PATH).
    pub env_set: Vec<(String, String)>,
    /// Written as `$CARGO_HOME/config.toml` in the run's private home before it starts.
    pub cargo_config: Option<String>,
    /// Open terminal with the person's tools and a narrow shared scratch guard.
    pub open: bool,
    /// Stop the run once it has printed nothing and its processes have used no CPU time for this
    /// many seconds (founder decision 2026-11-29: only a dead or silent and idle process is
    /// stopped, never one still printing or computing). None: no such stop. The result's reason is
    /// then [`IDLE_STOPPED`].
    pub idle_limit: Option<f64>,
    /// Once set, `idle_limit` and `summary_stop` no longer apply (a run found to be a server that
    /// waits for visitors, moved to the background while it runs).
    pub idle_lifted: Option<Event>,
    /// Stop a test run that printed its final summary ([`final_test_summary`]) and has then printed
    /// nothing and used no CPU for this many seconds: its work is done, and what keeps it alive is
    /// something its tests left open. The result is the summary's verdict, with
    /// [`AFTER_SUMMARY_NOTE`] after its stderr and the reason [`STOPPED_AFTER_SUMMARY`].
    pub summary_stop: Option<f64>,
    /// The loopback port of the registry proxy ([`crate::registry_proxy`]) when this run's pip, npm
    /// and cargo download from the official registries; `None`: the offline mirror only. The
    /// policy must allow the same port ([`crate::registry_proxy::policy_lines`]).
    pub registries: Option<u16>,
}

/// The reason of a run stopped by [`Request::idle_limit`].
pub const IDLE_STOPPED: &str = "idle_stopped";

/// The reason of a run stopped by [`Request::summary_stop`].
pub const STOPPED_AFTER_SUMMARY: &str = "stopped_after_summary";

/// What the model reads after a run stopped by [`Request::summary_stop`] (founder, 2026-11-30).
pub const AFTER_SUMMARY_NOTE: &str = "earendel: the test run printed its summary and then did not exit by itself, so the host stopped it; this usually means a test left something open (a server not closed, a timer, a connection or a child process): close it in the test's teardown so the run ends on its own.";

/// The verdict of the last test summary in `text`, as the runners print it at their end: `Some(true)`
/// when it reports a failure, `Some(false)` when it reports only passes, `None` when there is none
/// (jest «Tests: 2 passed, 2 total», vitest «Tests  2 passed (2)», node «ℹ fail 0», mocha
/// «2 passing», pytest «2 passed in 0.1s», unittest «Ran 2 tests» then «OK», cargo «test result: ok.»).
pub fn final_test_summary(text: &str) -> Option<bool> {
    let mut verdict = None;
    let mut ran_unittest = false;
    for line in text.lines() {
        let l = line.trim().trim_matches('=').trim();
        let words: Vec<&str> = l.split_whitespace().collect();
        let failed = l.contains("failed") || l.contains("FAILED");
        if l.starts_with("Tests:") && l.ends_with("total") {
            verdict = Some(failed);
        } else if words.first() == Some(&"Tests") && l.ends_with(')') && (l.contains("passed") || l.contains("failed")) {
            verdict = Some(failed);
        } else if matches!(words.as_slice(), ["\u{2139}" | "#", "fail", n] if n.parse::<u64>().is_ok()) {
            verdict = Some(words[2] != "0");
        } else if words.len() >= 2 && words[0].parse::<u64>().is_ok() && words[1] == "passing" {
            verdict = Some(false);
        } else if words.len() >= 2 && words[0].parse::<u64>().is_ok() && words[1] == "failing" {
            verdict = Some(true);
        } else if words.len() >= 4 && words[0].parse::<u64>().is_ok() && (l.contains(" passed") || l.contains(" failed") || l.contains(" error")) && words.contains(&"in") {
            verdict = Some(failed || l.contains(" error"));
        } else if words.first() == Some(&"Ran") && words.get(2).is_some_and(|w| w.starts_with("test")) {
            ran_unittest = true;
        } else if ran_unittest && (l == "OK" || l.starts_with("OK (")) {
            verdict = Some(false);
        } else if ran_unittest && l.starts_with("FAILED (") {
            verdict = Some(true);
        } else if l.starts_with("test result: ") {
            verdict = Some(!l.starts_with("test result: ok."));
        }
    }
    verdict
}

impl<'a> Request<'a> {
    pub fn new(
        argv: Vec<String>,
        policy: String,
        private: impl Into<PathBuf>,
        timeout: f64,
    ) -> Request<'a> {
        Request {
            argv,
            policy,
            private: private.into(),
            timeout,
            cancel: Vec::new(),
            abort: None,
            inherited_fds: Vec::new(),
            on_spawn: None,
            sweep: Sweep::No,
            cwd: None,
            file_limit: MAX_ARCHIVE_BYTES as u64,
            stdin: None,
            probe_env: Vec::new(),
            leased_listen: false,
            test_ports: None,
            path: None,
            live: None,
            spare: None,
            env_set: Vec::new(),
            cargo_config: None,
            open: false,
            idle_limit: None,
            idle_lifted: None,
            summary_stop: None,
            registries: None,
        }
    }
}

/// The dict `_execute` returns: `{'ok', 'exit_code', 'stdout', 'stderr', 'timed_out',
/// 'cancelled'}` and, when set, `'reason'` (`output_held_by_child`, `process_unavailable`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub ok: bool,
    /// `process.returncode`: the exit status, or minus the signal that ended the program.
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub cancelled: bool,
    pub reason: Option<&'static str>,
}

/// What `_execute` raises instead of returning.
#[derive(Debug)]
pub enum ExecError {
    /// `asyncio.CancelledError` (the run was aborted; the group is killed and reaped).
    Aborted,
    /// A non-`OSError` exception of the spawn callback.
    Callback(Box<dyn std::error::Error + Send + Sync>),
    /// Writing the policy failed (Python lets `_atomic`'s error escape, it is outside the `try`).
    Policy(FsError),
    /// An argument or environment value holds NUL (Python's `ValueError: embedded null byte`).
    Value,
}

// ---------------------------------------------------------------------------------------------
// The workspace state `_execute` reads

/// The part of `Workspace` `_execute`, `_environment`, `_policy`, `_sweep` and `_probe` read.
#[derive(Debug, Clone)]
pub struct Sandbox {
    pub root: Root,
    /// `str(self.root)`, `self._tools` and the live lease ports (for `_policy`).
    pub host: Host,
    /// `self._sdk`: the macOS SDK path, when xcrun found one.
    pub sdk: Option<String>,
    /// `platform.machine() == 'arm64'`.
    pub arm64: bool,
}

/// A uuid4's hex (`uuid.uuid4().hex`), from the system's random source.
pub fn uuid4_hex() -> String {
    let mut bytes = [0u8; 16];
    io::Read::read_exact(
        &mut std::fs::File::open("/dev/urandom").expect("/dev/urandom"),
        &mut bytes,
    )
    .expect("random bytes");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn mkdir_private(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

fn path_text(path: &Path) -> String {
    PyPath::new(&path.to_string_lossy()).as_string()
}

impl Sandbox {
    /// `Workspace._policy(private, **options)`.
    pub fn policy(&self, private: &Path, options: &Options) -> Result<String, WorkspaceError> {
        policy::policy(&self.host, &path_text(private), options)
    }

    /// `Workspace._environment(private, test_ports, path)`: the complete environment of a run, in
    /// Python's insertion order. Creates `private/home` and `private/tmp` (mode 0o700); fails if
    /// they exist. `registries`: the registry proxy's port when pip, npm and cargo download from the
    /// official registries (then nothing forces them offline), `None` for the offline mirror only.
    pub fn environment(
        &self,
        private: &Path,
        test_ports: &[u16],
        path: Option<&str>,
        leased_listen: bool,
        registries: Option<u16>,
    ) -> io::Result<Vec<(String, String)>> {
        let private = PyPath::new(&private.to_string_lossy());
        let home = private.join("home");
        let temporary = private.join("tmp");
        mkdir_private(Path::new(&home.as_string()))?;
        mkdir_private(Path::new(&temporary.as_string()))?;
        let tool_dirs: BTreeSet<String> = self
            .host
            .tools
            .items()
            .into_iter()
            .filter_map(|(_, p)| p.map(|p| PyPath::new(p).parent().as_string()))
            .collect();
        let mut environment: Vec<(String, String)> = vec![
            (
                "PATH".into(),
                tool_dirs.into_iter().collect::<Vec<_>>().join(":") + ":/usr/bin:/bin",
            ),
            ("HOME".into(), home.as_string()),
            ("TMPDIR".into(), temporary.as_string() + "/"),
            ("LANG".into(), "en_US.UTF-8".into()),
            ("LC_ALL".into(), "en_US.UTF-8".into()),
            ("PYTHONNOUSERSITE".into(), "1".into()),
            ("PYTHONDONTWRITEBYTECODE".into(), "1".into()),
            // pytest's cache cannot be written beside the sources: without this every run the model
            // starts itself leaves a pytest-cache-files-* folder in the project (collaudo ce4ad10e).
            ("PYTEST_ADDOPTS".into(), "-p no:cacheprovider".into()),
            ("CARGO_NET_OFFLINE".into(), "true".into()),
            ("OPENSSL_CONF".into(), "/dev/null".into()),
            ("CARGO_HOME".into(), home.join(".cargo").as_string()),
        ];
        // Where the curated offline libraries are, for reading their APIs (the job's HOME is private).
        let packages = crate::toolchains::offline_packages();
        if let Some(packages) = &packages {
            environment.push(("EARENDEL_OFFLINE_PACKAGES".into(), packages.to_string_lossy().into_owned()));
        }
        match (registries, &packages) {
            // pip, npm and cargo reach their official registries through the host's proxy, with the
            // mirror beside them where pip and npm can use it (crate::offline::registry_environment).
            (Some(port), _) => {
                set(&mut environment, "CARGO_NET_OFFLINE", "false".into());
                // The project's own CARGO_HOME, the same for every command and check: the crates are
                // downloaded and compiled once, not again at each run's private home (a second
                // `cargo build` took 2.1 s instead of 0.2 s, and recompiled every dependency). Cargo's
                // settings are variables, which a config file there cannot override.
                set(&mut environment, "CARGO_HOME", format!("{}/build/.cargo-home", self.host.root));
                if let Some(rustc) = self.host.tools.rustc.as_deref().filter(|r| !r.is_empty()) {
                    set(&mut environment, "CARGO_BUILD_RUSTC", rustc.to_owned());
                }
                environment.extend(crate::offline::registry_environment(packages.as_deref(), &self.host.root, &self.host.tools.python, port));
            }
            // pip and npm read only the wheelhouse and a clone of the npm cache (crate::offline).
            (None, Some(packages)) => environment.extend(crate::offline::environment(packages, &self.host.root, &self.host.tools.python)),
            (None, None) => {}
        }
        if let Some(path) = path.filter(|p| !p.is_empty()) {
            // A venv or node packages the job installed in build/ come first (`pip`, `pytest`, `tsc`).
            let prefix = if crate::toolchains::offline_packages().is_some() { crate::offline::shell_path_prefix(&self.host.root) } else { String::new() };
            set(&mut environment, "PATH", format!("{prefix}{path}"));
            set(
                &mut environment,
                "TMPPREFIX",
                temporary.join("zsh").as_string(),
            );
        }
        if let Some(sdk) = self.sdk.as_deref().filter(|s| !s.is_empty()) {
            set(&mut environment, "SDKROOT", sdk.to_owned());
        }
        if !test_ports.is_empty() {
            set(
                &mut environment,
                TEST_PORTS_ENV,
                test_ports
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        if !test_ports.is_empty() && leased_listen {
            // A node server that asks for any free port (`listen(0)`, supertest) gets a leased one:
            // the sandbox lets it listen only there (collaudo 2026-11-26: EPERM). The preload lives
            // in the run's private folder and is read by every node the run starts.
            let preload = private.join("earendel-leased-ports.cjs").as_string();
            std::fs::write(&preload, LEASED_PORTS_PRELOAD)?;
            let quoted = preload.replace('\\', "\\\\").replace('"', "\\\"");
            set(&mut environment, "NODE_OPTIONS", format!("--require \"{quoted}\""));
        }
        if let Some(clang) = self.host.tools.clang.as_deref().filter(|c| !c.is_empty()) {
            let architecture = if self.arm64 { "AARCH64" } else { "X86_64" };
            set(
                &mut environment,
                &format!("CARGO_TARGET_{architecture}_APPLE_DARWIN_LINKER"),
                clang.to_owned(),
            );
        }
        Ok(environment)
    }

    /// `Workspace._sweep(programs)` for this workspace.
    pub fn sweep(&self, programs: &BTreeSet<String>) -> Vec<i32> {
        sweep::sweep(&self.host.root, &self.host.tools, programs)
    }

    /// `Workspace._execute(...)`.
    pub fn execute(&self, mut request: Request<'_>) -> Result<Outcome, ExecError> {
        UNAVAILABLE.with(|cause| cause.borrow_mut().take());
        let stopped = |request: &Request<'_>| request.cancel.iter().any(Event::is_set);
        if stopped(&request) {
            return Ok(Outcome {
                cancelled: true,
                ..Outcome::default()
            });
        }
        let relative = format!(".earendel/policy-{}", uuid4_hex());
        self.root
            .atomic(&relative, request.policy.as_bytes(), true, 0o600)
            .map_err(ExecError::Policy)?;
        let policy_path = self.root.path().join(&relative);
        let result = self.run(&mut request, &policy_path);
        if let Some(live) = &request.live {
            let mut live = live.lock().unwrap_or_else(|e| e.into_inner());
            live.process_group = None;
            live.close_input();
        }
        let result = result.map(|mut outcome| {
            if stopped(&request) {
                outcome.ok = false;
                outcome.cancelled = true;
            }
            outcome
        });
        match std::fs::remove_file(&policy_path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            // Python: only FileNotFoundError is caught; another OSError escapes the finally.
            Err(_) => {}
        }
        result
    }

    fn run(&self, request: &mut Request<'_>, policy_path: &Path) -> Result<Outcome, ExecError> {
        let mut result = Outcome::default();
        let ports: Vec<u16> = request
            .test_ports
            .as_ref()
            .map(|p| p.ports.clone())
            .unwrap_or_default();
        let mut environment =
            match self.environment(&request.private, &ports, request.path.as_deref(), request.leased_listen, request.registries) {
                Ok(environment) => environment,
                Err(error) => return Ok(unavailable(result, format!("environment: {error}"))),
            };
        for (key, value) in &request.probe_env {
            if key.starts_with("EARENDEL_PROBE") {
                set(&mut environment, key, value.clone());
            }
        }
        // Python servers get the same leased-port help as node's preload (audit 2026-11-29).
        if request.leased_listen && !request.open && !ports.is_empty() {
            match leased_python_path(&request.private) {
                Ok(path) => set(&mut environment, "PYTHONPATH", path),
                Err(error) => return Ok(unavailable(result, format!("python ports: {error}"))),
            }
        }
        if let Some(config) = &request.cargo_config {
            if let Err(error) = write_cargo_config(&environment, config) {
                return Ok(unavailable(result, format!("cargo config: {error}")));
            }
        }
        if request.open {
            // Keep the person's PATH, HOME and tools. Do not lose the private
            // scratch directory already created exclusively by environment().
            environment = crate::terminal::open_environment();
        }
        for (key, value) in &request.env_set {
            set(&mut environment, key, value.clone());
        }
        if let Some(test_ports) = request.test_ports.as_deref_mut() {
            test_ports.hand_over();
        }
        let sandbox_exec = if request.open { "/usr/bin/sandbox-exec".to_owned() } else { self.host.tools.sandbox_exec.clone().unwrap_or_default() };
        // Only the open shell's managed command runners own service groups.
        // Ordinary app launches and checks retain their original lifetime.
        let service = request.open && request.live.is_some() && request.path.is_some();
        let mut argv = if request.open {
            let tmp = format!("{}/", path_text(&request.private.join("tmp")));
            for name in ["TMPDIR", "TMP", "TEMP"] {
                set(&mut environment, name, tmp.clone());
            }
            // Apply to children and project tests too. Never retry unrestricted
            // if the system refuses this policy. Pass the text directly so a
            // process in the workspace cannot replace it before exec.
            let profile = if service {
                request.policy = crate::terminal::open_service_policy(self.root.path(), &request.private);
                request.policy.clone()
            } else {
                crate::terminal::open_scratch_policy(self.root.path())
            };
            vec![sandbox_exec.clone(), "-p".into(), profile]
        } else {
            vec![
                sandbox_exec.clone(),
                "-f".into(),
                policy_path.to_string_lossy().into_owned(),
            ]
        };
        argv.extend(request.argv.iter().cloned());
        let cwd = request
            .cwd
            .clone()
            .unwrap_or_else(|| self.root.path().to_path_buf());
        let marker = policy::policy_marker(&request.policy);
        let prepared = if service {
            let Some(name) = marker.as_deref() else {
                return Ok(unavailable(result, "missing service marker".into()));
            };
            match crate::live::prepare_service(name, &self.host.root) {
                Ok(run) => Some(run),
                Err(error) => return Ok(unavailable(result, format!("service ledger: {error}"))),
            }
        } else {
            None
        };
        let child = match Child::start(&sandbox_exec, &argv, &environment, &cwd, request) {
            Ok(child) => child,
            Err(StartError::Value) => return Err(ExecError::Value),
            Err(StartError::Os(cause)) => return Ok(unavailable(result, cause)),
        };
        let Child {
            pid,
            wake,
            waiter,
            io: drains,
        } = child;
        if let Some(live) = &request.live {
            live.lock().unwrap_or_else(|e| e.into_inner()).process_group = Some(pid.as_raw_nonzero().get());
        }
        // D10 (M1): this run's processes are found by the marker of its profile, whatever group,
        // session or directory they moved to; swept on every way out, before the caller releases
        // test ports or leases.
        // Held until this run ends, so a Quit or the next start after a crash ends it too.
        let _live = if let Some(run) = prepared {
            run.started(pid.as_raw_nonzero().get());
            Some(run)
        } else {
            marker.as_deref().map(|m| crate::live::enter(m, pid.as_raw_nonzero().get(), &self.host.root))
        };
        let sweep_run = || {
            if let Some(marker) = marker.as_deref() {
                sweep::sweep_marker(marker);
            }
        };
        let finish_killed = |drains: Drains, waiter: std::thread::JoinHandle<i32>| {
            // Spawn callbacks and startup setup may fail after the real child exists. Always
            // terminate/reap before releasing policy/capability.
            kill_group(pid);
            let _ = waiter.join();
            sweep_run();
            let _ = drains.collect(Duration::from_secs(DRAIN_SECONDS));
        };
        if let Some(callback) = request.on_spawn.as_mut() {
            match callback(pid.as_raw_nonzero().get()) {
                Ok(()) => {}
                Err(CallbackError::Os(error)) => {
                    finish_killed(drains, waiter);
                    return Ok(unavailable(result, format!("spawn callback: {error}")));
                }
                Err(CallbackError::Other(error)) => {
                    finish_killed(drains, waiter);
                    return Err(ExecError::Callback(error));
                }
            }
        }
        for event in request.cancel.iter().chain(request.abort.iter()) {
            event.watch(&wake);
        }
        // Wait for the direct child's own exit (asyncio Process.wait can await pipe EOF held by
        // descendants), a stop event, or the timeout.
        let deadline = Instant::now().checked_add(
            Duration::try_from_secs_f64(request.timeout.max(0.0)).unwrap_or(Duration::MAX),
        );
        // The idle stop: activity is a byte of output, a change in the CPU time of the run's
        // process group, or a process that joined or left it (a build starting compilers).
        let idle = request.idle_limit.filter(|l| l.is_finite() && *l > 0.0).map(Duration::from_secs_f64);
        let poll = idle.map(|l| (l / 4).clamp(Duration::from_millis(20), Duration::from_secs(5)));
        let raw_pid = pid.as_raw_nonzero().get();
        let run_marker = policy::policy_marker(&request.policy);
        let sample = || (drains.seen(), ffi::group_activity(raw_pid, run_marker.as_deref()));
        let mut last_activity = sample();
        let mut active_at = Instant::now();
        let mut idle_stopped = false;
        let summary_quiet = request.summary_stop.filter(|l| l.is_finite() && *l > 0.0).map(Duration::from_secs_f64);
        let mut summary_stopped = None;
        let (exited, cancelled, aborted) = {
            let mut state = wake.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                let cancelled = request.cancel.iter().any(Event::is_set);
                let aborted = request.abort.as_ref().is_some_and(Event::is_set);
                if state.exited.is_some() || cancelled || aborted {
                    break (state.exited.is_some(), cancelled, aborted);
                }
                let now = Instant::now();
                if let Some(limit) = idle.filter(|_| !request.idle_lifted.as_ref().is_some_and(Event::is_set)) {
                    let activity = sample();
                    // Processes that cannot be looked at count as working: only a run seen idle is stopped.
                    if activity.1.is_none() || activity != last_activity {
                        last_activity = activity;
                        active_at = now;
                    } else if now.duration_since(active_at) >= limit {
                        idle_stopped = true;
                        break (false, false, false);
                    } else if summary_quiet.is_some_and(|quiet| now.duration_since(active_at) >= quiet) {
                        // A test run whose summary is out and which then sits still: its work is done.
                        if let Some(failed) = final_test_summary(&drains.tail()) {
                            summary_stopped = Some(failed);
                            break (false, false, false);
                        }
                    }
                }
                let remaining = match deadline {
                    Some(deadline) if deadline <= now => break (false, false, false),
                    Some(deadline) => deadline - now,
                    None => Duration::from_secs(3600),
                };
                let remaining = poll.map_or(remaining, |p| remaining.min(p));
                state = wake
                    .signal
                    .wait_timeout(state, remaining)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        };
        if aborted {
            finish_killed(drains, waiter);
            return Err(ExecError::Aborted);
        }
        result.cancelled = cancelled;
        result.timed_out = !exited && !cancelled;
        // Kill descendants too even if the direct process exited normally.
        if let Err(error) = kill_group_after_exit(pid) {
            // Python: an OSError other than ProcessLookupError leaves the try with the flags set.
            let members = ffi::group_members(pid.as_raw_nonzero().get());
            let alive: Option<Vec<(i32, bool)>> = members.map(|m| {
                m.into_iter()
                    .map(|p| {
                        (
                            p,
                            Pid::from_raw(p)
                                .is_some_and(|p| rustix::process::test_kill_process(p).is_ok()),
                        )
                    })
                    .collect()
            });
            finish_killed(drains, waiter);
            return Ok(unavailable(
                result,
                format!("killpg after exit: {error}; group members (pid, signalable) {alive:?}"),
            ));
        }
        let code = waiter.join().unwrap_or(-libc::SIGKILL);
        sweep_run();
        // Not the processes of the other runs in this project: a command beside this one, or a
        // person's fenced terminal (crate::fenced_shell), which live holds.
        let spare = || -> Vec<String> {
            let own = marker.clone().unwrap_or_default();
            let others = request.spare.as_ref().map(|spare| spare()).unwrap_or_default();
            others.into_iter().chain(crate::live::markers_in(&self.host.root)).filter(|m| *m != own).collect()
        };
        match &request.sweep {
            Sweep::No => {}
            // A child that left the group still holds the output pipes: kill it before reading
            // to EOF, and never wait on output for long after the program ended.
            Sweep::Homes => {
                sweep::sweep_sparing(&self.host.root, &self.host.tools, &BTreeSet::new(), &spare());
            }
            Sweep::Programs(programs) if programs.is_empty() => {}
            Sweep::Programs(programs) => {
                sweep::sweep_sparing(&self.host.root, &self.host.tools, programs, &spare());
            }
        }
        let (stdout, stderr) = drains.collect(Duration::from_secs(DRAIN_SECONDS));
        if stdout.is_none() || stderr.is_none() {
            result.reason = Some("output_held_by_child");
        }
        result.stdout = stdout.unwrap_or_default();
        result.stderr = stderr.unwrap_or_default();
        if idle_stopped {
            result.reason = Some(IDLE_STOPPED);
        }
        if summary_stopped.is_some() {
            result.reason = Some(STOPPED_AFTER_SUMMARY);
            if !result.stderr.is_empty() && !result.stderr.ends_with('\n') {
                result.stderr.push('\n');
            }
            result.stderr.push_str(AFTER_SUMMARY_NOTE);
            result.stderr.push('\n');
        }
        if let Some(note) = (!request.open).then(|| limit_note(code, cpu_limit(request.timeout), request.file_limit, shell_line(&request.argv), &result.stderr)).flatten() {
            if !result.stderr.is_empty() && !result.stderr.ends_with('\n') {
                result.stderr.push('\n');
            }
            result.stderr.push_str(&note);
            result.stderr.push('\n');
        }
        result.exit_code = Some(code);
        result.ok = code == 0
            && !result.cancelled
            && !result.timed_out
            && result.reason != Some("output_held_by_child");
        // Stopped after its summary: the summary is the verdict, not the signal that ended it.
        if let Some(failed) = summary_stopped {
            result.ok = !failed && !result.cancelled;
            result.timed_out = false;
        }
        Ok(result)
    }
}

thread_local! {
    static UNAVAILABLE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Why the last `execute` on this thread answered `process_unavailable` (the stage and the OS
/// error), for logs and tests; None when it did not. Python reports only the reason; the cause is
/// what the security review's L5 needed to find (D10).
pub fn unavailable_cause() -> Option<String> {
    UNAVAILABLE.with(|cause| cause.borrow().clone())
}

fn unavailable(result: Outcome, cause: String) -> Outcome {
    UNAVAILABLE.with(|slot| *slot.borrow_mut() = Some(cause));
    Outcome {
        reason: Some("process_unavailable"),
        ..result
    }
}

/// Variables of the host process an open command does not get: the host's own settings and
/// anything named like a credential (the app's keys are not the person's shell's).
pub fn open_env_withheld(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.starts_with("EARENDEL_") || ["_API_KEY", "_TOKEN", "_SECRET", "_PASSWORD"].iter().any(|end| upper.ends_with(end))
}

/// Cargo's settings of a fenced run, in its own `CARGO_HOME` (none named: nothing to write).
pub(crate) fn write_cargo_config(environment: &[(String, String)], config: &str) -> io::Result<()> {
    match environment.iter().find(|(k, _)| k == "CARGO_HOME") {
        Some((_, home)) => mkdir_private(Path::new(home)).and_then(|()| std::fs::write(Path::new(home).join("config.toml"), config)),
        None => Ok(()),
    }
}

pub(crate) fn set(environment: &mut Vec<(String, String)>, key: &str, value: String) {
    match environment.iter_mut().find(|(k, _)| k == key) {
        Some(entry) => entry.1 = value,
        None => environment.push((key.to_owned(), value)),
    }
}

/// `os.killpg(pid, SIGKILL)` ignoring ProcessLookupError, after the direct child may have been
/// reaped. Measured on macOS 27 (about 1 in 500 runs with 4 concurrent spawners, load ~350):
/// right after the leader is reaped, killpg fails with EPERM for a while before it turns into
/// ESRCH. Python polls the exit every 20 ms and so usually kills after that window, and treats a
/// PermissionError as `process_unavailable`.
///
/// D10 (security review L5): under load (4 parallel fd_leak runs, load ~190-240, 2026-10-25) the
/// window outlasted a 250 ms retry 15 times in 8 runs (every run failed), and each time libproc
/// listed no member at all in the group (`proc_listpgrppids` empty): the kernel's group outlives its last member.
///
/// Main `8f4cef51` (`_kill_group`, 2026-10-27): Darwin also answers EPERM while the group holds
/// only zombies, and Python now treats every EPERM like ESRCH: the members descend from the host's
/// own child under the same user, so EPERM means none is left to signal. Rust follows. The 250 ms
/// retry for a group that still listed a member made a finished command `process_unavailable`
/// under load. The run marker sweep runs after this either way.
fn kill_group_after_exit(pid: Pid) -> Result<(), Errno> {
    killpg_outcome(rustix::process::kill_process_group(pid, Signal::KILL))
}

/// The meaning of `killpg`'s answer for a group the host is ending: done unless it is neither
/// success, ESRCH nor EPERM (Python's `_kill_group`).
fn killpg_outcome(answer: Result<(), Errno>) -> Result<(), Errno> {
    match answer {
        Ok(()) | Err(Errno::SRCH) | Err(Errno::PERM) => Ok(()),
        Err(error) => Err(error),
    }
}

fn kill_group(pid: Pid) {
    let _ = rustix::process::kill_process_group(pid, Signal::KILL);
}

/// The run's RLIMIT_CPU: a backstop, not a second wall limit. It counts the CPU time of every
/// thread, so it is the wall limit times the cores, plus 2 s; the wall timer and the group kill
/// end a run at its time limit (audit 2026-11-29: at the wall limit + 2 s, a correct program on
/// eight cores died with -24 in a few seconds).
/// A run with no wall limit (an infinite timeout) has no CPU limit either: it is unlimited
/// (review 2026-11-29: an infinite timeout gave cores + 2 seconds, which killed a working program).
pub fn cpu_limit(timeout: f64) -> u64 {
    if timeout.is_infinite() && timeout > 0.0 {
        return libc::RLIM_INFINITY;
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as u64;
    let seconds = if timeout.is_finite() { (timeout.ceil() as i64).max(1) as u64 } else { 1 };
    seconds.saturating_mul(cores).saturating_add(2).min(libc::RLIM_INFINITY)
}

/// One line for the model when a limit of ours ended the program: SIGXCPU and SIGXFSZ otherwise
/// show only as a negative exit code and empty output. A shell line (`shell`) reports a command it
/// ran that the signal ended as 128 + the signal (152, 153): there the note says what that code
/// usually means, since a program may also exit with it on its own.
/// Python ignores SIGXFSZ, so its write fails with EFBIG instead («OSError: [Errno 27] File too large»,
/// audit 2026-11-29: the limit was then never named): that is said too.
fn limit_note(code: i32, cpu: u64, file_limit: u64, shell: bool, stderr: &str) -> Option<String> {
    let size = || if file_limit >= 1 << 20 { format!("{} MB", file_limit >> 20) } else { format!("{file_limit} bytes") };
    if code != 0 && file_limit < libc::RLIM_INFINITY && (stderr.contains("File too large") || stderr.contains("EFBIG")) {
        return Some(format!("Earendel stopped a write of this program: a file may hold at most {} here (the file-size limit). Write smaller files, or split the data into several.", size()));
    }
    if code == -libc::SIGXCPU {
        Some(format!("Earendel stopped this program: it used its CPU-time limit of {cpu} seconds (all threads together). Make one run do less work, or check for a loop that never ends."))
    } else if code == -libc::SIGXFSZ {
        Some(format!("Earendel stopped this program: it wrote a file larger than the file-size limit of {}. Write smaller files.", size()))
    } else if shell && code == 128 + libc::SIGXCPU {
        Some(format!("Exit code {code} usually means Earendel stopped a command in this line: it used its CPU-time limit of {cpu} seconds (all threads together). Make one run do less work, or check for a loop that never ends."))
    } else if shell && code == 128 + libc::SIGXFSZ {
        Some(format!("Exit code {code} usually means Earendel stopped a command in this line: it wrote a file larger than the file-size limit of {}. Write smaller files.", size()))
    } else {
        None
    }
}

/// A shell line (`/bin/zsh --emulate sh … -c line`, or any `…sh -c`): its exit code for a command
/// a signal ended is 128 + the signal.
fn shell_line(argv: &[String]) -> bool {
    argv.first().is_some_and(|program| program.rsplit('/').next().is_some_and(|name| name.ends_with("sh"))) && argv.iter().any(|a| a == "-c")
}

/// `process.returncode` from a wait status: the exit code, or minus the terminating signal.
fn return_code(status: rustix::process::WaitStatus) -> i32 {
    status
        .exit_status()
        .or_else(|| status.terminating_signal().map(|s| -s))
        .unwrap_or(-1)
}

// ---------------------------------------------------------------------------------------------
// The child and its I/O

enum StartError {
    Value,
    /// The stage and the error, for [`unavailable_cause`].
    Os(String),
}

struct Child {
    pid: Pid,
    wake: Arc<Wake>,
    waiter: std::thread::JoinHandle<i32>,
    io: Drains,
}

fn cloexec_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (reader, writer) = rustix::pipe::pipe()?;
    rustix::io::fcntl_setfd(&reader, rustix::io::FdFlags::CLOEXEC)?;
    rustix::io::fcntl_setfd(&writer, rustix::io::FdFlags::CLOEXEC)?;
    Ok((reader, writer))
}

impl Child {
    fn start(
        program: &str,
        argv: &[String],
        environment: &[(String, String)],
        cwd: &Path,
        request: &Request<'_>,
    ) -> Result<Child, StartError> {
        let c = |text: &str| CString::new(text).map_err(|_| StartError::Value);
        let args: Vec<CString> = argv.iter().map(|a| c(a)).collect::<Result<_, _>>()?;
        let envp: Vec<CString> = environment
            .iter()
            .map(|(k, v)| c(&format!("{k}={v}")))
            .collect::<Result<_, _>>()?;
        let path = c(program)?;
        let directory = CString::new(cwd.as_os_str().as_bytes()).map_err(|_| StartError::Value)?;
        let os = |error: io::Error| StartError::Os(format!("start: {error}"));
        let (out_r, out_w) = cloexec_pipe().map_err(os)?;
        let (err_r, err_w) = cloexec_pipe().map_err(os)?;
        let (wake_r, wake_w) = cloexec_pipe().map_err(os)?;
        let interactive = request.live.as_ref().filter(|live| {
            request.open && request.stdin.is_none() && live.lock().unwrap_or_else(|e| e.into_inner()).input_requested
        });
        let input = if request.stdin.is_some() || interactive.is_some() {
            let (in_r, in_w) = cloexec_pipe().map_err(os)?;
            ffi::no_sigpipe(in_w.as_fd()).map_err(os)?;
            rustix::fs::fcntl_setfl(&in_w, rustix::fs::OFlags::NONBLOCK)
                .map_err(|e| os(e.into()))?;
            Some((in_r, in_w))
        } else {
            None
        };
        let cpu = cpu_limit(request.timeout);
        let spawned = ffi::spawn(&ffi::Spawn {
            path: &path,
            argv: &args,
            envp: &envp,
            cwd: Some(&directory),
            stdin: match &input {
                Some((in_r, _)) => ffi::Stdin::Fd(in_r.as_fd()),
                None => ffi::Stdin::DevNull,
            },
            stdout: out_w.as_fd(),
            stderr: err_w.as_fd(),
            inherit: &request.inherited_fds,
            new_session: true,
            // The open terminal is the person's own: no file size, descriptor or CPU limit of ours
            // (a download or an install would stop at 64 MB); the run's time limit still ends it.
            limits: (!request.open).then_some(ffi::Limits {
                core: 0,
                file_size: request.file_limit,
                open_files: 256,
                cpu_seconds: cpu,
            }),
        });
        let raw = spawned.map_err(os)?;
        drop(out_w);
        drop(err_w);
        let input = input.and_then(|(in_r, in_w)| {
            drop(in_r);
            if let Some(live) = interactive {
                let mut live = live.lock().unwrap_or_else(|e| e.into_inner());
                if live.input_requested {
                    live.input = Some(in_w);
                }
                None
            } else {
                request.stdin.clone().map(|bytes| (in_w, bytes))
            }
        });
        let pid = Pid::from_raw(raw).ok_or_else(|| StartError::Os("start: pid 0".into()))?;
        let wake = Arc::new(Wake::default());
        let io = match Drains::start(out_r, err_r, input, wake_r, wake_w, request.live.clone()) {
            Ok(io) => io,
            Err(error) => {
                kill_group(pid);
                reap(pid);
                return Err(StartError::Os(format!("output thread: {error}")));
            }
        };
        let notify = wake.clone();
        let waiter = std::thread::Builder::new()
            .name("earendel-exec-wait".into())
            .spawn(move || {
                let code = reap(pid);
                notify
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .exited = Some(code);
                notify.signal.notify_all();
                code
            });
        match waiter {
            Ok(waiter) => Ok(Child {
                pid,
                wake,
                waiter,
                io,
            }),
            Err(error) => {
                kill_group(pid);
                reap(pid);
                let _ = io.collect(Duration::from_secs(DRAIN_SECONDS));
                Err(StartError::Os(format!("wait thread: {error}")))
            }
        }
    }
}

/// Block until `pid` is reaped; its return code.
fn reap(pid: Pid) -> i32 {
    loop {
        match rustix::process::waitpid(Some(pid), WaitOptions::empty()) {
            Ok(Some((_, status))) => return return_code(status),
            Ok(None) => continue,
            Err(Errno::INTR) => continue,
            Err(_) => return -libc::SIGKILL,
        }
    }
}

/// The I/O thread: stdout and stderr read to EOF into [`Capture`]s, stdin fed (and then closed),
/// until both outputs end or the wake pipe says stop.
struct Drains {
    thread: std::thread::JoinHandle<(Option<String>, Option<String>)>,
    done: mpsc::Receiver<()>,
    wake: OwnedFd,
    /// Every byte read from stdout and stderr so far (the idle stop's output activity).
    seen: Arc<std::sync::atomic::AtomicUsize>,
    /// The last bytes of output, both streams in the order read (the stop after a test summary).
    recent: Arc<Mutex<Vec<u8>>>,
}

impl Drains {
    fn start(
        out_r: OwnedFd,
        err_r: OwnedFd,
        input: Option<(OwnedFd, Vec<u8>)>,
        wake_r: OwnedFd,
        wake_w: OwnedFd,
        live: Option<LiveOutput>,
    ) -> io::Result<Drains> {
        let (sender, done) = mpsc::channel();
        let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = seen.clone();
        let recent = Arc::new(Mutex::new(Vec::new()));
        let kept = recent.clone();
        let thread = std::thread::Builder::new()
            .name("earendel-exec-io".into())
            .spawn(move || {
                let result = pump(out_r, err_r, input, wake_r, live, &counter, &kept);
                let _ = sender.send(());
                result
            })?;
        Ok(Drains {
            thread,
            done,
            wake: wake_w,
            seen,
            recent,
        })
    }

    /// The last output read, as text.
    fn tail(&self) -> String {
        String::from_utf8_lossy(&self.recent.lock().unwrap_or_else(|e| e.into_inner())).into_owned()
    }

    /// The bytes of output read so far.
    fn seen(&self) -> usize {
        self.seen.load(Ordering::SeqCst)
    }

    /// `asyncio.wait(drains, timeout)`: each stream's text when it reached EOF in time.
    fn collect(self, timeout: Duration) -> (Option<String>, Option<String>) {
        if self.done.recv_timeout(timeout).is_err() {
            let _ = rustix::io::write(&self.wake, b"x");
        }
        self.thread.join().unwrap_or((None, None))
    }
}

fn pump(
    out_r: OwnedFd,
    err_r: OwnedFd,
    input: Option<(OwnedFd, Vec<u8>)>,
    wake_r: OwnedFd,
    live: Option<LiveOutput>,
    seen: &std::sync::atomic::AtomicUsize,
    recent: &Mutex<Vec<u8>>,
) -> (Option<String>, Option<String>) {
    let mut outputs = [
        (Some(out_r), Capture::default()),
        (Some(err_r), Capture::default()),
    ];
    let (mut writer, payload) = match input {
        Some((fd, bytes)) => (Some(fd), bytes),
        None => (None, Vec::new()),
    };
    let mut written = 0usize;
    if writer.is_some() && payload.is_empty() {
        writer = None;
    }
    let mut buffer = vec![0u8; 8192];
    loop {
        if outputs.iter().all(|(fd, _)| fd.is_none()) {
            break;
        }
        // Slots: wake, stdout, stderr, stdin (those still open).
        let mut kinds: Vec<usize> = vec![0];
        let mut fds: Vec<PollFd<'_>> = vec![PollFd::new(&wake_r, PollFlags::IN)];
        for (index, (fd, _)) in outputs.iter().enumerate() {
            if let Some(fd) = fd {
                kinds.push(1 + index);
                fds.push(PollFd::new(fd, PollFlags::IN));
            }
        }
        if let Some(fd) = &writer {
            kinds.push(3);
            fds.push(PollFd::new(fd, PollFlags::OUT));
        }
        match rustix::event::poll(&mut fds, None) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(_) => break,
        }
        let ready: Vec<(usize, PollFlags)> = kinds
            .iter()
            .copied()
            .zip(fds.iter().map(PollFd::revents))
            .filter(|(_, r)| !r.is_empty())
            .collect();
        drop(fds);
        let mut stop = false;
        for (kind, _revents) in ready {
            match kind {
                0 => stop = true,
                1 | 2 => {
                    let (fd, capture) = &mut outputs[kind - 1];
                    let Some(open) = fd.as_ref() else { continue };
                    match rustix::io::read(open, &mut buffer) {
                        Ok(0) => *fd = None,
                        Ok(n) => {
                            seen.fetch_add(n, Ordering::SeqCst);
                            capture.push(&buffer[..n]);
                            {
                                let mut kept = recent.lock().unwrap_or_else(|e| e.into_inner());
                                kept.extend_from_slice(&buffer[..n]);
                                let excess = kept.len().saturating_sub(16 * 1024);
                                kept.drain(..excess);
                            }
                            if let Some(live) = &live {
                                live.lock().unwrap_or_else(|e| e.into_inner()).push(&buffer[..n]);
                            }
                        }
                        Err(Errno::INTR) | Err(Errno::AGAIN) => {}
                        Err(_) => *fd = None,
                    }
                }
                _ => {
                    let Some(open) = writer.as_ref() else {
                        continue;
                    };
                    match rustix::io::write(open, &payload[written..]) {
                        Ok(n) => {
                            written += n;
                            if written >= payload.len() {
                                writer = None;
                            }
                        }
                        Err(Errno::INTR) | Err(Errno::AGAIN) => {}
                        // BrokenPipeError, ConnectionResetError: stop feeding.
                        Err(_) => writer = None,
                    }
                }
            }
        }
        if stop {
            break;
        }
    }
    let [(out_fd, out), (err_fd, err)] = outputs;
    (
        out_fd.is_none().then(|| out.text()),
        err_fd.is_none().then(|| err.text()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review 2026-11-29: the CPU-limit note had no test that ran (the integration test ends at the
    /// wall timer now). A direct child ended by SIGXCPU or SIGXFSZ gets a note; a shell line
    /// reports 152 or 153 for a command it ran, and gets a note that says what that code means;
    /// any other code, and 152 from a program run directly, gets none.
    #[test]
    fn a_limit_that_stops_a_program_is_named() {
        let cpu = limit_note(-libc::SIGXCPU, 10, 1 << 26, false, "").unwrap();
        assert!(cpu.contains("CPU-time limit of 10 seconds"), "{cpu}");
        let size = limit_note(-libc::SIGXFSZ, 10, 1 << 26, false, "").unwrap();
        assert!(size.contains("file-size limit of 64 MB"), "{size}");
        assert_eq!(limit_note(0, 10, 1 << 26, false, ""), None);
        assert_eq!(limit_note(1, 10, 1 << 26, true, ""), None);
        let shell_cpu = limit_note(128 + libc::SIGXCPU, 10, 1 << 26, true, "").unwrap();
        assert!(shell_cpu.contains("152") && shell_cpu.contains("CPU-time limit of 10 seconds"), "{shell_cpu}");
        let shell_size = limit_note(128 + libc::SIGXFSZ, 10, 1000, true, "").unwrap();
        assert!(shell_size.contains("153") && shell_size.contains("1000 bytes"), "{shell_size}");
        assert_eq!(limit_note(128 + libc::SIGXCPU, 10, 1 << 26, false, ""), None, "a program's own exit code");
        // Audit 2026-11-29: Python ignores SIGXFSZ, so its write fails with EFBIG and exits 1.
        let efbig = limit_note(1, 10, 1 << 26, false, "OSError: [Errno 27] File too large\n").unwrap();
        assert!(efbig.contains("at most 64 MB") && efbig.contains("file-size limit"), "{efbig}");
        assert_eq!(limit_note(1, 10, libc::RLIM_INFINITY, false, "File too large"), None, "no limit of ours, no note");
        let line = |a: &[&str]| shell_line(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(line(&["/bin/zsh", "--emulate", "sh", "--no-rcs", "-c", "cd x && python3 y.py"]));
        assert!(!line(&["python3", "-c", "print(1)"]));
        assert!(!line(&["/usr/bin/python3", "main.py"]));
    }

    /// test_developer_workspace (main 8f4cef51): EPERM from killpg on a finished group (empty, or
    /// only zombies) is not a failure; anything else still is.
    #[test]
    fn killpg_eperm_on_a_finished_group_is_done() {
        assert_eq!(killpg_outcome(Ok(())), Ok(()));
        assert_eq!(killpg_outcome(Err(Errno::SRCH)), Ok(()));
        assert_eq!(killpg_outcome(Err(Errno::PERM)), Ok(()));
        assert_eq!(killpg_outcome(Err(Errno::INVAL)), Err(Errno::INVAL));
    }

    /// tests/test_developer_workspace.py (same name), with real processes: a holder leads a new
    /// group, starts a child that exits, keeps it unreaped (a zombie) and moves itself back to this
    /// process's group, so the zombie is the group's only member. Darwin answers killpg there with
    /// EPERM; the host's final killpg treats that group, and a group that does not exist, as done.
    #[test]
    fn test_a_group_left_with_only_zombies_is_already_gone() {
        use std::io::BufRead;
        use std::os::unix::process::CommandExt;
        let home = rustix::process::getpgrp();
        let mut holder = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "exec::tests::zombie_group_holder",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(HOLDER_ENV, home.as_raw_nonzero().to_string())
            .process_group(0)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(holder.stdout.take().unwrap()).lines();
        let ready =
            lines.any(|line| line.is_ok_and(|l| l.trim_end().ends_with("zombie-group-ready")));
        let group = Pid::from_raw(holder.id() as i32).unwrap();
        let outcome = std::panic::catch_unwind(|| {
            assert!(ready, "the holder did not make its zombie group");
            // The holder left the group, and the group still exists with only the zombie in it:
            // the platform answers EPERM, the behaviour this guards against. Were the holder (or
            // any live member) still in it, killpg would succeed and prove nothing.
            assert_eq!(rustix::process::getpgid(Some(group)), Ok(home));
            #[cfg(target_os = "macos")]
            assert_eq!(
                rustix::process::kill_process_group(group, Signal::KILL),
                Err(Errno::PERM)
            );
            assert_eq!(kill_group_after_exit(group), Ok(()));
            // no such group: also nothing to do
            assert_eq!(
                kill_group_after_exit(Pid::from_raw((1 << 22) + 12345).unwrap()),
                Ok(())
            );
        });
        drop(holder.stdin.take());
        let status = holder.wait().unwrap();
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
        assert!(status.success(), "holder {status:?}");
    }

    const HOLDER_ENV: &str = "EARENDEL_ZOMBIE_GROUP_HOME";

    /// The holder process of the test above (this test binary started again); without its
    /// environment variable it does nothing.
    #[test]
    #[ignore = "helper process of test_a_group_left_with_only_zombies_is_already_gone"]
    fn zombie_group_holder() {
        use rustix::process::{waitid, WaitId, WaitIdOptions};
        use std::io::{Read, Write};
        let Ok(home) = std::env::var(HOLDER_ENV) else {
            return;
        };
        let home = Pid::from_raw(home.parse().unwrap()).unwrap();
        // in this process's own new group (process_group(0) above)
        let child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let child = Pid::from_raw(child.id() as i32).unwrap();
        // it has exited but stays unreaped: a zombie
        waitid(
            WaitId::Pid(child),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
        )
        .unwrap()
        .unwrap();
        // leave the group: only the zombie remains in it
        rustix::process::setpgid(None, Some(home)).unwrap();
        let mut out = std::io::stdout();
        writeln!(out, "zombie-group-ready").unwrap();
        out.flush().unwrap();
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
    }

    fn capture(bytes: &[u8], chunk: usize) -> String {
        let mut c = Capture::default();
        for piece in bytes.chunks(chunk.max(1)) {
            c.push(piece);
        }
        c.text()
    }

    #[test]
    fn small_output_is_returned_whole() {
        assert_eq!(capture(b"hello\xffworld", 3), "hello\u{fffd}world");
        assert_eq!(capture(b"", 8192), "");
    }

    #[test]
    fn chunking_does_not_change_the_text() {
        let payload: Vec<u8> = (0..100_000u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
            .collect();
        let whole = capture(&payload, 8192);
        for chunk in [1, 7, 4096, 16384, 65536] {
            assert_eq!(capture(&payload, chunk), whole, "chunk {chunk}");
        }
        assert!(whole.len() <= MAX_OUTPUT_BYTES);
    }

    #[test]
    fn large_output_keeps_both_ends_and_counts_the_rest() {
        let payload = format!("FIRST\n{}\nLAST", "x".repeat(100_000));
        let text = capture(payload.as_bytes(), 8192);
        assert!(text.starts_with("FIRST\n") && text.ends_with("\nLAST"));
        assert!(text.len() <= MAX_OUTPUT_BYTES);
        let marker = text.find("\n[... ").unwrap();
        let end = text[marker..].find(" bytes omitted ...]\n").unwrap() + marker;
        let omitted: usize = text[marker + 6..end].parse().unwrap();
        let retained = text.len() - (end + " bytes omitted ...]\n".len() - marker);
        assert_eq!(payload.len(), retained + omitted);
    }

    #[test]
    fn events_wake_watchers() {
        let event = Event::new();
        let wake = Arc::new(Wake::default());
        event.watch(&wake);
        assert!(!event.is_set());
        event.set();
        assert!(event.is_set());
    }
}
