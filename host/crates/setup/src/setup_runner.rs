//! Port of `scripts/setup-runner.py`: own setup, stream progress and export diagnostics
//! automatically on failure.
//!
//! Runs `/bin/bash <script> [args]` in a new session with stdout and stderr on one pipe, turns
//! its `EARENDEL_STAGE`/`EARENDEL_FAILURE`/`EARENDEL_MODEL`/`EARENDEL_SETUP` lines into
//! `EARENDEL_SETUP` events, passes `EARENDEL_DOCKER_CHATS` lines as they are, every other line
//! into `EARENDEL_DETAIL`, emits an
//! `EARENDEL_HEARTBEAT` each second, and on SIGTERM/SIGINT or when its parent goes away stops the
//! whole process group (TERM, then KILL after 3 s) and exits 130.

use crate::py;
use crate::pyjson;
use crate::setup_diagnostics::{redact, Diagnostics};
use crate::spawn;
use earendel_data::pyjson::Val;
use earendel_host::resident_model::io::{self, PyExc};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static STOPPING: AtomicBool = AtomicBool::new(false);

extern "C" fn stop(_: libc::c_int) {
    STOPPING.store(true, Ordering::SeqCst);
}

/// `emit(prefix, body)`: one line, a closed stdout ignored (BrokenPipeError).
pub fn emit(prefix: &str, body: &Val) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{prefix} {}", py::dumps(body, false, None));
    let _ = out.flush();
}

/// `str.strip()`
fn strip(s: &str) -> &str {
    pycompat::text::strip(s)
}

/// mac-setup.sh's steps, notes and failures without values, and prepare-models' detail: the lines
/// [`shown`] hands to `tr` (their English in earendel-i18n's table).
const SETUP_LINES: [&str; 36] = [
    "Apri la chat prima di installare Arc Heavy.",
    "Aspetto che la chat sia pronta.",
    "Avvio Ollama.",
    "Avvio il motore integrato.",
    "Avvio la chat.",
    "Ciao.",
    "Configuro la chat e verifico i collegamenti.",
    "Controllo questo Mac.",
    "Earendel è già acceso. Apro la chat.",
    "Earendel è pronto.",
    "Earendel, in questa versione, si installa su un Mac.",
    "Email e password sono in questo file:",
    "Ho aperto la chat nel browser. Puoi chiudere questa finestra.",
    "Il modulo risponde, ma la chat o Ollama no. Riprendo i servizi.",
    "Il motore integrato non risponde. Il registro è in Application Support/Earendel/engine.log.",
    "Il motore scelto è Ollama, ma Ollama non è su questo Mac e Earendel non installa Ollama. Togli model-engine.json da Application Support/Earendel per usare il motore integrato.",
    "Il pacchetto di Earendel è incompleto. Scarica di nuovo Earendel.",
    "Il pacchetto di Earendel è incompleto: manca la chat. Scarica di nuovo Earendel.",
    "La chat è pronta.",
    "La configurazione della chat non è completa. Riapri Earendel per riprovare.",
    "Lascia questa finestra aperta.",
    "Manca Python 3. La chat su questo Mac ne ha bisogno.",
    "Manca earendel-host nel pacchetto.",
    "Manca earendel-setup nel pacchetto. Scarica di nuovo Earendel.",
    "Motore dei modelli disponibile.",
    "Preparo Earendel su questo Mac. La prima volta può volerci un po'.",
    "Preparo Light e Medium.",
    "Preparo i modelli di Arc.",
    "Preparo il motore dei modelli.",
    "Preparo la ricerca web.",
    "Questa versione di Earendel richiede un Mac con chip Apple Silicon.",
    "Questa versione richiede macOS 14 o successivo.",
    "Servizi locali disponibili.",
    "Servizi locali nel pacchetto: nessun Docker.",
    "Uso un modello alla volta per contenere la memoria.",
    "La prima preparazione richiede Internet. Il tempo dipende dalla connessione.",
];

/// A line of the setup (mac-setup.sh's steps, notes and failures, prepare-models' «Scarico X…») in
/// the app's language, for the setup log and the window alike (first start 2026-12-01: an English
/// first run logged «Controllo questo Mac.»). A line the table does not know stays as it came.
pub fn shown(line: &str) -> String {
    if !earendel_i18n::english() {
        return line.to_string();
    }
    if let Some(known) = SETUP_LINES.iter().find(|l| **l == line) {
        return earendel_i18n::tr(known).to_string();
    }
    match line.strip_prefix("Scarico ").and_then(|rest| rest.strip_suffix('\u{2026}')) {
        Some(what) => earendel_i18n::trf!("Scarico {}\u{2026}", what),
        None => line.to_string(),
    }
}

