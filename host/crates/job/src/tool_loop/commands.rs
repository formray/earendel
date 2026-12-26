use super::*;
use super::project_files::workspace_text;
use std::borrow::Cow;

#[derive(Clone, Copy)]
enum RunScope {
    Parent { handover: bool },
    Helper,
}

/// Only process metadata belongs in inventory and wait replies.
fn command_summary(id: u64, result: Option<&Value>) -> Value {
    let mut row = json!({"id": id, "running": result.is_none()});
    if let Some(result) = result {
        if let Some(code) = result["exit_code"].as_i64() {
            row["exit_code"] = json!(code);
        }
        for flag in ["timed_out", "cancelled"] {
            if result[flag] == true {
                row[flag] = json!(true);
            }
        }
    }
    row
}

// A check piped into an output filter can fail while the shell reports success.
// Preserve the observed status. The host cannot know the individual exit codes.
fn note_pipeline_status(command: &str, feedback: &mut Value) {
    if feedback["exit_code"].as_i64() == Some(0) && dt::pipeline_may_hide_status(command) {
        feedback["pipeline_note"] = s("A pipeline can exit 0 even if an earlier stage failed. For a check, run it directly to see its exit code. Output is already shortened.");
    }
}

/// The characters of a command's output a history row keeps for the job card (`stdout_long`).
pub const STDOUT_LONG: usize = 4000;
/// The last lines (and at most this many characters) of a command's stderr a history row keeps (`stderr_tail`).
pub const STDERR_TAIL_LINES: usize = 12;
pub const STDERR_TAIL_CHARS: usize = 2000;

/// The sandbox returns a JSON object with boolean flags and text streams. Older
/// workspace adapters can return Python-tagged values for individual fields.
pub(super) struct WorkspaceReply<'a>(Option<&'a Map<String, Value>>);

impl<'a> WorkspaceReply<'a> {
    pub(super) fn read(value: &'a Value) -> Self {
        Self(py::plain_dict(value))
    }

    pub(super) fn field(&self, key: &str) -> &'a Value {
        self.0.and_then(|m| m.get(key)).unwrap_or(&Value::Null)
    }

    pub(super) fn flag(&self, key: &str) -> bool {
        match self.field(key) {
            Value::Bool(flag) => *flag,
            Value::Null => false,
            Value::String(text) => !text.is_empty(),
            Value::Array(items) => !items.is_empty(),
            legacy => py::truthy(legacy),
        }
    }

    pub(super) fn text(&self, key: &str) -> Cow<'a, str> {
        match self.field(key) {
            Value::String(text) => Cow::Borrowed(text),
            Value::Null => Cow::Borrowed(""),
            legacy => Cow::Owned(py::str_or_empty(legacy)),
        }
    }
}


/// Render one value on a tool’s text interface. Strings stay borrowed and
/// integral JSON numbers retain their exact spelling, including large u64s.
/// Floats and compound or tagged values retain their legacy representation.
pub(super) fn display_text(value: &Value) -> Cow<'_, str> {
    match value {
        Value::String(text) => Cow::Borrowed(text),
        Value::Number(number) if number.is_i64() || number.is_u64() => Cow::Owned(number.to_string()),
        Value::Null => Cow::Borrowed("None"),
        Value::Bool(true) => Cow::Borrowed("True"),
        Value::Bool(false) => Cow::Borrowed("False"),
        legacy => Cow::Owned(py::str_of(legacy)),
    }
}

/// Keep stdin as text until approval. A tagged legacy string is valid input
/// at this point, but its UTF-8 conversion can still fail after approval.
#[derive(Clone, Copy)]
enum CommandInput<'a> {
    Absent,
    Text(&'a str),
    LegacyString(&'a Value),
}

impl<'a> CommandInput<'a> {
    fn parse(value: &'a Value) -> Option<Self> {
        match value {
            Value::Null => Some(Self::Absent),
            Value::String(text) => Some(Self::Text(text)),
            _ if py::is_str(value) => Some(Self::LegacyString(value)),
            _ => None,
        }
    }

    fn bytes(self) -> JR<Option<Cow<'a, [u8]>>> {
        match self {
            Self::Absent => Ok(None),
            Self::Text(text) => Ok(Some(Cow::Borrowed(text.as_bytes()))),
            Self::LegacyString(value) => Ok(Some(Cow::Owned(py::encode(value)?))),
        }
    }
}

/// Standalone service entry points whose normal completion requires someone to stop the server.
/// Shell programs, project-defined scripts, tests and informational invocations keep their caller's wait.
fn starts_dedicated_server(command: &str) -> bool {
    if dt::shell_syntax(command) {
        return false;
    }
    let Ok(args) = pycompat::shlex::split(command, false) else { return false };
    let words: Vec<_> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["python" | "python3", "-m", "http.server", options @ ..] => {
            !options.iter().any(|arg| matches!(*arg, "-h" | "--help"))
        }
        ["php", "-S", address] | ["php", "-S", address, "-t", _] => {
            address.rsplit_once(':').is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok())
        }
        _ => false,
    }
}

/// The ports a run's output names on this Mac: an address (`http://127.0.0.1:8787/`, `localhost:3000`,
/// `0.0.0.0:5000`, `[::1]:8080`, `[::]:80`) or a «port N» phrase («listening on port 3000»). No runtime
/// is named: whether a printed port is the run's own server is decided by [`own_listener`].
pub(crate) fn printed_ports(output: &str) -> BTreeSet<u16> {
    let address = pycompat::pyre!(r"(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]):(\d{2,5})\b", pycompat::re::I);
    let phrase = pycompat::pyre!(r"\bport\s*[:=]?\s*(\d{2,5})\b", pycompat::re::I);
    address.finditer(output).into_iter().chain(phrase.finditer(output))
        .filter_map(|m| m.group(1)?.parse::<u16>().ok())
        .filter(|port| *port > 0)
        .collect()
}

use earendel_sandbox::ports::own_listener;

impl Job {
    /// Generated lines only, before any approval or process launch. Open
    /// keeps the person's tools, PATH and network. Ask still handles allowed
    /// operations that need the person's consent to leave the project.
    fn outside_project(&self, h: &Host<'_>, command: &str) -> JR<bool> {
        let root = self.root_prefix(h)?;
        Ok(earendel_sandbox::command_risk::outside_project(command, std::path::Path::new(&root)))
    }

    /// A recorded run: ['/bin/sh', '-c', line] goes through the shell, anything else is one
    /// program.
    pub async fn run_argv(&self, h: &Host<'_>, argv: &[Value], timeout: Value, stdin: Value) -> JR<Value> {
        if self.outside_project(h, &dt::shown(argv))? {
            return Ok(dt::project_path_refusal());
        }
        if argv.len() == 3 && argv[0].as_str() == Some(dt::SHELL_ARGV[0]) && argv[1].as_str() == Some(dt::SHELL_ARGV[1]) {
            return h.workspace.run_shell(argv[2].clone(), h.cancel.as_value(), timeout, stdin).await;
        }
        h.workspace.run_command(Value::Array(argv.to_vec()), Some(h.cancel.as_value()), timeout, Some(stdin)).await
    }

    /// The run for a command line: one allowlisted program with plain arguments keeps the direct
    /// path (python -I, argument checks); with the shell on, anything else is a shell line,
    /// including what shlex cannot split (a here-document with an apostrophe). ValueError when
    /// neither fits.
    fn command_words(&self, command: &str) -> JR<Vec<String>> {
        let argv = pycompat::shlex::split(command, false).ok();
        let plain = argv.as_ref().is_some_and(|a| !a.is_empty() && (dt::COMMAND_TOOLS.contains(&a[0].as_str()) || a[0] == "build/app"));
        if self.a().shell && !text::strip(command).is_empty() && (argv.is_none() || !plain || dt::shell_syntax(command)) {
            // argv[0] of an empty split raises IndexError in Python; an empty command line never
            // reaches here (strip() is empty).
            if argv.as_ref().is_some_and(|a| a.is_empty()) {
                return Err(JobError::raise("IndexError", "list index out of range"));
            }
            return Ok(vec![dt::SHELL_ARGV[0].into(), dt::SHELL_ARGV[1].into(), command.into()]);
        }
        match argv {
            None => Err(JobError::value(Reason::InvalidCommand.as_str())),
            Some(a) => Ok(a),
        }
    }

    /// Saved commands cross the workspace interface as JSON argument arrays.
    pub fn command_argv(&self, command: &str) -> JR<Vec<Value>> {
        Ok(self.command_words(command)?.into_iter().map(Value::String).collect())
    }

    /// `own`: Arc's own call (a helper's command never moves to the background).
    pub async fn run_command(&self, h: &Host<'_>, command: &str, turn: i64, stdin: &Value, own: bool) -> JR<Value> {
        let scope = if own { RunScope::Parent { handover: true } } else { RunScope::Helper };
        // `cargo build|test|run` is not a program the sandbox starts by name (build 22, m3: exit 127):
        // it runs as the cargo checks, offline on the mirror, and `cargo run` then runs build/app.
        // Where the terminal is a normal one (protected, ask, open) cargo is cargo: no detour.
        if crate::developer_tools::opens_on_screen(command) {
            return Ok(Reason::OpensOnScreen.with_detail(&self.opens_on_screen_detail(h)));
        }
        let strict = h.workspace.terminal() == "strict";
        if let Some((verb, rest)) = cargo_verb(command).filter(|_| strict) {
            if self.outside_project(h, command)? {
                return Ok(dt::project_path_refusal());
            }
            let profile = if verb == "test" { CheckProfile::CargoTest } else { CheckProfile::CargoBuild }.as_str();
            let check = json!({"profile": profile, "path": ""});
            self.progress_event(h, Some("check"), true, vec![("checks_started", self.bump("checks_started"))]);
            let row = self.run_one_check(h, &check, turn, if own { "actor" } else { "helper" }).await?;
            let mut feedback = self.check_feedback(h, &check, &row)?;
            feedback["host_note"] = Value::String(format!("The host ran `{}` as run_check {profile} (offline, crates from the mirror).", command.trim()));
            if verb == "run" && WorkspaceReply::read(&row).flag("ok") {
                let ran = self.run_in_scope(h, &format!("./build/app {rest}").trim().to_string(), turn, stdin, true, scope).await?;
                feedback["run"] = ran;
            }
            return Ok(feedback);
        }
        self.run_in_scope(h, command, turn, stdin, true, scope).await
    }

    /// The open terminal installs as the Mac does; only when an install found no network (the Mac is
    /// offline) is it told of the local copy of common packages, where it is and how npm, pip and cargo
    /// read it (founder decision 2026-11-30). None otherwise, or without the copy.
    pub fn offline_copy_note(&self, h: &Host<'_>, command: &str, output: &str) -> Option<String> {
        let installs = command.split(|c: char| c.is_whitespace() || ";&|()".contains(c)).any(|w| matches!(w.rsplit('/').next().unwrap_or(w), "npm" | "npx" | "pip" | "pip3" | "cargo" | "pnpm" | "yarn") || w == "pip");
        let lower = output.to_lowercase();
        let offline = ["enotfound", "eai_again", "could not resolve host", "couldn't resolve host", "temporary failure in name resolution",
            "nodename nor servname", "failed to establish a new connection", "network is unreachable", "getaddrinfo"].iter().any(|sign| lower.contains(sign));
        if !installs || !offline || !h.workspace.has("commands") {
            return None;
        }
        let facts = h.workspace.commands().ok()?;
        let manifest = std::path::PathBuf::from(facts["mirror_manifest"].as_str()?);
        let root = manifest.parent()?;
        let mut ways = Vec::new();
        // The wheels of the Python this terminal runs (python3 3.12 reads python/cp312).
        let tag = facts["versions"]["python3"].as_str().and_then(|v| v.split_whitespace().last()).and_then(|v| {
            let mut parts = v.split('.');
            Some(format!("cp{}{}", parts.next()?, parts.next()?))
        });
        if let Some(wheels) = tag.map(|tag| root.join("python").join(tag)).filter(|dir| dir.is_dir()) {
            ways.push(format!("pip install --no-index --find-links '{}' NAME", wheels.display()));
        }
        if root.join("npm/cache").is_dir() {
            ways.push(format!("cp -Rc '{}' .npm-copy && npm install --offline --cache .npm-copy NAME", root.join("npm/cache").display()));
        }
        if root.join("cargo/vendor").is_dir() {
            ways.push(format!("cargo build --offline --config 'source.crates-io.replace-with=\"copy\"' --config 'source.copy.directory=\"{}\"'", root.join("cargo/vendor").display()));
        }
        (!ways.is_empty()).then(|| format!(
            "The Mac has no network now. Earendel keeps a local copy of common packages at {} (the list with versions: {}). Install from it: {}. A package not in it cannot be installed until the network is back: do without it and say so.",
            root.display(), manifest.display(), ways.join("; ")
        ))
    }

    /// A command that could not reach a port a running background server asked for: in the
    /// protected terminal that server is served on a leased port and said which in its output
    /// (`earendel: port N is served on 127.0.0.1:X`, the sandbox's preloads). The note names it, so
    /// the next request goes there (audit 2026-11-29: Express on 3000, curl localhost:3000).
    pub fn served_port_note(&self, output: &str) -> Option<String> {
        let served = pycompat::pyre!(r"earendel: port (\d+) is served on 127\.0\.0\.1:(\d+)");
        let runs: Vec<String> = self.with_state(|st| st.tl.background.iter().filter(|r| r.handle.finished().is_none()).map(|r| r.handle.output_since(0).0).collect());
        for printed in runs {
            for found in served.finditer(&printed) {
                let (Some(asked), Some(port)) = (found.group(1), found.group(2)) else { continue };
                let named = [format!(":{asked}"), format!("port {asked}"), format!("Port {asked}")];
                if named.iter().any(|n| output.contains(n.as_str())) {
                    return Some(format!(
                        "The background server that asked for port {asked} is served on 127.0.0.1:{port} in this job (only the ports in $EARENDEL_TEST_PORTS listen here): connect to http://127.0.0.1:{port}/ instead. On the person's Mac it keeps port {asked}."
                    ));
                }
            }
        }
        None
    }

    /// Explicit and handed-over runs share the same controls. Kept output never goes on the board.
    fn track_background(&self, command: &str, handle: std::sync::Arc<dyn crate::jobs_host::Background>, started: f64, moved: Option<(i64, bool)>) -> u64 {
        let weak = std::sync::Arc::downgrade(&handle);
        let id = self.tl(|t| {
            t.background_ids += 1;
            let id = t.background_ids;
            t.background.push(BackgroundRun { id, command: command.to_string(), handle, read: 0, tail_shown: false, kept: false, noted: false, moved });
            id
        });
        self.board().command(id, started, weak);
        id
    }

    /// An ended run whose output was cut, kept so command_status reads all of it: its id. Only the
    /// last [`KEPT_OUTPUTS`] such runs are kept (each holds up to 4 MiB).
    pub(crate) fn keep_output(&self, command: &str, handle: std::sync::Arc<dyn crate::jobs_host::Background>) -> u64 {
        self.tl(|t| {
            t.background_ids += 1;
            let id = t.background_ids;
            t.background.push(BackgroundRun { id, command: command.to_string(), handle, read: 0, tail_shown: true, kept: true, noted: false, moved: None });
            // Only kept outputs give way: a background command's unread end stays.
            let kept: Vec<u64> = t.background.iter().filter(|r| r.kept).map(|r| r.id).collect();
            if kept.len() > KEPT_OUTPUTS {
                let drop: BTreeSet<u64> = kept[..kept.len() - KEPT_OUTPUTS].iter().copied().collect();
                t.background.retain(|r| !drop.contains(&r.id));
            }
            id
        })
    }

    /// Whether this job changed the project's files (a delivery made at an engine failure or an error
    /// carries only what the job did; an unchanged project keeps the failure's own words).
    pub fn changed_since_start(&self, h: &Host<'_>) -> JR<bool> {
        let start = self.with_state(|st| st.tl.start_state.clone());
        Ok(start.is_none() || start.as_deref() != Some(self.source_state(h)?.as_str()))
    }

    /// The id of a background command that has not ended yet.
    pub fn background_running(&self) -> Option<u64> {
        self.with_state(|st| st.tl.background.iter().find(|r| r.handle.finished().is_none()).map(|r| r.id))
    }

    /// The running background command, when it is a foreground command moved after the wait (not a
    /// server the model started or one moved once it listened).
    pub fn moved_running(&self) -> Option<u64> {
        self.with_state(|st| st.tl.background.iter().find(|r| r.handle.finished().is_none() && r.moved.is_some()).map(|r| r.id))
    }

    /// Keep a terminal result once, independently of who asked for Stop or read the output.
    /// A killed service has a cancellation report, not a natural exit.
    fn note_background_result(&self, run: &BackgroundRun, result: &Value, root: &str) {
        let report = WorkspaceReply::read(result);
        if report.flag("cancelled") {
            return;
        }
        let ran = dt::without_comments(&run.command);
        if !ran.is_empty() {
            let (all, _, _) = run.handle.bytes_since(0);
            let printed = String::from_utf8_lossy(&all).replace(root, "");
            let fact = json!({"ok": report.flag("ok"), "exit_code": report.field("exit_code"), "stdout": printed.clone()});
            self.note_ran(&ran_key(&ran), &ran, &fact);
            // A foreground command moved after the wait leaves its run as one that ended in time does,
            // for the delivery to quote (rc.18: the wait became 30 s, and a slow program's only run was
            // a moved one).
            if let Some((turn, with_stdin)) = run.moved {
                let mut row = Value::from_iter([("step", json!(turn)), ("phase", s("command")), ("program", s("sh"))]);
                if let Some(m) = report.0 {
                    for (k, v) in m {
                        if !["artifacts", "stdout", "stderr"].contains(&k.as_str()) {
                            row[k] = v.clone();
                        }
                    }
                }
                row["command"] = s(run.command.trim());
                row["with_stdin"] = json!(with_stdin);
                row["moved"] = json!(true);
                row["stdout_head"] = s(text::head(&printed, 200));
                if text::len(&printed) > 200 {
                    let long = text::head(&printed, STDOUT_LONG);
                    row["stdout_long"] = json!(if text::len(&printed) > STDOUT_LONG { format!("{long}\n…") } else { long.to_string() });
                }
                self.history_push(row);
            }
        }
    }

    /// Record earlier exits before a retry can replace the latest fact for the same script.
    pub(super) fn note_finished_background(&self, h: &Host<'_>) {
        let ended = self.tl(|t| t.background.iter_mut().filter(|r| !r.kept && !r.noted)
            .filter_map(|r| {
                let result = r.handle.finished()?;
                let run = r.clone();
                r.noted = true;
                Some((run, result))
            }).collect::<Vec<_>>());
        if !ended.is_empty() {
            let root = self.root_prefix(h).unwrap_or_default();
            for (run, result) in ended {
                self.note_background_result(&run, &result, &root);
            }
        }
    }