struct Runner {
    diagnostics: Diagnostics,
}

impl Runner {
    fn line_received(&mut self, raw: &[u8]) -> Result<(), PyExc> {
        let decoded = String::from_utf8_lossy(raw);
        let line = redact(strip(&decoded));
        if line.is_empty() {
            return Ok(());
        }
        if let Some(rest) = line.strip_prefix("EARENDEL_STAGE\t") {
            let mut parts = rest.splitn(2, '\t');
            let stage = parts.next().unwrap_or("");
            let Some(message) = parts.next() else {
                return Err(PyExc::new("ValueError", "not enough values to unpack (expected 3, got 2)"));
            };
            let body = self.diagnostics.event(&py::dict(vec![("stage", py::s(stage)), ("phase", py::s("active")), ("message", py::s(&shown(message))), ("detail", py::s(""))]))?;
            emit("EARENDEL_SETUP", &body);
        } else if let Some(message) = line.strip_prefix("EARENDEL_FAILURE\t") {
            let stage = self.diagnostics.stage.clone();
            let body = self.diagnostics.event(&py::dict(vec![("stage", stage), ("phase", py::s("error")), ("message", py::s(&shown(message))), ("detail", py::s(""))]))?;
            emit("EARENDEL_SETUP", &body);
        } else if line.starts_with("EARENDEL_MODEL ") || line.starts_with("EARENDEL_SETUP ") {
            let data = line.split_once(' ').map(|(_, d)| d).unwrap_or("");
            match pyjson::loads_str(data) {
                Ok(mut body @ Val::Dict(_)) => {
                    if body.get("stage").is_none() {
                        body.set("stage", py::s("models"));
                    }
                    for key in ["message", "detail"] {
                        if let Some(text) = body.get(key).and_then(|v| v.as_str()).map(str::to_string) {
                            body.set(key, py::s(&shown(&text)));
                        }
                    }
                    let body = self.diagnostics.event(&body)?;
                    emit("EARENDEL_SETUP", &body);
                }
                Ok(_) => {
                    self.diagnostics.event(&py::dict(vec![("kind", py::s("output")), ("text", py::s(&line))]))?;
                }
                Err(e) if e.is("ValueError") || e.kind() == "JSONDecodeError" => {
                    self.diagnostics.event(&py::dict(vec![("kind", py::s("output")), ("text", py::s(&line))]))?;
                }
                Err(e) => return Err(e),
            }
        } else if line.starts_with("EARENDEL_DOCKER_CHATS ") {
            // The app's own line (mac-setup.sh import_docker_chats): to the window as it is.
            self.diagnostics.event(&py::dict(vec![("kind", py::s("output")), ("text", py::s(&line))]))?;
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "{line}");
            let _ = out.flush();
        } else {
            let line = shown(&line);
            self.diagnostics.event(&py::dict(vec![("kind", py::s("output")), ("text", py::s(&line))]))?;
            emit("EARENDEL_DETAIL", &py::dict(vec![("text", py::s(&line))]));
        }
        Ok(())
    }
}

fn killpg(pid: i32, signal: libc::c_int) {
    // SAFETY: plain syscall; ESRCH (already gone) is ignored as ProcessLookupError is.
    unsafe { libc::killpg(pid, signal) };
}