    /// Release every process at the end of a job and retain completed, unread results.
    pub fn stop_background(&self, h: &Host<'_>) {
        // The windows use_app opened end with the job's other processes.
        self.close_apps();
        let runs = self.tl(|t| std::mem::take(&mut t.background));
        if runs.is_empty() {
            return;
        }
        for run in &runs {
            if run.handle.finished().is_none() {
                run.handle.stop();
            }
        }
        let started = std::time::Instant::now();
        while runs.iter().any(|r| r.handle.finished().is_none()) && started.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let root = self.root_prefix(h).unwrap_or_default();
        for run in runs.iter().filter(|r| !r.kept && !r.noted) {
            if let Some(result) = run.handle.finished() {
                self.note_background_result(run, &result, &root);
            }
        }
    }

    /// `run_command` with background "true": the same approval and sandbox, and the turn goes on;
    /// command_status reads it. It runs until it ends, until finish or the job's end, or until the
    /// model stops it: no wall clock and no idle stop (a server waits for requests by design).
    pub async fn start_background(&self, h: &Host<'_>, command: &str, turn: i64, stdin: &Value) -> JR<Value> {
        self.start_service(h, command, turn, stdin, None, false).await
    }

    // A second service must explicitly name the only running service in
    // this job. A slow foreground build handed off after a wait cannot pair.
    fn can_pair(&self, peer: u64) -> bool {
        self.with_state(|st| {
            let mut active = st.tl.background.iter().filter(|r| !r.kept && r.handle.finished().is_none());
            active.next().is_some_and(|r| r.id == peer && r.moved.is_none()) && active.next().is_none()
        })
    }