/// `os.killpg(pid, TERM)`, `child.wait(timeout=3)`, then KILL and wait.
fn terminate_group(pid: libc::pid_t) -> i32 {
    killpg(pid, libc::SIGTERM);
    let deadline = io::monotonic() + 3.0;
    loop {
        if let Some(code) = spawn::try_wait(pid) {
            return code;
        }
        if io::monotonic() >= deadline {
            killpg(pid, libc::SIGKILL);
            return spawn::wait(pid);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// `main()`: the exit status (negative for a child killed by a signal, as Python returns it).
/// `<support>/setup-running` holds this runner's pid while it runs (the host's `/system` reads it
/// as `setup_running`); dropped on every way out. A runner killed outright leaves it, and the host
/// then finds no such process.
struct Running(Option<PathBuf>);

impl Running {
    fn start() -> Running {
        let support = ["EARENDEL_SUPPORT_DIR", "EARENDEL_ROOT"]
            .iter()
            .find_map(|v| std::env::var_os(v).filter(|d| !d.is_empty()).map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support/Earendel"));
        let file = support.join("setup-running");
        let written = std::fs::create_dir_all(&support).and_then(|_| std::fs::write(&file, format!("{}\n", std::process::id())));
        Running(written.ok().map(|_| file))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(file) = &self.0 {
            let _ = std::fs::remove_file(file);
        }
    }
}

pub fn main(args: &[String], diagnostics: Diagnostics) -> i32 {
    let _running = Running::start();
    // SAFETY: getppid has no preconditions; signal installs an async-signal-safe handler.
    let parent = unsafe { libc::getppid() };
    unsafe {
        libc::signal(libc::SIGTERM, stop as extern "C" fn(libc::c_int) as libc::sighandler_t);
        libc::signal(libc::SIGINT, stop as extern "C" fn(libc::c_int) as libc::sighandler_t);
    }
    let mut runner = Runner { diagnostics };
    emit(
        "EARENDEL_SESSION",
        &py::dict(vec![("run_id", py::s(&runner.diagnostics.run_id)), ("path", py::s(&runner.diagnostics.directory.to_string_lossy()))]),
    );
    if let Err(e) = runner.diagnostics.event(&py::dict(vec![("kind", py::s("start")), ("stage", py::s("check")), ("phase", py::s("starting"))])) {
        return py::exit_with(&e);
    }
    let mut code = 1;
    let mut child: Option<libc::pid_t> = None;
    let mut reaped = false;
    let outcome = (|| -> Result<(), PyExc> {
        let mut fds = [0i32; 2];
        // SAFETY: pipe fills two descriptors; both get FD_CLOEXEC (only the spawn's dup2 passes
        // the write end on, as stdout and stderr).
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(PyExc::last_os(None));
        }
        for fd in fds {
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
        use std::os::fd::FromRawFd;
        // SAFETY: the descriptors are ours and owned exactly once each.
        let read_end = unsafe { std::fs::File::from_raw_fd(fds[0]) };
        let write_end = unsafe { std::os::fd::OwnedFd::from_raw_fd(fds[1]) };
        let mut argv: Vec<std::ffi::OsString> = vec!["/bin/bash".into()];
        argv.extend(args.iter().map(std::ffi::OsString::from));
        let w = std::os::fd::AsRawFd::as_raw_fd(&write_end);
        let pid = spawn::spawn(&argv, None, [spawn::Stdio::Inherit, spawn::Stdio::Fd(w), spawn::Stdio::Fd(w)], true)?;
        drop(write_end);
        child = Some(pid);
        let fd = std::os::fd::AsRawFd::as_raw_fd(&read_end);
        let mut pending: Vec<u8> = Vec::new();
        let mut tick = 0.0f64;
        let mut open = true;
        let mut buf = vec![0u8; 65536];
        let mut trailing = None;
        loop {
            if STOPPING.load(Ordering::SeqCst) || unsafe { libc::getppid() } != parent {
                if !reaped {
                    terminate_group(pid);
                    reaped = true;
                }
                code = 130;
                break;
            }
            if !reaped {
                if let Some(status) = spawn::try_wait(pid) {
                    reaped = true;
                    code = status;
                    // A descendant may still own this pipe. Preserve what the script already
                    // wrote, without waiting for the descendant to close it or stop writing.
                    let mut bytes: libc::c_int = 0;
                    if open && unsafe { libc::ioctl(fd, libc::FIONREAD, &mut bytes) } < 0 {
                        return Err(PyExc::last_os(None));
                    }
                    trailing = Some(bytes.max(0) as usize);
                }
            }
            if reaped && (!open || trailing == Some(0)) {
                break;
            }
            // A script may close both outputs and keep working. Keep sending heartbeats and
            // checking for cancellation until the script itself exits.
            let mut poll = libc::pollfd { fd: if open { fd } else { -1 }, events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            let ready = unsafe { libc::poll(&mut poll, 1, 200) };
            if ready > 0 {
                // SAFETY: reading into our buffer.
                let want = trailing.unwrap_or(buf.len()).min(buf.len());
                let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), want) };
                if n < 0 {
                    let e = std::io::Error::last_os_error();
                    if e.kind() != std::io::ErrorKind::Interrupted {
                        return Err(PyExc::from_io(&e, None));
                    }
                } else if n == 0 {
                    open = false;
                } else {
                    if let Some(left) = trailing.as_mut() {
                        *left -= n as usize;
                    }
                    pending.extend(buf[..n as usize].iter().map(|b| if *b == b'\r' { b'\n' } else { *b }));
                    while let Some(i) = pending.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = pending.drain(..=i).collect();
                        runner.line_received(&line[..line.len() - 1])?;
                    }
                    if pending.len() > 65536 {
                        let all = std::mem::take(&mut pending);
                        runner.line_received(&all)?;
                    }
                }
            }
            let now = io::monotonic();
            if now - tick >= 1.0 {
                emit(
                    "EARENDEL_HEARTBEAT",
                    &py::dict(vec![
                        ("elapsed_s", Val::int((now - runner.diagnostics.started).round_ties_even() as i64)),
                        ("quiet_s", Val::int((now - runner.diagnostics.last_activity).round_ties_even() as i64)),
                    ]),
                );
                tick = now;
            }
        }
        if !pending.is_empty() {
            let all = std::mem::take(&mut pending);
            runner.line_received(&all)?;
        }
        Ok(())
    })();
    if let Err(error) = outcome {
        code = 1;
        if let (Some(pid), false) = (child, reaped) {
            if spawn::try_wait(pid).is_none() {
                terminate_group(pid);
            }
        }
        if let Err(e) = runner.diagnostics.event(&py::dict(vec![("kind", py::s("error")), ("text", py::s(&error.message))])) {
            return py::exit_with(&e);
        }
    }
    if let Err(e) = runner.diagnostics.event(&py::dict(vec![("kind", py::s("exit")), ("exit_code", Val::int(i64::from(code)))])) {
        return py::exit_with(&e);
    }
    if let Err(e) = runner.diagnostics.finish(code) {
        return py::exit_with(&e);
    }
    if code != 0 {
        let stage = runner.diagnostics.stage.clone();
        let export_dir = std::env::var_os("EARENDEL_DIAGNOSTIC_EXPORT_DIR").map(PathBuf::from);
        match runner.diagnostics.export_failure(export_dir.as_deref()) {
            Ok(archive) => emit(
                "EARENDEL_DIAGNOSTIC",
                &py::dict(vec![
                    ("path", py::s(&archive.to_string_lossy())),
                    ("run_id", py::s(&runner.diagnostics.run_id)),
                    ("stage", stage),
                    ("exit_code", Val::int(i64::from(code))),
                ]),
            ),
            Err(e) if !e.is("OSError") => return py::exit_with(&e),
            Err(_) => emit(
                "EARENDEL_DIAGNOSTIC",
                &py::dict(vec![
                    ("path", py::s(&runner.diagnostics.directory.to_string_lossy())),
                    ("run_id", py::s(&runner.diagnostics.run_id)),
                    ("stage", stage),
                    ("exit_code", Val::int(i64::from(code))),
                    ("uncompressed", Val::Bool(true)),
                ]),
            ),
        }
    }
    code
}

/// `python3 setup-runner.py <script> [args]`
pub fn cli(args: &[String]) -> i32 {
    // The diagnostics it may export (LEGGIMI.txt) follow the app's language (2026-11-29).
    earendel_i18n::install();
    let root = std::env::var_os("EARENDEL_DIAGNOSTIC_ROOT").filter(|v| !v.is_empty()).map(PathBuf::from);
    match Diagnostics::new(root.as_deref()) {
        Ok(d) => main(args, d),
        Err(e) => py::exit_with(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    /// `test_runner_failure_exports_and_streams_heartbeat` / `test_cancel_setup_stops_its_child_processes`
    /// run the real binary (stdout is the protocol); see `tests/runner.rs`.
    /// First start 2026-12-01: an English first run's setup log said «Controllo questo Mac.»,
    /// «Preparo il motore dei modelli.», «Scarico Arc Light…». Every step line follows the app's
    /// language; Italian stays byte for byte.
    #[test]
    fn the_setup_lines_follow_the_app_s_language() {
        let script = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../scripts/mac-setup.sh")).unwrap();
        let steps: Vec<&str> = script.lines().filter_map(|l| l.trim().strip_prefix("phase ")).filter_map(|l| l.split_once(" \"")).map(|(_, m)| m.trim_end_matches('"')).filter(|m| !m.contains('$')).collect();
        assert!(steps.len() >= 8, "{steps:?}");
        earendel_i18n::in_language(true, || {
            for step in &steps {
                assert_ne!(shown(step), *step, "no English for the step «{step}»");
            }
            assert_eq!(shown("Controllo questo Mac."), "Checking this Mac.");
            assert_eq!(shown("Ciao."), "Hello.");
            assert_eq!(shown("Scarico Arc Light\u{2026}"), "Downloading Arc Light\u{2026}");
            assert_eq!(shown("a line no table knows"), "a line no table knows");
        });
        earendel_i18n::in_language(false, || {
            for step in &steps {
                assert_eq!(shown(step), *step);
            }
        });
    }

    #[test]
    fn stage_lines_need_three_fields() {
        let temp = TempDir::new("runner");
        let mut d = Diagnostics::new(Some(temp.path())).unwrap();
        d.services = || Val::Dict(vec![]);
        let mut r = Runner { diagnostics: d };
        assert!(r.line_received(b"EARENDEL_STAGE\tonly").is_err());
        assert!(r.line_received(b"EARENDEL_STAGE\tollama\tPreparo").is_ok());
        assert_eq!(r.diagnostics.stage.as_str(), Some("ollama"));
    }
}