    pub(super) async fn start_service(&self, h: &Host<'_>, command: &str, turn: i64, stdin: &Value, alongside: Option<u64>, interactive: bool) -> JR<Value> {
        if !self.a().shell {
            return Ok(Reason::BackgroundUnavailable.with_detail("This job runs one program at a time without a shell: run the command without background."));
        }
        let invalid_pair = || Reason::InvalidArguments.with_detail("Use command_status id=all. Pair only with one running service in this job.");
        if let Some(peer) = alongside {
            if h.workspace.terminal() != "open" || !self.can_pair(peer) {
                return Ok(invalid_pair());
            }
        } else if let Some(id) = self.background_running() {
            return Ok(Reason::BackgroundRunning.with_detail(&format!("Background command {id} is still running: read it with command_status, or stop it first.")));
        }
        if crate::developer_tools::opens_on_screen(command) {
            return Ok(Reason::OpensOnScreen.with_detail(&self.opens_on_screen_detail(h)));
        }
        if text::strip(command).is_empty() || command.contains('\0') {
            return Ok(Reason::InvalidCommand.with_detail("The command line could not be read: give one command line with balanced quotes, such as python3 main.py \"a b\"."));
        }
        if self.outside_project(h, command)? {
            return Ok(dt::project_path_refusal());
        }
        let Some(input) = CommandInput::parse(stdin) else {
            return Ok(Reason::InvalidCommandInput.with_detail("stdin is the text the program reads, as one string."));
        };
        let argv = match self.command_words(command) {
            Ok(argv) => argv,
            Err(e) if e.is_exception() => return Ok(Reason::InvalidCommand.with_detail("The command line could not be read: give one command line with balanced quotes, such as python3 main.py \"a b\".")),
            Err(e) => return Err(e),
        };
        if let Some(denied) = self.approve(h, &argv, command, turn).await? {
            return Ok(denied);
        }
        let stdin_bytes = input.bytes()?.map(Cow::into_owned);
        let limit = self.remaining(h)?.max(1.0);
        // The venv first, off the event loop (it may take a minute with pytest from the mirror).
        h.workspace.prepare_background(command).await?;
        // The person could have stopped the peer during approval or setup.
        if alongside.is_some_and(|peer| !self.can_pair(peer)) {
            return Ok(invalid_pair());
        }
        let started = monotonic();
        let handle = if interactive {
            h.workspace.start_interactive_shell(command, limit)?
        } else {
            h.workspace.start_shell(command, limit, stdin_bytes)?
        };
        let Some(handle) = handle else {
            return Ok(Reason::BackgroundUnavailable.with_detail("This workspace cannot run commands in the background: run the command without background."));
        };
        // A background command runs at the workspace's level («Chiedi» keeps it protected: it is not asked).
        if h.workspace.terminal() == "open" {
            self.delivery_note(tr(crate::developer_checker::OPEN_TERMINAL_NOTE).to_string());
        }
        let ports = handle.ports();
        let id = self.track_background(command, handle, started, None);
        self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("background")), ("id", json!(id)), ("command", s(text::head(&text::split_ws(command).join(" "), 200)))]));
        let mut detail = format!("Started. Read its output with command_status id=\"{id}\". It runs until it ends, until finish, or until you stop it with command_status stop=\"true\"; run_command and file edits can go on beside it.");
        // The open terminal is the Mac's: a server listens where it likes, and no port is leased to it.
        let ports = if h.workspace.terminal() == "open" { Vec::new() } else { ports };
        if h.workspace.terminal() == "open" {
            detail.push_str(" A page a server of it serves opens with check_web at its address, http://127.0.0.1:PORT/ on the port it listens on.");
        }
        if let Some(first) = ports.first() {
            detail.push_str(&format!(" A server it starts must listen on 127.0.0.1 at one of ports (its $EARENDEL_TEST_PORTS); a Node or Python server that asks for another port is served on one of them and prints which (read it with command_status). While it runs, run_command can connect to these numbers, e.g. http://127.0.0.1:{first}/ (a later command's own $EARENDEL_TEST_PORTS are other ports)."));
        }
        let mut out = json!({"ok": true, "id": id, "running": true, "detail": detail});
        if interactive {
            out["interactive"] = json!(true);
        }
        if !ports.is_empty() {
            out["ports"] = json!(ports);
        }
        Ok(out)
    }

    /// `command_status`: what a background command printed since the last call and, once it has
    /// ended, how; `stop` ends it first. An ended command is reported once, then forgotten.
    pub fn command_status(&self, h: &Host<'_>, id: &str, stop: bool) -> Value {
        if id.trim() == "all" {
            if stop {
                return Reason::InvalidArguments.with_detail("Stop requires a single numeric command id.");
            }
            // Snapshot handles only. No shell text, no global process table and no
            // cursor movement. A completed command can still have unread output.
            let runs = self.with_state(|st| st.tl.background.iter()
                .map(|r| (r.id, r.handle.clone())).collect::<Vec<_>>());
            let commands: Vec<Value> = runs.into_iter()
                .map(|(id, handle)| command_summary(id, handle.finished().as_ref())).collect();
            return json!({"ok": true, "commands": commands});
        }
        self.read_background(h, id, stop, true)
    }

    fn unknown_command_id(&self) -> Value {
        let ids: Vec<u64> = self.with_state(|st| st.tl.background.iter().map(|r| r.id).collect());
        json!({"ok": false, "reason": Reason::UnknownCommandId.as_str(), "running": ids})
    }

    pub(super) fn command_input(&self, arguments: &Value) -> Value {
        let Ok(id) = py::str_of(&arguments["id"]).trim().parse::<u64>() else {
            return Reason::InvalidArguments.with_detail("Input requires one command id.");
        };
        let handle = self.with_state(|st| st.tl.background.iter()
            .find(|r| r.id == id && !r.kept).map(|r| r.handle.clone()));
        let Some(handle) = handle else { return self.unknown_command_id() };
        if handle.finished().is_none() {
            if let Some(line) = arguments["send_line"].as_str() {
                if handle.submit_line(line) {
                    return json!({"ok":true, "id":id, "submitted":true});
                }
            } else if handle.close_input() {
                return json!({"ok":true, "id":id, "input_closed":true});
            }
        }
        Reason::InvalidArguments.with_detail("Input not delivered. Check that the interactive command is ready for input. Use a single line of up to 480 bytes without control characters.")
    }

    /// A bounded, repeatable view. It is independent of the model's incremental
    /// read cursor and cannot remove a pending exit report.
    pub(super) async fn command_tail(&self, h: &Host<'_>, id: u64, lines: usize) -> Value {
        let handle = self.with_state(|st| st.tl.background.iter()
            .find(|r| r.id == id).map(|r| r.handle.clone()));
        let Some(handle) = handle else { return self.unknown_command_id() };
        let cap = self.tcfg().output_excerpt_bytes.clamp(1, 16 * 1024);
        let sample = tokio::task::spawn_blocking(move || {
            let (bytes, end, ports) = handle.console_tail(cap);
            (bytes, end, ports, handle.finished())
        }).await;
        let Ok((bytes, end, ports, result)) = sample else {
            return Reason::BackgroundUnavailable.with_detail("Could not read the command output.");
        };
        let mut reply = command_summary(id, result.as_ref());
        let text = String::from_utf8_lossy(&bytes);
        let size: usize = text.split_inclusive('\n').rev().take(lines).map(str::len).sum();
        let root = self.root_prefix(h).unwrap_or_default();
        reply["ok"] = json!(true);
        reply["tail"] = json!(text[text.len() - size..].replace(&root, ""));
        reply["truncated"] = json!(end > bytes.len() || size < text.len());
        reply["ports"] = if result.is_none() { json!(ports) } else { json!([]) };
        reply
    }

    /// Observe one handle. The ordinary reader alone advances its cursor, records
    /// the result and removes the finished command. No job lock spans a poll.
    pub(super) async fn wait_for_command(&self, h: &Host<'_>, wait: super::tool_arguments::CommandWait<'_>) -> Value {
        use std::time::Duration;
        use tokio::time::{sleep_until, Instant};
        let handle = self.with_state(|st| st.tl.background.iter()
            .find(|r| r.id == wait.id).map(|r| r.handle.clone()));
        let Some(handle) = handle else { return self.unknown_command_id() };
        let limit = Duration::from_millis(wait.timeout_ms);
        let remaining = self.remaining(h).unwrap_or_default().min(limit.as_secs_f64());
        let deadline = Instant::now() + Duration::from_secs_f64(remaining);
        let mut cursor = 0usize;
        let mut missed = 0usize;
        loop {
            let ended = handle.finished();
            let cancelled = h.cancel.is_set() || ended.as_ref().is_some_and(|r| r["cancelled"] == true);
            let matched = !cancelled && wait.text.is_some_and(|literal| {
                // Re-read just enough overlap for a match split across writes, even
                // inside a UTF-8 character. Never stitch across discarded bytes.
                let from = cursor.saturating_sub(literal.len() - 1);
                let (bytes, next, skipped) = handle.bytes_since(from);
                missed = missed.saturating_add(skipped);
                cursor = next;
                bytes.utf8_chunks().any(|chunk| chunk.valid().contains(literal))
            });
            let now = Instant::now();
            let status = if cancelled {
                "cancelled"
            } else if ended.is_some() {
                "exited"
            } else if matched {
                "matched"
            } else if now >= deadline {
                "timeout"
            } else {
                sleep_until(deadline.min(now + Duration::from_millis(25))).await;
                continue;
            };
            let mut reply = command_summary(wait.id, ended.as_ref());
            reply["ok"] = json!(true);
            reply["wait_status"] = json!(status);
            if wait.text.is_some() && !cancelled {
                reply["matched"] = json!(matched);
            }
            if missed > 0 {
                reply["missed_bytes"] = json!(missed);
            }
            return reply;
        }
    }

    /// [`Self::command_status`]; `wait`: a moved run's end is waited for (not when it was just moved).
    fn read_background(&self, h: &Host<'_>, id: &str, stop: bool, wait: bool) -> Value {
        let found = id.trim().parse::<u64>().ok().and_then(|n| self.with_state(|st| st.tl.background.iter().find(|r| r.id == n).cloned()));
        let Some(run) = found else {
            return self.unknown_command_id();
        };
        if wait && !stop && run.moved.is_some() && run.handle.finished().is_none() {
            // A foreground command moved after the wait: wait for its end up to the same time, so a long
            // build costs a turn per wait, not one per poll. The job's stop ends the wait.
            let started = std::time::Instant::now();
            let wait = std::time::Duration::from_secs_f64(self.tcfg().command_wait_s.max(0.0));
            while run.handle.finished().is_none() && started.elapsed() < wait && !h.cancel.is_set() {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        if stop && run.handle.finished().is_none() {
            run.handle.stop();
            // The process group is killed at once; wait briefly for the run to report.
            let started = std::time::Instant::now();
            while run.handle.finished().is_none() && started.elapsed() < std::time::Duration::from_secs(5) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        let ended = run.handle.finished();
        let (raw, next, missed) = run.handle.bytes_since(run.read);
        let root = self.root_prefix(h).unwrap_or_default();
        let cap = self.tcfg().output_excerpt_bytes.max(1);
        // Audit 2026-11-29: the middle of a long output was cut and the read moved past it, so it could
        // never be read. Now one part at a time (ending at a line when one ends in the second half),
        // and the read moves only past what was shown. The cut is made in the raw bytes the offsets
        // count (review 2026-11-29: text decoded lossily is longer than non-UTF-8 bytes, and the read
        // went backwards).
        let shown = if raw.len() > cap {
            match raw[..cap].iter().rposition(|&b| b == b'\n') {
                Some(line) if line + 1 > cap / 2 => line + 1,
                _ => {
                    // Do not split a UTF-8 character: back off over at most 3 continuation bytes.
                    let mut end = cap;
                    while end > cap.saturating_sub(3).max(1) && raw[end] & 0xC0 == 0x80 {
                        end -= 1;
                    }
                    end
                }
            }
        } else {
            raw.len()
        };
        let more = shown < raw.len();
        let read = next - raw.len() + shown;
        let mut out = Value::from_iter([("ok", json!(true)), ("id", json!(run.id)), ("running", json!(ended.is_none()))]);
        out["output"] = Value::String(String::from_utf8_lossy(&raw[..shown]).replace(&root, ""));
        // Review 2026-11-29: a failed build's error is at the end of its log, many parts away. Once the
        // command has ended, its last lines come with the first part, once; the read does not move.
        let tail = (more && ended.is_some() && !run.tail_shown).then(|| {
            let rest = &raw[shown..];
            let want = (cap / 2).max(1).min(rest.len());
            let from = rest.len() - want;
            let from = match rest[from..].iter().position(|&b| b == b'\n') {
                Some(line) if from > 0 && line + 1 < want / 2 => from + line + 1,
                _ => from,
            };
            String::from_utf8_lossy(&rest[from..]).into_owned()
        });
        if more {
            out["more"] = json!(true);
            out["detail"] = s("More output follows: call command_status again to read the next part.");
        }
        if let Some(tail) = &tail {
            out["tail"] = Value::String(tail.replace(&root, ""));
            out["detail"] = s("The command has ended: `tail` holds the last lines of its output. More output follows the part shown; call command_status again to read it in order if you need it.");
        }
        if missed > 0 {
            out["missed_bytes"] = json!(missed);
        }
        if more {
            out["remaining_bytes"] = json!(raw.len() - shown);
        }
        if let Some(result) = &ended {
            let report = WorkspaceReply::read(result);
            for key in ["exit_code", "timed_out", "cancelled", "reason"] {
                if !report.field(key).is_null() {
                    out[key] = report.field(key).clone();
                }
            }
            if report.flag("ok") {
                note_pipeline_status(&run.command, &mut out);
            }
            // A run moved to the background that the sandbox stopped: why, from all it printed.
            if report.flag("timed_out") && !report.flag("cancelled") {
                let (all, _, _) = run.handle.bytes_since(0);
                if let Some(note) = still_open_note(&String::from_utf8_lossy(&all), true, report.field("reason").as_str()) {
                    out["still_open"] = s(&note);
                }
            }
            self.note_finished_background(h);
        }
        self.tl(|t| {
            if let Some(r) = t.background.iter_mut().find(|r| r.id == run.id) {
                r.read = read;
                r.tail_shown |= tail.is_some();
            }
            if ended.is_some() && !more {
                t.background.retain(|r| r.id != run.id);
            }
        });
        out
    }

    /// Impostazioni › Sicurezza › Approvazione dei comandi for one command: None when it may run,
    /// else the result the model reads.
    async fn approve(&self, h: &Host<'_>, words: &[String], command: &str, turn: i64) -> JR<Option<Value>> {
        let Some(gate) = crate::command_approval::installed() else { return Ok(None) };
        let left = (self.remaining(h)? - 30.0).max(0.0).min(self.tcfg().person_wait_s);
        let cancel = h.cancel;
        let chat = self.with_state(|st| st.tl.chat_id.clone());
        let asked = monotonic();
        self.in_flight_waiting(true);
        let yes = crate::command_approval::approved_with(gate, words, "lavoro", &chat, left, &|| cancel.is_set()).await;
        self.in_flight_waiting(false);
        self.pause_clock(monotonic() - asked, "approval");
        if yes {
            return Ok(None);
        }
        self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("command_denied")), ("command", s(text::head(&text::split_ws(command).join(" "), 200)))]));
        if h.cancel.is_set() {
            return Err(JobError::cancelled());
        }
        Ok(Some(Value::from_iter([("ok", json!(false)), ("reason", s(crate::command_approval::DENIED)), ("detail", s(earendel_i18n::tr(crate::command_approval::DENIED_DETAIL)))])))
    }

    /// «Chiedi» (Impostazioni › Sicurezza › Terminale di Arc): the person's yes for one command that
    /// goes outside the project. No gate (bench, tests) is a no: nobody can be asked.
    async fn approve_outside(&self, h: &Host<'_>, words: &[String], command: &str, turn: i64, why: &str) -> JR<bool> {
        let left = (self.remaining(h)? - 30.0).max(0.0).min(self.tcfg().person_wait_s);
        let cancel = h.cancel;
        let chat = self.with_state(|st| st.tl.chat_id.clone());
        let asked = monotonic();
        self.in_flight_waiting(true);
        let yes = match crate::command_approval::installed() {
            Some(gate) => crate::command_approval::approved_outside(gate, words, why, "lavoro", &chat, left, &|| cancel.is_set()).await,
            None => false,
        };
        self.in_flight_waiting(false);
        self.pause_clock(monotonic() - asked, "approval");
        let phase = if yes { "command_opened" } else { "command_denied" };
        self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s(phase)), ("command", s(text::head(&text::split_ws(command).join(" "), 200)))]));
        if !yes && h.cancel.is_set() {
            return Err(JobError::cancelled());
        }
        Ok(yes)
    }

    /// An existing shell line stays verbatim. Escape individual arguments only for
    /// a direct command being sent to a shell.
    fn shell_line(words: &[String]) -> String {
        match words {
            [shell, flag, line] if shell == dt::SHELL_ARGV[0] && flag == dt::SHELL_ARGV[1] => line.clone(),
            _ => words.iter().map(|arg| earendel_sandbox::terminal::shell_quote(arg)).collect::<Vec<_>>().join(" "),
        }
    }

    async fn run_argv_open(&self, h: &Host<'_>, words: &[String], timeout: f64, stdin: Option<&[u8]>) -> JR<Value> {
        h.workspace.run_shell_open(Value::String(Self::shell_line(words)), h.cancel.as_value(), py::float(timeout), stdin.map_or(Value::Null, py::bytes_value)).await
    }

    /// A foreground command (founder decision 2026-11-29): run as a background run the job waits for
    /// up to [`dt::COMMAND_WAIT_S`]; one still running then is moved to the background instead of
    /// stopped, and the model is told so. Not for a helper's command (it would outlive its report),
    /// beside a running background command (only explicit pairing can add a second), without a shell, or for
    /// the strict terminal's direct program runs: those run to their end on the job's own path, with
    /// only the sandbox's idle stop.
    async fn run_or_hand_over(&self, h: &Host<'_>, words: &[String], command: &str, timeout: f64, stdin: Option<&[u8]>, handover: bool, turn: i64) -> JR<Ran> {
        let foreground = || async {
            let timeout = py::float(timeout);
            let stdin = stdin.map_or(Value::Null, py::bytes_value);
            let result = match words {
                [shell, flag, line] if shell == dt::SHELL_ARGV[0] && flag == dt::SHELL_ARGV[1] => {
                    h.workspace.run_shell(s(line), h.cancel.as_value(), timeout, stdin).await?
                }
                _ => h.workspace.run_command(json!(words), Some(h.cancel.as_value()), timeout, Some(stdin)).await?,
            };
            Ok(Ran::Done(result, None))
        };
        let shell_line = matches!(words, [shell, flag, _] if shell == dt::SHELL_ARGV[0] && flag == dt::SHELL_ARGV[1]);
        let can_start = shell_line || (h.workspace.terminal() != "strict" && !words.is_empty());
        let ready = handover && self.a().shell && h.workspace.has(dt::HANDOVER) && self.background_running().is_none();
        if !can_start || !ready {
            return foreground().await;
        }
        let line = Self::shell_line(words);
        let limit = timeout.max(1.0);
        h.workspace.prepare_background(&line).await?;
        let began = std::time::SystemTime::now();
        let Some(handle) = h.workspace.start_shell_idle(&line, limit, stdin.map(<[u8]>::to_vec), earendel_sandbox::runs::IDLE_STOP_S)? else {
            return foreground().await;
        };
        let (wait, settle) = (self.tcfg().command_wait_s, self.tcfg().listen_settle_s);
        let started = monotonic();
        // A server waiting for visitors (take x050rc1): the ports it printed, the end of its output
        // read so far (with the line it was printing), when it last printed and when lsof was last asked.
        let (mut ports, mut read, mut carry, mut printed_at, mut asked_at) = (BTreeSet::new(), 0usize, String::new(), started, f64::NEG_INFINITY);
        let mut listening = None;
        loop {
            if let Some(result) = handle.finished() {
                return Ok(Ran::Done(result, Some(handle)));
            }
            if h.cancel.is_set() {
                handle.stop();
                let asked = std::time::Instant::now();
                while handle.finished().is_none() && asked.elapsed() < std::time::Duration::from_secs(5) {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                return Err(JobError::cancelled());
            }
            if monotonic() - started >= wait {
                // It may have ended right now: then it is a result, not a run to move.
                if let Some(result) = handle.finished() {
                    return Ok(Ran::Done(result, Some(handle)));
                }
                break;
            }
            let (text, next, _) = handle.output_since(read);
            if next != read {
                let joined = format!("{carry}{text}");
                ports.extend(printed_ports(&joined));
                carry = joined.rsplit_once('\n').map_or(joined.as_str(), |(_, rest)| rest).chars().rev().take(512).collect::<Vec<_>>().into_iter().rev().collect();
                (read, printed_at) = (next, monotonic());
            }
            let now = monotonic();
            if !ports.is_empty() && now - printed_at >= settle && now - asked_at >= settle {
                asked_at = now;
                if let Some(port) = ports.iter().take(8).copied().find(|port| own_listener(*port, began)) {
                    if let Some(result) = handle.finished() {
                        return Ok(Ran::Done(result, Some(handle)));
                    }
                    listening = Some(port);
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        if listening.is_some() {
            // A server waits for visitors without printing or computing: as an explicit background
            // run, it is stopped by the model, the person or the job's end, never by the idle stop.
            handle.lift_idle_stop();
        }
        if h.workspace.terminal() == "open" {
            self.delivery_note(tr(crate::developer_checker::OPEN_TERMINAL_NOTE).to_string());
        }
        let ports = if h.workspace.terminal() == "open" { Vec::new() } else { handle.ports() };
        let id = self.track_background(command, handle, started, listening.is_none().then_some((turn, stdin.is_some())));
        let mut row = Value::from_iter([("step", json!(turn)), ("phase", s("background")), ("id", json!(id)), ("moved", json!(true)), ("command", s(text::head(&text::split_ws(command).join(" "), 200)))]);
        if let Some(port) = listening {
            row["listening"] = json!(port);
        }
        self.history_push(row);
        let mut out = self.read_background(h, &id.to_string(), false, false);
        let mut detail = if let Some(port) = listening {
            format!(
                "It is listening on port {port} and waiting for visitors, so the host moved it to the background instead of waiting for it to end: it goes on until you stop it with command_status id=\"{id}\" stop=\"true\", or until the job ends. Read what it prints with command_status id=\"{id}\". Files can be edited while it runs. Start a server with background=\"true\" next time."
            )
        } else { format!(
            "Still running after {} s, so the host moved it to the background instead of stopping it: it goes on. Read the rest of its output and its exit code with command_status id=\"{id}\", which waits up to {} s for it to end; stop it with stop=\"true\" (a window or a program waiting for input does not end by itself). Files can be edited while it runs. It is stopped only if it prints nothing and uses no CPU for {} s.",
            wait.round() as i64,
            wait.round() as i64,
            earendel_sandbox::runs::IDLE_STOP_S.round() as i64
        ) };
        if out["more"] == true {
            detail.push_str(" More of what it printed so far follows: command_status reads it in order.");
        }
        out["moved_to_background"] = json!(true);
        out["detail"] = s(&detail);
        if let Some(port) = listening {
            out["listening"] = json!(port);
        }
        if !ports.is_empty() {
            out["ports"] = json!(ports);
        }
        Ok(Ran::Moved(out))
    }

    /// `run_command(command, turn, stdin, rebuild)`; `handover`: Arc's own command, which may move to
    /// the background ([`Self::run_or_hand_over`]).
    pub async fn run_command_with(&self, h: &Host<'_>, command: &str, turn: i64, stdin: &Value, rebuild: bool, handover: bool) -> JR<Value> {
        self.run_in_scope(h, command, turn, stdin, rebuild, RunScope::Parent { handover }).await
    }

    async fn run_in_scope(&self, h: &Host<'_>, command: &str, turn: i64, stdin: &Value, rebuild: bool, scope: RunScope) -> JR<Value> {
        let handover = matches!(scope, RunScope::Parent { handover: true });
        if self.outside_project(h, command)? {
            return Ok(dt::project_path_refusal());
        }
        let argv = match self.command_words(command) {
            Ok(argv) => argv,
            Err(e) if e.is("ValueError") => return Ok(Reason::InvalidCommand.with_detail("The command line could not be read: give one command line with balanced quotes, such as python3 main.py \"a b\".")),
            Err(e) => return Err(e),
        };
        let Some(input) = CommandInput::parse(stdin) else {
            return Ok(Reason::InvalidCommandInput.with_detail("stdin is the text the program reads, as one string."));
        };
        // A library is installed with install_package: it prepares build/venv with its own Python,
        // the one the delivery tells the person to use. `pip install --target` (i2) left the person's
        // python3 without the library.
        let level = h.workspace.terminal();
        // In a normal terminal there is one Python (build/venv, first on the PATH): a plain
        // `pip install x` installs there, as the model expects. Only an install somewhere else
        // (--target, --user) would leave python3 and the person without the library.
        if matches!(level.as_str(), "protected" | "ask") && pip_install(command) && pip_elsewhere(command) {
            self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("pip_install_elsewhere")), ("command", s(text::head(command, 200)))]));
            return Ok(Reason::PipInstallElsewhere.with_detail("Install with a plain `pip install NAME` (no --target, --user or --prefix): it goes into the project's own Python, build/venv, which is the python3 of this terminal and the one the person is told to use."));
        }
        if level == "strict" && pip_install(command) {
            self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("use_install_package")), ("command", s(text::head(command, 200)))]));
            return Ok(Reason::UseInstallPackage.with_detail("Install libraries with the install_package tool (ecosystem \"pip\", one name per call), not with pip in a command: it prepares build/venv with its own Python, and the person is told to run the program with build/venv/bin/python3. Then run your program with build/venv/bin/python3 too."));
        }
        let mut rebuilt = None;
        if rebuild && dt::runs_app(command) {
            let (note, failure) = self.rebuild_if_stale(h, turn).await?;
            if let Some(failure) = failure {
                return Ok(failure);
            }
            rebuilt = note;
        }
        // A server started without a background flag would occupy this model turn until somebody
        // stopped it. Use the same approval, status handle and teardown as an explicit background run.
        // Ask retains its separate outside-project approval and strict runs direct programs as usual.
        if handover && self.a().shell && h.workspace.has(dt::HANDOVER)
            && matches!(level.as_str(), "open" | "protected") && starts_dedicated_server(command)
        {
            return self.start_background(h, command, turn, stdin).await;
        }
        // Impostazioni › Sicurezza › Approvazione dei comandi: the job waits for the person's yes
        // (never past its deadline); a no is a result the model reads, and nothing runs.
        if let Some(denied) = self.approve(h, &argv, command, turn).await? {
            return Ok(denied);
        }
        let stdin_bytes = input.bytes()?;
        // No wall-clock limit of the command's own (founder decision 2026-11-29; it had 120 s, builds and
        // tests 600 s): the job's remaining time. The sandbox stops a run only once it printed nothing and
        // used no CPU for a while, and a run still going after COMMAND_WAIT_S is moved to the background.
        let timeout = self.remaining(h)?;
        // «Chiedi»: a command that names the network or a folder outside the project is asked
        // before it runs; one that stops at the wall is asked afterwards. A yes runs that one
        // command in the open terminal; a no leaves it where the protected terminal left it.
        let mut opened = level == "open";
        let mut ran: Option<std::sync::Arc<dyn crate::jobs_host::Background>> = None;
        let denied = |why: &str| Value::from_iter([("ok", json!(false)), ("reason", s(crate::command_approval::DENIED)), ("detail", Value::String(format!("The person did not allow this command outside the project ({why}). Do the work inside the project folder, without the network, or explain in your answer why it is needed.")))]);
        let result = if level == "ask" {
            let root = self.root_prefix(h)?;
            match goes_outside(command, &root) {
                Some(kind) => {
                    if !self.approve_outside(h, &argv, command, turn, &outside_why(kind, false)).await? {
                        return Ok(denied(kind));
                    }
                    opened = true;
                    self.run_argv_open(h, &argv, timeout, stdin_bytes.as_deref()).await?
                }
                None => {
                    let first = match self.run_or_hand_over(h, &argv, command, timeout, stdin_bytes.as_deref(), handover, turn).await? {
                        Ran::Done(result, run) => {
                            ran = run;
                            result
                        }
                        Ran::Moved(out) => return Ok(out),
                    };
                    let attempt = WorkspaceReply::read(&first);
                    let output = format!("{}\n{}", attempt.text("stdout"), attempt.text("stderr"));
                    let sign = if attempt.flag("ok") || attempt.flag("cancelled") || h.cancel.is_set() { None } else { wall_sign_in(&output, &root) };
                    match sign {
                        Some(kind) if self.approve_outside(h, &argv, command, turn, &outside_why(kind, true)).await? => {
                            opened = true;
                            ran = None;
                            let left = self.remaining(h)?;
                            self.run_argv_open(h, &argv, left, stdin_bytes.as_deref()).await?
                        }
                        _ => first,
                    }
                }
            }
        } else {
            match self.run_or_hand_over(h, &argv, command, timeout, stdin_bytes.as_deref(), handover, turn).await? {
                Ran::Done(result, run) => {
                    ran = run;
                    result
                }
                Ran::Moved(out) => return Ok(out),
            }
        };
        let report = WorkspaceReply::read(&result);
        if opened && report.field("backend").as_str() == Some("open") {
            self.delivery_note(tr(crate::developer_checker::OPEN_TERMINAL_NOTE).to_string());
        }
        let is_shell = matches!(argv.as_slice(), [shell, flag, ..] if shell == dt::SHELL_ARGV[0] && flag == dt::SHELL_ARGV[1]);
        let program = if is_shell { s("sh") } else { s(argv.first().map_or("", String::as_str)) };
        let root = self.root_prefix(h)?;
        let phase = if matches!(scope, RunScope::Helper) { "helper_command" } else { "command" };
        let mut row = Value::from_iter([("step", json!(turn)), ("phase", s(phase)), ("program", program)]);
        if let Some(m) = report.0 {
            for (k, v) in m {
                if !["artifacts", "stdout", "stderr"].contains(&k.as_str()) {
                    row[k] = v.clone();
                }
            }
        }
        // The run as typed, whole (its lines and its length: live 2026-11-30, a long `&&` chain cut at 200
        // characters left the delivery no run to show), and the head of what it printed: the delivery
        // quotes a real run (S4, 2026-10-28); the display shortens it.
        let stdout = report.text("stdout");
        row["command"] = s(command.trim());
        row["with_stdin"] = json!(!stdin.is_null());
        let printed = stdout.replace(&root, "");
        row["stdout_head"] = s(text::head(&printed, 200));
        // More of it for the job card's face, which shows a delivered program's output (rc.18 gate: a table
        // cut at 200 characters): only when it is longer than the head, «…» when cut again.
        if text::len(&printed) > 200 {
            let long = text::head(&printed, STDOUT_LONG);
            row["stdout_long"] = json!(if text::len(&printed) > STDOUT_LONG { format!("{long}\n…") } else { long.to_string() });
        }
        // The last lines it wrote to stderr, for the card's runs (G2, 2026-12-10: `python3 -m unittest`
        // reports there, and its row had nothing to show).
        let errors = report.text("stderr").replace(&root, "");
        let lines: Vec<&str> = errors.trim_end().lines().collect();
        if !lines.is_empty() {
            let last = lines[lines.len().saturating_sub(STDERR_TAIL_LINES)..].join("\n");
            row["stderr_tail"] = s(text::tail(&last, STDERR_TAIL_CHARS));
        }
        self.history_push(row);
        if h.cancel.is_set() || report.flag("cancelled") {
            return Err(JobError::cancelled());
        }
        let mut filename_hint = None;
        let blocked = ["command_not_allowed", "invalid_command", "command_too_long", "missing_built_program", "command_path_outside_project", "workspace_busy"];
        if !argv.is_empty() && !report.field("reason").as_str().is_some_and(|r| blocked.contains(&r)) {
            let recorded: Vec<Value> = argv.iter().cloned().map(Value::String).collect();
            self.note_input_run(h, &recorded, stdin)?;
            if argv.len() > 1 && matches!(argv[0].as_str(), "python3" | "python" | "node") {
                let snapshot = self.source_snapshot(h)?;
                if snapshot.contains_key(&argv[1]) {
                    let run = Value::from_iter([("argv", Value::Array(recorded)), ("stdin", stdin.clone())]);
                    self.tl(|t| t.program_run = Some(run));
                } else if !report.flag("ok") && !report.flag("timed_out") && !dt::shell_syntax(command) {
                    filename_hint = python_name_hint(&argv, report.field("exit_code").as_i64(), &report.text("stderr"), &root, &snapshot);
                }
            }
        }
        let root = self.root_prefix(h)?;
        let ok = report.flag("ok");
        let mut feedback = Value::from_iter([
            ("ok", json!(ok)),
            ("exit_code", report.field("exit_code").clone()),
            ("timed_out", json!(report.flag("timed_out"))),
        ]);
        if ok && is_shell {
            note_pipeline_status(command, &mut feedback);
        }
        if let Some(rebuilt) = &rebuilt {
            feedback["rebuilt_first"] = s(rebuilt);
        }
        let stderr = report.text("stderr");
        let output = format!("{stdout}\n{stderr}");
        let wall = if level == "strict" || opened || ok {
            None
        } else {
            wall_sign_in(&output, &self.root_prefix(h)?)
        };
        if let Some(note) = self.stray_note(h)? {
            feedback["host_note"] = s(&note);
        } else if let Some(note) = filename_hint {
            feedback["host_note"] = s(&note);
        } else if let Some(note) = (opened && !ok).then(|| self.offline_copy_note(h, command, &output)).flatten() {
            feedback["host_note"] = s(&note);
        } else if let Some(note) = (!opened && !ok).then(|| self.served_port_note(&output)).flatten() {
            feedback["host_note"] = s(&note);
        } else if let Some(kind) = wall {
            feedback["host_note"] = s(&wall_note(kind, &output));
        } else if let Some(note) = (level != "strict" && !opened && !ok)
            .then(|| terminal_limit_note(&output))
            .flatten()
        {
            feedback["host_note"] = s(note);
        } else if level == "strict"
            && report.field("reason").as_str() != Some("command_not_allowed")
            && stderr.to_lowercase().contains("operation not permitted")
            && listen_note(&stderr).is_none()
        {
            // A plain command too (final28r H-046: `mkdir -p x` alone), and the way for a binary
            // file, which write_file cannot hold: the job had base64-encoded a picture for 29 minutes.
            feedback["host_note"] = s("The sandbox refused that: commands read the project, write only in build/ and reach only the loopback ports in $EARENDEL_TEST_PORTS. Create or change project text files and folders with write_file or apply_edit. A binary file (an image, an archive) is copied inside build/ with cp, for example cp build/in/photo.png build/1234.png; say in your answer where it is. A program that keeps its own data file (a list, a saved state) keeps it where the person runs it, never under build/: to try it here, run it from a folder under build/, for example mkdir -p build/try && cd build/try && python3 ../../main.py.");
        }
        for key in ["reason", "commands"] {
            if report.flag(key) {
                feedback[key] = report.field(key).clone();
            }
        }
        if report.field("reason").as_str() == Some("command_too_long") {
            feedback["detail"] = Value::String(format!(
                "A command line holds at most {} characters. Write a long file with write_file (in parts with apply_edit if it is very long), or pass long input with stdin, then run a short command.",
                earendel_sandbox::workspace::MAX_SHELL_CHARS
            ));
        }
        let cap = self.tcfg().output_excerpt_bytes;
        let mut cut = false;
        for (stream, contents) in [("stdout", stdout), ("stderr", stderr)] {
            if report.flag(stream) {
                let text = contents.replace(&root, "");
                cut |= text.len() > cap;
                // A failed run shows the part that names its error (audit 2026-11-29).
                let shown = if !ok { dt::error_excerpt(&text, cap) } else { dt::excerpt(&text, cap) };
                feedback[stream] = s(&shown);
            }
        }
        // Audit 2026-11-29: the cut middle could not be read. A command that ran as a run to hand over
        // keeps its whole output (stdout and stderr in the order printed) for command_status.
        let pageable = ran.filter(|run| cut && run.bytes_since(0).0.len() > cap);
        if let Some(run) = pageable {
            let id = self.keep_output(command, run);
            feedback["output_id"] = json!(id);
            feedback["omitted"] = Value::String(format!("Part of the output was left out. Read all of it in order with command_status id=\"{id}\": each call shows the next part."));
        } else if cut && self.a().shell {
            feedback["omitted"] = s("The middle of the output was left out. To read it, run the command again with its output in a file (for example: pytest -q > build/out.txt 2>&1), then read the part you need with run_command: grep -n error build/out.txt, sed -n '100,200p' build/out.txt or tail -n 100 build/out.txt.");
        } else if cut {
            feedback["omitted"] = s("The middle of the output was left out: make the program print less (a summary, or only the lines you need) and run it again.");
        }
        Ok(feedback)
    }

    /// Metamorphic input test (M1.12): the same data written as real exports differ, so a weak
    /// model sees a concrete wrong output instead of having to imagine the variation.
    pub async fn try_input_variants(&self, h: &Host<'_>, command: &str, path: &Value, how: &str, turn: i64) -> JR<Value> {
        use earendel_core::developer_variants as variants;
        if self.outside_project(h, command)? {
            return Ok(dt::project_path_refusal());
        }
        if how != "file" && how != "stdin" {
            return Ok(Value::from_iter([("ok", json!(false)), ("reason", Reason::InvalidHow.value()), ("allowed", json!(["file", "stdin"]))]));
        }
        let rows = h.workspace.list_files()?;
        let mut files: Vec<_> = rows.as_array().into_iter().flatten().map(|r| display_text(get(r, "path")).into_owned()).collect();
        files.sort();
        files.dedup();
        let path_text = display_text(path);
        let in_files = files.iter().any(|name| name == path_text.as_ref());
        if !in_files && !(path_text.starts_with("build/") && self.build_text(h, path)?.is_some()) {
            return Ok(Value::from_iter([
                ("ok", json!(false)),
                ("reason", Reason::FileMissing.value()),
                ("files", json!(listed_paths(files))),
                ("detail", s("input must be a project file or a text file you wrote under build/.")),
            ]));
        }
        let Ok(argv) = pycompat::shlex::split(command, false) else {
            return Ok(Reason::InvalidCommand.with_detail("The command line could not be read: give one command line with balanced quotes, such as python3 main.py \"a b\"."));
        };
        if how == "file" && !argv.iter().any(|arg| arg == path_text.as_ref()) {
            return Ok(Value::from_iter([
                ("ok", json!(false)),
                ("reason", Reason::InputNotInCommand.value()),
                ("detail", Value::String(format!("{path_text} must appear as its own argument of command, or pass how=stdin."))),
            ]));
        }
        let read = if in_files { h.workspace.read_file(path).map(workspace_text).map(Some) } else { self.build_text(h, path) };
        let content = match read {
            Ok(Some(t)) => t,
            // str(None) of a build/ file that went away between the two reads, as Python would use it.
            Ok(None) => "None".to_string(),
            Err(e) if e.is("OSError") || e.is("ValueError") => return Ok(json!({"ok": false, "reason": Reason::UnreadableInput.as_str()})),
            Err(e) => return Err(e),
        };
        if argv.iter().any(|a| a == "build/app") {
            let (_, failure) = self.rebuild_if_stale(h, turn).await?;
            if let Some(failure) = failure {
                return Ok(failure);
            }
        }
        let run = |name: String, payload: Vec<u8>| {
            let args: Vec<Value> = if how == "file" { argv.iter().map(|a| s(if a == path_text.as_ref() { &name } else { a })).collect() } else { argv.iter().map(|a| s(a)).collect() };
            async move {
                let timeout = py::float(self.remaining(h)?);
                let stdin = if how == "stdin" { py::bytes_value(&payload) } else { Value::Null };
                let result = h.workspace.run_command(Value::Array(args), Some(h.cancel.as_value()), timeout, Some(stdin)).await?;
                if h.cancel.is_set() || WorkspaceReply::read(&result).flag("cancelled") {
                    return Err(JobError::cancelled());
                }
                Ok::<Value, JobError>(result)
            }
        };
        let original = run(path_text.to_string(), content.as_bytes().to_vec()).await?;
        let original = WorkspaceReply::read(&original);
        let original_stdout = original.text("stdout");
        if !original.flag("ok") || variants::lines(&original_stdout).is_empty() {
            let mut out = Value::from_iter([
                ("ok", json!(false)),
                ("reason", if !original.flag("ok") { Reason::OriginalInputFailed } else { Reason::NoOutput }.value()),
                ("exit_code", original.field("exit_code").clone()),
                ("timed_out", json!(original.flag("timed_out"))),
            ]);
            if original.flag("reason") {
                out["run_reason"] = original.field("reason").clone();
            }
            out["stderr"] = s(&dt::excerpt(&original.text("stderr"), 1024));
            out["detail"] = s("The program must first work on this input and print its result: this tool compares what it prints on the original input with what it prints on each variant.");
            return Ok(out);
        }
        let (made, skipped) = variants::variants(&content);
        let folder = "build/input-variants";
        let mut rows_out: Vec<String> = Vec::new();
        let mut differences: Vec<Value> = Vec::new();
        let mut unrun: Vec<Value> = Vec::new();
        let base_name = path_text.rsplit('/').next().unwrap_or(&path_text).to_string();
        let outcome: JR<()> = async {
            h.workspace.remove_output(folder)?;
            for variant in &made {
                if self.remaining(h)? < 60.0 {
                    unrun.push(variant["name"].clone());
                    continue;
                }
                let name = variant["name"].as_str().expect("variant name");
                let target = format!("{folder}/{name}/{base_name}");
                let vtext = variant["text"].as_str().expect("variant text");
                h.workspace.write_output(&target, &py::bytes_value(vtext.as_bytes()))?;
                let result = run(target.clone(), vtext.as_bytes().to_vec()).await?;
                let result = WorkspaceReply::read(&result);
                let output = result.text("stdout").replace(&target, &path_text);
                let subs = variant["subs"].as_object().cloned().unwrap_or_default();
                let status = if result.flag("timed_out") {
                    "timed out".to_string()
                } else if !result.flag("ok") {
                    format!("failed (exit {})", display_text(result.field("exit_code")))
                } else if variants::same_output(&original_stdout, &output, &subs) {
                    "same".to_string()
                } else {
                    "changed".to_string()
                };
                rows_out.push(format!("{name} | {status} | {}", variant["what"].as_str().expect("variant description")));
                if status != "same" && differences.len() < 3 {
                    let shown: String = text::splitlines_iter(vtext.trim_start_matches('\u{feff}'), true).take(3).collect();
                    let mut diff = Value::from_iter([("variant", variant["name"].clone()), ("input_starts", s(text::head(&shown, 300)))]);
                    if status == "changed" {
                        diff["output_diff"] = json!(variants::diff(&original_stdout, &output, 12));
                    } else {
                        diff["stderr"] = s(&tail(&dt::failure_focus(&result.text("stderr")), 800));
                    }
                    differences.push(diff);
                }
            }
            Ok(())
        }
        .await;
        match outcome {
            Ok(()) => {}
            Err(e) if e.is("OSError") || e.is("ValueError") => {
                return Ok(Value::from_iter([("ok", json!(false)), ("reason", Reason::VariantsNotWritten.value()), ("detail", s(text::head(e.message(), 200)))]));
            }
            Err(e) => return Err(e),
        }
        let bad: Vec<String> = rows_out.iter().filter(|r| !r.contains(" | same | ")).map(|r| r.split(" | ").next().unwrap_or("").to_string()).collect();
        self.history_push(Value::from_iter([("step", json!(turn)), ("phase", s("input_variants")), ("run", json!(rows_out.len())), ("not_same", json!(bad))]));
        let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
        for item in &skipped {
            let why = item["why"].as_str().expect("skipped variant reason").to_owned();
            let name = item["name"].as_str().expect("skipped variant name").to_owned();
            match grouped.iter_mut().find(|(w, _)| *w == why) {
                Some(slot) => slot.1.push(name),
                None => grouped.push((why, vec![name])),
            }
        }
        let mut feedback = Value::from_iter([
            ("ok", json!(bad.is_empty() && unrun.is_empty())),
            ("variants", Value::String(format!("variant | output | what\n{}", rows_out.join("\n")))),
        ]);
        if !differences.is_empty() {
            feedback["differences"] = Value::Array(differences);
            feedback["note"] = Value::String(format!("{} Each variant stays in {folder}/<variant>/ for run_command.", dt::VARIANTS_NOTE));
        }
        if !skipped.is_empty() {
            feedback["not_applicable"] = Value::Array(grouped.iter().map(|(why, names)| Value::String(format!("{}: {}", names.join(", "), why))).collect());
        }
        if !unrun.is_empty() {
            feedback["not_run"] = Value::Array(unrun);
        }
        Ok(feedback)
    }
}

#[test]
fn agents_panel_stops_explicit_and_handed_over_shells_without_stopping_the_job() {
    use crate::agent_board::Stop;
    use crate::bridge::block_on;
    use crate::developer_job::{ClassAttrs, Kind};
    use crate::job_runner::{PortTransport, RunnerCancel, RustWs};
    use std::time::{Duration, Instant};

    let temp = std::env::temp_dir().join(format!("earendel-command-panel-{}", crate::journal::new_job_id()));
    let config = earendel_sandbox::HostConfig { python: "/usr/bin/python3".into(), support_dir: None };
    let cancel = RunnerCancel(Default::default());
    let ws = RustWs::open_at(&temp, &config, None, cancel.0.clone(), "open").unwrap();
    let h = Host {
        workspace: &ws, cancel: &cancel, generator: None, reviewer: None, chat: None, notify: None,
        briefer: None, progress_observer: None, live_sink: None, vision: None, review_v2_generate: None,
        overrides: HashMap::new(), engine_probe: None, thinking_supported: None, chat_turn_module: None,
        chat_turn_default: None, transport: &PortTransport::new(0), web: None, today: None, connectors: None,
    };
    let contract = json!({"request":"Run a local test.", "runtime":"python", "role":"development", "needs_launch":false, "limit_s":60});
    let job = Job::new(Kind { tool_loop: true, review_v2: false }, ClassAttrs::default(), dj::JobsConfig::default(), contract, s("fixture"), Value::Null);
    struct Cleanup<'a>(&'a Job, &'a Host<'a>, &'a std::path::Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            self.0.stop_background(self.1);
            let _ = std::fs::remove_dir_all(self.2);
        }
    }
    let _cleanup = Cleanup(&job, &h, &temp);
    block_on(job.init(&h, Value::Null)).unwrap();
    job.init_tool_loop(80);
    job.with_state(|st| st.tl.cfg.command_wait_s = 0.0);
    let board = job.board();
    board.begin(Some(&temp), None, None, "fixture", "test");
    let mut previous = String::new();
    for (number, background) in [(1, true), (2, false)] {
        let line = format!("echo private-output > ready-{number}.txt; sleep 20");
        let reply = if background {
            block_on(job.start_background(&h, &line, number, &Value::Null))
        } else {
            block_on(job.run_command(&h, &line, number, &Value::Null, true))
        }.unwrap();
        assert_eq!(reply["id"], number, "{reply}");
        let start = Instant::now();
        while !temp.join(format!("ready-{number}.txt")).exists() {
            assert!(start.elapsed() < Duration::from_secs(8), "missing ready marker: {reply}");
            std::thread::sleep(Duration::from_millis(10));
        }
        let tree = earendel_i18n::in_english(|| board.snapshot(monotonic()));
        assert_eq!(tree["commands"].as_array().unwrap().len(), 1);
        let row = &tree["commands"][0];
        let id = row["id"].as_str().unwrap();
        assert!(id.starts_with("cmd-") && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
        assert_ne!(id, previous);
        assert!(board.has_agent(id));
        assert_eq!(row.as_object().unwrap().len(), 6);
        assert_eq!(row["role_text"], format!("Command #{number}"));
        assert_eq!(row["status"], "working");
        assert_eq!(row["stoppable"], true);
        assert!(row["elapsed_ms"].is_u64());
        assert!(!row.to_string().contains("private-output"));
        assert_eq!(board.stop(&previous), Stop::Unknown);
        assert_eq!(board.stop(id), Stop::Asked);
        assert_eq!(board.stop(id), Stop::AlreadyEnded);
        let stop = Instant::now();
        while job.background_running().is_some() {
            assert!(stop.elapsed() < Duration::from_secs(8), "process still running");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(board.snapshot(monotonic())["commands"], json!([]), "unread output is not a running command");
        assert!(!board.has_agent(id));
        assert_eq!(job.command_status(&h, &number.to_string(), false)["cancelled"], true);
        assert!(board.running() && !cancel.0.is_set());
        previous = id.to_string();
    }
    let reply = block_on(job.run_command_with(&h, "echo continued", 3, &Value::Null, false, false)).unwrap();
    assert_eq!(reply["stdout"], "continued\n", "{reply}");
}

#[cfg(test)]
mod workspace_reply_tests {
    use super::*;
    use earendel_core::developer_context::pyobj::PY;

    #[test]
    fn tool_text_retains_scalar_spelling_and_legacy_float_and_container_format() {
        for (value, expected) in [(Value::Null, "None"), (json!(false), "False"), (json!(true), "True"),
            (json!(0), "0"), (json!(u64::MAX), "18446744073709551615"), (json!(1.0), "1.0"),
            (json!({(PY):"float","repr":"-inf"}), "-inf"), (json!([2, true]), "[2, True]")] {
            assert_eq!(display_text(&value), expected);
        }
        let raw = json!("città");
        assert!(matches!(display_text(&raw), Cow::Borrowed("città")));
    }

    #[test]
    fn command_input_preserves_empty_text_binary_bytes_and_late_encoding_errors() {
        assert!(CommandInput::parse(&Value::Null).unwrap().bytes().unwrap().is_none());
        for text in ["", "città\0\r\n"] {
            let raw = json!(text);
            assert!(matches!(CommandInput::parse(&raw).unwrap().bytes().unwrap(), Some(Cow::Borrowed(bytes)) if bytes == text.as_bytes()));
        }
        let lone = json!({(PY):"str", "units":[55296]});
        assert!(CommandInput::parse(&lone).unwrap().bytes().unwrap_err().is("UnicodeEncodeError"));
        assert!(CommandInput::parse(&json!({(PY):"bytes","hex":"41"})).is_none());
        assert!(CommandInput::parse(&json!(1)).is_none());
    }

    #[test]
    fn shell_lines_keep_the_original_text_and_direct_commands_quote_each_argument() {
        let line = "printf '%s' \"a b\"\n";
        assert_eq!(Job::shell_line(&["/bin/sh".into(), "-c".into(), line.into()]), line);
        let direct = ["python3", "a b.py", "", "it's"].map(String::from);
        assert_eq!(Job::shell_line(&direct), r"python3 'a b.py' '' 'it'\''s'");
    }

    #[test]
    fn native_output_borrows_strings_and_preserves_legacy_wire_fields() {
        let native = json!({"stdout": "à\r\n", "ok": true});
        let report = WorkspaceReply::read(&native);
        assert!(matches!(report.text("stdout"), Cow::Borrowed("à\r\n")));
        assert!(report.flag("ok"));
        assert!(!report.flag("timed_out"));
        assert_eq!(report.text("stderr"), "");

        for (field, flag, text) in [
            (Value::Null, false, ""),
            (json!(false), false, ""),
            (json!(1), true, "1"),
            (json!([]), false, ""),
            (json!(["a"]), true, "['a']"),
            (json!({(PY):"str","units":[65, 55296]}), true, "A�"),
            (json!({(PY):"tuple","items":[]}), false, ""),
        ] {
            let raw = json!({"field":field});
            let report = WorkspaceReply::read(&raw);
            assert_eq!(report.flag("field"), flag, "{raw}");
            assert_eq!(report.text("field"), text, "{raw}");
        }
        let tagged = json!({(PY):"dict","items":[],"ok":true,"stdout":"hidden"});
        let report = WorkspaceReply::read(&tagged);
        assert!(!report.flag("ok"));
        assert_eq!(report.text("stdout"), "");
    }
}

// Suggest only a simple project basename differing by one character. No retry.
fn python_name_hint(argv: &[String], code: Option<i64>, stderr: &str, root: &str, files: &Map<String, Value>) -> Option<String> {
    let [python, target, ..] = argv else { return None };
    let simple = |name: &str| name.ends_with(".py") && !name.starts_with(['-', '.']) && !name.contains("..")
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c));
    if code != Some(2) || !matches!(python.as_str(), "python" | "python3") || !simple(target) || files.contains_key(target) {
        return None;
    }
    let (program, rest) = stderr.trim_end().split_once(": can't open file '")?;
    let executable = program.rsplit('/').next()?.to_ascii_lowercase();
    let version = executable.strip_prefix("python")?;
    let missing = rest.strip_suffix("': [Errno 2] No such file or directory")?;
    if program.contains('\n') || !version.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        || !(missing == target || (root != "/" && missing.strip_prefix(root) == Some(target.as_str())))
    {
        return None;
    }
    let mut close = files.keys().filter(|name| {
        if !simple(name) || name.len().abs_diff(target.len()) > 1 {
            return false;
        }
        let same = name.bytes().zip(target.bytes()).take_while(|(a, b)| a == b).count();
        let (a, b) = (&name[same..], &target[same..]);
        a[usize::from(a.len() >= b.len())..] == b[usize::from(b.len() >= a.len())..]
    });
    let candidate = close.next()?;
    close.next().is_none().then(|| format!("Python could not open {target}. The project contains {candidate}. Check the filename before retrying."))
}

#[cfg(test)]
mod python_name_tests {
    use super::*;

    #[test]
    fn one_missing_letter_in_a_real_python_open_error() {
        let files = json!({"palette.py": "sha", "tools/palette.py": "sha"});
        let argv = ["python3".into(), "palete.py".into(), "12".into()];
        let stderr = "/usr/bin/python3: can't open file '/project/palete.py': [Errno 2] No such file or directory\n";
        let hint = python_name_hint(&argv, Some(2), stderr, "/project/", files.as_object().unwrap());
        assert!(hint.as_deref().is_some_and(|s| s.contains("palette.py")), "{hint:?}");
    }

    #[test]
    fn no_guess_for_ambiguous_real_or_unsafe_paths_or_other_errors() {
        let files = json!({"palette.py": "sha"});
        let error = "python3: can't open file 'palete.py': [Errno 2] No such file or directory";
        let absent = |cmd: &str, name: &str, code: i64, stderr: &str, sources: &Value| {
            assert!(python_name_hint(&[cmd.into(), name.into()], Some(code), stderr, "/project/", sources.as_object().unwrap()).is_none());
        };
        absent("python", "palete.py", 2, error, &json!({"palette.py": "sha", "palate.py":"sha"}));
        absent("python", "palete.py", 2, error, &json!({"palette.py":"sha", "palete.py":"sha"}));
        absent("python3", "palete.py", 1, error, &files);
        absent("sh", "palete.py", 2, error, &files);
        absent("python3", "palete.py", 2, "usage: program", &files);
        absent("python3", "palete.py", 2, &error.replace("palete.py", "/other/palete.py"), &files);
        for name in ["/palete.py", "../palete.py", "-x.py", "pal.et.py"] {
            absent("python3", name, 2, &error.replace("palete.py", name), &files);
        }
    }
}
