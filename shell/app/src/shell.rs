//! The shell's one job sequence: setup (which starts the host) → wait on `/system` with a state per
//! reason → load the chat; and the quit sequence: stop running conversations through the contract,
//! then the host. The rules live in `earendel-shell-core`; this file runs them and tells the page.

use crate::platform::{self, HostStop, Platform};
use earendel_shell_core::http::Endpoint;
use earendel_shell_core::page::{self, Page};
use earendel_shell_core::readiness::{self, Readiness, Step, Waiter};
use earendel_shell_core::setup::{self, SetupLine};
use earendel_shell_core::{quit, token, ui};
use serde::Serialize;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Runtime};

pub const PLACEHOLDER: &str = "placeholder.html";

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// mac-setup.sh is running (it starts the engine and the host).
    Setup,
    /// Setup failed: its reason, with Retry.
    SetupFailed,
    /// Setup ended; asking `/system`.
    Waiting,
    /// The host did not come up (or has no chat protocol): Retry.
    GaveUp,
    /// The chat is loading or loaded.
    Open,
    /// The quit sequence runs.
    Quitting,
}

#[derive(Clone, Debug, Serialize)]
pub struct Startup {
    pub phase: Phase,
    /// The last setup step (stage, phase, message, detail, percent).
    pub step: Option<SetupLine>,
    pub detail: String,
    pub readiness: Option<Readiness>,
    pub error: Option<String>,
    /// Where the chat was loaded from: "host", "placeholder" or an override.
    pub chat: Option<String>,
    pub log: VecDeque<String>,
    pub started_ms: u64,
    pub elapsed_ms: u64,
}

pub struct Shell {
    pub platform: platform::Current,
    pub endpoint: Endpoint,
    pub support: PathBuf,
    /// EARENDEL_SHELL_SKIP_SETUP=1: development only, the host is started by hand.
    pub skip_setup: bool,
    /// EARENDEL_SHELL_UI_URL: development only, load the chat from there.
    pub ui_override: Option<String>,
    /// The bundled web chat (`Resources/chat-ui`), served by the shell itself for the setup page
    /// (core `ui`); outside a bundle EARENDEL_SHELL_SETUP_UI names one (development only). None: the
    /// shell's own start-up screen.
    pub setup_ui: Option<PathBuf>,
    pub state: Mutex<Startup>,
    setup_pid: Mutex<Option<u32>>,
    /// Bumped by Retry: an older sequence stops at its next look.
    generation: AtomicU64,
    /// What the setup page has been told in this run (replayed on each load of the page).
    feed: Mutex<Feed>,
    /// Setup's `EARENDEL_DOCKER_CHATS` state: kept for the offer once the chat is open (N11.7), never
    /// shown on the setup page (as in the Swift app).
    pub docker_chats: Mutex<Option<String>>,
    /// The quit sequence runs (its question may still be open, and Cancel clears it).
    pub quitting: AtomicBool,
    /// The quit went ahead (past its question): the watchers stop for good. Not `quitting`, which a
    /// cancelled question clears again after the watchers would already have ended.
    pub leaving: AtomicBool,
    /// The page's answer to the running quit's `beforeQuit` (its request id and where it goes).
    quit_reply: Mutex<Option<(u64, std::sync::mpsc::Sender<String>)>>,
    /// Arc's notifications: the person's switches and the stream watcher (notices.rs).
    pub notices: crate::notices::Notices,
    /// The services behind the open chat: polls, banner, restarts (services.rs).
    pub services: crate::services::Services,
    /// Shortcut recorders listening in the page (bridge `recordingShortcut`): the menus carry no keys
    /// meanwhile (main.rs `install_menu`).
    pub recorders: Mutex<earendel_shell_core::shortcuts::Recorders>,
    /// What the menus' check marks show (view mode, panel, Open WebUI's sidebar, appearance).
    pub marks: Mutex<earendel_shell_core::menus::Marks>,
    /// The language choice last given to macOS (`AppleLanguages`, prefs.rs).
    pub apple_languages: Mutex<Option<String>>,
    /// The host the shell starts with the launch's key (N12.31, host.rs).
    pub host: crate::host::Host,
    /// The chat page was opened in this run of the app: once by «Enter now» while setup still downloads
    /// (founder, 2026-12-07), or after setup. A second opening would reload the page under the person.
    chat_opened: AtomicBool,
    started: Instant,
}

pub type Shared = Arc<Shell>;

/// The lines for the setup page (shell/bridge.d.ts `earendel.setup`) of the current run.
#[derive(Default)]
struct Feed {
    lines: Vec<String>,
    /// The setup page has loaded and not been left: lines go to it as they come.
    shown: bool,
}

/// Lines kept for a replay (core `setup::page::keep` says which).
const FEED_LIMIT: usize = 5000;

/// The page's receiver for one setup line (defined by the init script, main.rs).
fn feed_script(lines: &[String]) -> String {
    format!(
        "(function(l){{if(!window.__earendelShellSetup)return;for(var i=0;i<l.length;i++)window.__earendelShellSetup(l[i]);}})({})",
        serde_json::to_string(lines).unwrap_or_else(|_| "[]".into())
    )
}

fn epoch_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

impl Shell {
    pub fn from_env() -> Shared {
        let platform = platform::Current;
        let port = std::env::var("EARENDEL_SHELL_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(earendel_shell_core::host::PORT);
        let support = platform.support_dir();
        let setup_ui = match platform.resources_dir() {
            Some(resources) => Some(resources.join("chat-ui")),
            None => std::env::var_os("EARENDEL_SHELL_SETUP_UI").map(PathBuf::from),
        }
        .filter(|dir| ui::is_build(dir));
        let notices = crate::notices::Notices::new(&support);
        let host = crate::host::Host::new(&platform);
        Arc::new(Shell {
            platform,
            endpoint: Endpoint { port },
            support,
            skip_setup: std::env::var("EARENDEL_SHELL_SKIP_SETUP").is_ok_and(|v| v == "1"),
            ui_override: std::env::var("EARENDEL_SHELL_UI_URL").ok().filter(|u| !u.is_empty()),
            setup_ui,
            state: Mutex::new(Startup {
                phase: Phase::Setup,
                step: None,
                detail: String::new(),
                readiness: None,
                error: None,
                chat: None,
                log: VecDeque::new(),
                started_ms: epoch_ms(),
                elapsed_ms: 0,
            }),
            setup_pid: Mutex::new(None),
            generation: AtomicU64::new(0),
            feed: Mutex::new(Feed::default()),
            docker_chats: Mutex::new(None),
            quitting: AtomicBool::new(false),
            leaving: AtomicBool::new(false),
            quit_reply: Mutex::new(None),
            notices,
            services: crate::services::Services::default(),
            recorders: Mutex::default(),
            marks: Mutex::default(),
            apple_languages: Mutex::default(),
            host,
            chat_opened: AtomicBool::new(false),
            started: Instant::now(),
        })
    }

    pub fn snapshot(&self) -> Startup {
        let mut s = self.state.lock().unwrap().clone();
        s.elapsed_ms = self.started.elapsed().as_millis() as u64;
        s
    }

    fn update<R: Runtime>(&self, app: &AppHandle<R>, f: impl FnOnce(&mut Startup)) {
        {
            let mut s = self.state.lock().unwrap();
            f(&mut s);
            while s.log.len() > 200 {
                s.log.pop_front();
            }
        }
        let _ = app.emit("shell-state", self.snapshot());
    }

    /// The menus' shortcut choices (core `shortcuts`).
    pub fn shortcuts_file(&self) -> PathBuf {
        self.support.join("shell/shortcuts.json")
    }

    /// Where the bridge is given: the shell's own pages, the bundled chat it serves, the host's chat.
    pub fn origins(&self) -> [String; 4] {
        ["tauri://localhost".into(), ui::ORIGIN.into(), self.endpoint.origin(), format!("http://localhost:{}", self.endpoint.port)]
    }

    /// Starts (or restarts, after Retry) the sequence on a thread of its own.
    pub fn start<R: Runtime>(self: &Shared, app: AppHandle<R>) {
        crate::migrate::note_start(&self.support);
        let gen = {
            // Under the feed's lock: an older run can no longer add a line once this one starts.
            let mut feed = self.feed.lock().unwrap();
            feed.lines.clear();
            self.generation.fetch_add(1, Ordering::SeqCst) + 1
        };
        let shell = self.clone();
        std::thread::spawn(move || shell.run(app, gen));
    }

    /// Tells the setup page one line of run `gen` (nothing once a newer run started).
    fn say<R: Runtime>(&self, app: &AppHandle<R>, gen: u64, line: String) {
        let mut feed = self.feed.lock().unwrap();
        if !self.current(gen) {
            return;
        }
        if feed.shown {
            if let Some(w) = crate::main_page(app) {
                let _ = w.eval(feed_script(std::slice::from_ref(&line)));
            }
        }
        setup::page::keep(&mut feed.lines, line, FEED_LIMIT);
    }

    /// The setup page finished loading (first time, or ⌘R): it gets the whole run so far. Once the chat
    /// was opened, the setup page is never what the window should show (WebKit's right-click «Back» on
    /// the chat's background, rc.12 walk): the chat comes back, as the services' reload brings it.
    pub fn setup_page_loaded<R: Runtime>(self: &Shared, app: &AppHandle<R>) {
        if self.chat_opened.load(Ordering::SeqCst) {
            eprintln!("[earendel-shell] the setup page came back after the chat opened: the chat again");
            crate::services::reload(self, app);
            return;
        }
        let mut feed = self.feed.lock().unwrap();
        feed.shown = true;
        if let Some(w) = crate::main_page(app) {
            let _ = w.eval(feed_script(&feed.lines));
        }
    }

    /// The web view is loading another page (or the setup page again).
    pub fn setup_page_left(&self) {
        self.feed.lock().unwrap().shown = false;
    }

    /// The setup page is what the window shows: the chat's menu commands wait (they would start the
    /// app's page on an origin with no host behind it).
    pub fn on_setup_page(&self) -> bool {
        self.feed.lock().unwrap().shown
    }

    fn current(&self, gen: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == gen && !self.quitting.load(Ordering::SeqCst)
    }

    fn run<R: Runtime>(self: &Shared, app: AppHandle<R>, gen: u64) {
        self.update(&app, |s| {
            s.phase = Phase::Setup;
            s.error = None;
            s.readiness = None;
        });
        if let Err(why) = self.prepare_preview() {
            self.say(&app, gen, setup::page::shell("gave-up", Some(&why)));
            self.update(&app, |s| {
                s.phase = Phase::SetupFailed;
                s.error = Some(why);
            });
            return;
        }
        if !self.skip_setup {
            // Outside a bundle (no setup to run) EARENDEL_SHELL_SETUP_CMD may name a stand-in that
            // prints setup-runner's lines: development only, a bundle always runs its own setup.
            match self.setup_command() {
                Some(cmd) => {
                    if let Err(reason) = self.run_setup(&app, cmd, gen) {
                        if self.current(gen) {
                            self.update(&app, |s| {
                                s.phase = Phase::SetupFailed;
                                s.error = Some(reason);
                            });
                        }
                        return;
                    }
                }
                None => {
                    let note = "Not inside an app bundle: setup skipped, waiting for a host started by hand.";
                    self.say(&app, gen, note.into());
                    self.update(&app, |s| s.log.push_back(note.into()));
                }
            }
        } else {
            self.say(&app, gen, "Setup skipped (EARENDEL_SHELL_SKIP_SETUP): waiting for a host started by hand.".into());
        }
        if !self.current(gen) {
            return;
        }
        if self.chat_opened.load(Ordering::SeqCst) {
            // «Enter now» already started the host and opened the chat: setup finished behind it.
            self.update(&app, |s| s.phase = Phase::Open);
            return;
        }
        if self.host.starts_host() {
            // As setup did: up to 60 s for the host to listen (it prepares its sessions first).
            self.say(&app, gen, setup::page::shell("host-down", None));
            if let Err(why) = self.host.ensure(self, false).and_then(|()| self.host.wait_listening(self, Duration::from_secs(60))) {
                self.say(&app, gen, setup::page::shell("gave-up", Some(&why)));
                self.update(&app, |s| {
                    s.phase = Phase::GaveUp;
                    s.error = Some(why);
                });
                return;
            }
        } else {
            let note = format!(
                "No host binary to start (development): the host on port {} was not started by the shell and has no key, so confirmChange cannot work.",
                self.endpoint.port
            );
            eprintln!("[earendel-shell] {note}");
            self.update(&app, |s| s.log.push_back(note));
        }
        self.update(&app, |s| s.phase = Phase::Waiting);
        let waiter = Waiter { open_when_answering: self.setup_ui.is_some(), ..Waiter::default() };
        let since = Instant::now();
        let mut told = String::new();
        loop {
            if !self.current(gen) {
                return;
            }
            if let Some(why) = self.host.ended_reason(self) {
                self.say(&app, gen, setup::page::shell("gave-up", Some(&why)));
                self.update(&app, |s| {
                    s.phase = Phase::GaveUp;
                    s.error = Some(why);
                });
                return;
            }
            let state = readiness::probe(self.endpoint, &self.support);
            let step = waiter.step(&state, since.elapsed());
            self.update(&app, |s| s.readiness = Some(state.clone()));
            // The setup page hears each change of state once, then the final line.
            let line = setup::page::waiting(&state);
            if line != told && step != Step::GiveUp {
                self.say(&app, gen, line.clone());
                told = line;
            }
            match step {
                Step::Open => {
                    // A host that does not know the key (chat protocol before 1.15) would refuse every
                    // confirmation: the chat is not opened on it.
                    if self.host.starts_host() {
                        let protocol = self.host.protocol(self);
                        if !protocol.as_deref().is_some_and(earendel_shell_core::host::key_protocol) {
                            let why = earendel_shell_core::host::too_old(protocol.as_deref(), self.notices.english());
                            eprintln!("[earendel-shell] host: protocol {protocol:?} does not know the key; not opened");
                            self.say(&app, gen, setup::page::shell("gave-up", Some(&why)));
                            self.update(&app, |s| {
                                s.phase = Phase::GaveUp;
                                s.error = Some(why);
                            });
                            return;
                        }
                    }
                    self.open_chat(&app);
                    return;
                }
                Step::GiveUp => {
                    self.say(&app, gen, setup::page::gave_up(&state));
                    self.update(&app, |s| s.phase = Phase::GaveUp);
                    return;
                }
                Step::Wait => std::thread::sleep(Duration::from_secs(1)),
            }
        }
    }

    /// Never let setup attach to a release engine. A retry or restart may
    /// find the engine already started by this same preview.
    fn prepare_preview(&self) -> Result<(), String> {
        let Some(models) = crate::PREVIEW_MODELS.filter(|p| !p.is_empty()) else { return Ok(()) };
        let english = self.notices.english();
        let port = earendel_shell_core::preview::ENGINE_PORT;
        let ours = self.platform.resources_dir().map(|dir| dir.join("earendel-engine"));
        let foreign = |exe: &std::path::Path| ours.as_deref() != Some(exe);
        let occupied = self.platform.listener(port).is_some_and(|(_, exe)| foreign(&exe));
        // A release may be running on another port. Do not start a second
        // engine or let setup retire a helper that belongs to another app.
        let other = std::process::Command::new("/usr/bin/pgrep").args(["-x", "earendel-engine"]).output()
            .map(|out| String::from_utf8_lossy(&out.stdout).lines().filter_map(|s| s.parse().ok())
                .any(|pid| self.platform.executable(pid).is_some_and(|exe| foreign(&exe))))
            .unwrap_or(true);
        if occupied || other {
            return Err(if english {
                format!("Another engine is running or port {port} is busy. Quit the other app and try again.")
            } else {
                format!("Un altro motore è attivo o la porta {port} è occupata. Chiudi l’altra app e riprova.")
            });
        }
        earendel_shell_core::preview::prepare(&self.support, std::path::Path::new(models), english)
    }

    /// The bundle's setup; outside a bundle EARENDEL_SHELL_SETUP_CMD may name a stand-in that prints
    /// setup-runner's lines (development only, a bundle always runs its own setup).
    fn setup_command(&self) -> Option<std::process::Command> {
        let mut cmd = self.platform.setup_command(env!("CARGO_PKG_VERSION")).or_else(|| std::env::var_os("EARENDEL_SHELL_SETUP_CMD").map(std::process::Command::new))?;
        if self.host.starts_host() {
            // Setup prepares the engine and the models; the shell starts the host with its key.
            cmd.env("EARENDEL_SHELL_STARTS_HOST", "1");
        }
        Some(cmd)
    }

    /// N3.6: setup again while the chat is open (`--engine`: the engine alone), as the Swift app's
    /// `restart(kind)`. Nothing goes to the setup page (the chat is shown; the banner tells); the
    /// failure's own sentence comes back as the reason. Ok(()) when it ended well.
    pub fn restart_setup(&self, engine_only: bool) -> Result<(), Option<String>> {
        self.prepare_preview().map_err(Some)?;
        let mut pid = self.setup_pid.lock().unwrap();
        if pid.is_some() {
            let english = self.notices.english();
            return Err(Some(if english { "another setup is running." } else { "un’altra preparazione è in corso." }.into()));
        }
        let Some(mut cmd) = self.setup_command() else {
            return Err(Some("no setup to run outside the app bundle".into()));
        };
        if engine_only {
            cmd.arg("--engine");
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::null()).stdin(Stdio::null());
        let mut child = cmd.spawn().map_err(|e| Some(e.to_string()))?;
        *pid = Some(child.id());
        drop(pid);
        let mut reason = None;
        if let Some(out) = child.stdout.take() {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(text) = earendel_shell_core::services::preparation_failure(&line) {
                    reason = Some(text);
                }
            }
        }
        let status = child.wait();
        *self.setup_pid.lock().unwrap() = None;
        eprintln!("[earendel-shell] services: setup{} ended {status:?}", if engine_only { " --engine" } else { "" });
        match status {
            Ok(s) if s.success() && reason.is_none() => {
                if engine_only {
                    return Ok(());
                }
                // The host again, with the same key (a silent one of this run is replaced).
                self.host.ensure(self, true).and_then(|()| self.host.wait_listening(self, Duration::from_secs(60))).map_err(Some)
            }
            _ => Err(reason),
        }
    }

    /// Runs setup to its end; Err carries the reason the page shows.
    fn run_setup<R: Runtime>(self: &Shared, app: &AppHandle<R>, mut cmd: std::process::Command, gen: u64) -> Result<(), String> {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null());
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                for line in setup::page::not_started(&e.to_string()) {
                    self.say(app, gen, line);
                }
                return Err(format!("Setup could not start: {e}"));
            }
        };
        *self.setup_pid.lock().unwrap() = Some(child.id());
        let stderr = child.stderr.take().map(BufReader::new);
        let failure: Arc<Mutex<Option<String>>> = Arc::default();
        // setup-runner writes its events on stdout; anything on stderr goes to the log.
        let err_thread = stderr.map(|r| {
            let (app, shell) = (app.clone(), self.clone());
            std::thread::spawn(move || {
                for line in r.lines().map_while(Result::ok) {
                    shell.update(&app, |s| s.log.push_back(line));
                }
            })
        });
        if let Some(out) = child.stdout.take() {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(state) = line.strip_prefix("EARENDEL_DOCKER_CHATS") {
                    *self.docker_chats.lock().unwrap() = Some(state.trim().to_string());
                    continue;
                }
                // The setup page gets every other line as written (it reads them itself).
                self.say(app, gen, line.clone());
                let parsed = setup::parse(&line);
                if parsed.is_failure() {
                    if let SetupLine::Step { message, detail, .. } = &parsed {
                        *failure.lock().unwrap() = Some(if detail.is_empty() { message.clone() } else { detail.clone() });
                    }
                }
                self.update(app, |s| match &parsed {
                    SetupLine::Step { message, detail, .. } => {
                        s.detail = if detail.is_empty() { message.clone() } else { detail.clone() };
                        s.log.push_back(line.clone());
                        s.step = Some(parsed.clone());
                    }
                    SetupLine::Detail { text } => {
                        s.detail = text.clone();
                        s.log.push_back(text.clone());
                    }
                    SetupLine::Heartbeat => {}
                    SetupLine::Other { text } => s.log.push_back(text.clone()),
                });
            }
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        *self.setup_pid.lock().unwrap() = None;
        if let Some(t) = err_thread {
            let _ = t.join();
        }
        let failure = failure.lock().unwrap().take();
        {
            use std::os::unix::process::ExitStatusExt;
            for line in setup::page::ended(status.code(), status.signal(), failure.as_deref()) {
                self.say(app, gen, line);
            }
        }
        if let Some(reason) = failure {
            return Err(reason);
        }
        if !status.success() {
            return Err(format!("Setup ended with {status}. The log is in Application Support/Earendel."));
        }
        Ok(())
    }

    /// The chat's address: the override, the host's served UI when it answers, else the placeholder.
    /// Where the web view goes: an override, the host's chat page through a one-time ticket
    /// (contract 1.1.0 §2.1), or the shell's placeholder when this host serves no page.
    /// The third value says why the placeholder was chosen.
    pub fn chat_url(&self) -> (String, &'static str, Option<String>) {
        if let Some(url) = &self.ui_override {
            return (url.clone(), "override", None);
        }
        match page::address(self.endpoint, &self.support, None) {
            Page::Open(url) => (url, "host", None),
            Page::NotServed { why } | Page::Down { why } => (format!("tauri://localhost/{PLACEHOLDER}"), "placeholder", Some(why)),
        }
    }

    /// Loads the chat (also «Open the chat anyway»), then follows the app stream (N10) and the services
    /// behind it (N3.6).
    pub fn open_chat<R: Runtime>(self: &Shared, app: &AppHandle<R>) {
        if self.chat_opened.swap(true, Ordering::SeqCst) {
            self.update(app, |s| s.phase = Phase::Open);
            return;
        }
        let (url, from, why) = self.chat_url();
        self.update(app, |s| {
            s.phase = Phase::Open;
            s.chat = Some(from.to_string());
            if let Some(why) = why {
                s.log.push_back(format!("Chat page: {why}. The placeholder is shown."));
            }
        });
        // On the first open the Swift app's choices are carried over first (bounded wait).
        let window = crate::main_page(app);
        let load = move || {
            if let (Some(w), Ok(u)) = (window, url.parse()) {
                let _ = w.navigate(u);
            }
        };
        crate::notices::watch(self.clone());
        crate::clients::watch(self.clone(), app.clone());
        crate::migrate::once_then(self.clone(), load);
        crate::services::watch(self.clone(), app.clone());
    }

    /// «Enter now» on the setup page (founder, 2026-12-07): the chat opens while setup keeps downloading
    /// the models behind it. The host is started as after setup (up to 60 s to listen); the chat says
    /// itself that no model answers yet, and setup's own end then leaves the open chat alone.
    pub fn enter_now<R: Runtime>(self: &Shared, app: AppHandle<R>) {
        if self.chat_opened.load(Ordering::SeqCst) {
            return;
        }
        let shell = self.clone();
        std::thread::spawn(move || {
            if shell.host.starts_host() {
                if let Err(why) = shell.host.ensure(&shell, false).and_then(|()| shell.host.wait_listening(&shell, Duration::from_secs(60))) {
                    eprintln!("[earendel-shell] enter now: the host did not start ({why}); setup goes on");
                    return;
                }
            }
            eprintln!("[earendel-shell] enter now: the chat opens while setup goes on");
            shell.open_chat(&app);
        });
    }

    pub fn retry<R: Runtime>(self: &Shared, app: AppHandle<R>) {
        if self.setup_pid.lock().unwrap().is_some() {
            return;
        }
        self.start(app);
    }

    /// `earendel.beforeQuit({ running })` on the page (shell/bridge.d.ts): None when the page has none or does
    /// not say within 2 s that it is asking; once it is asking, its answer is waited for as long as the
    /// person takes (it shows a question).
    fn ask_page<R: Runtime>(&self, app: &AppHandle<R>, running: bool) -> Option<quit::PageAnswer> {
        let w = crate::main_page(app)?;
        let (tx, rx) = std::sync::mpsc::channel();
        let id = epoch_ms();
        *self.quit_reply.lock().unwrap() = Some((id, tx));
        if let Some(window) = crate::main_window(app) {
            let _ = window.show();
            let _ = window.set_focus();
        }
        let script = format!(
            "(function(){{var id={id},send=function(a){{try{{window.__TAURI_INTERNALS__.invoke('quit_answer',{{id:id,answer:String(a)}})}}catch(_){{}}}};\
             var e=window.earendel;if(!e||typeof e.beforeQuit!=='function'){{send('none');return;}}send('pending');\
             Promise.resolve().then(function(){{return e.beforeQuit({{running:{running}}})}}).then(send,function(){{send('ask')}});}})()"
        );
        let answer = (|| {
            w.eval(script).ok()?;
            let mut first = rx.recv_timeout(Duration::from_secs(2)).ok()?;
            if first == "pending" {
                first = rx.recv().ok()?;
            }
            (first != "none").then(|| quit::page_answer(&first))
        })();
        *self.quit_reply.lock().unwrap() = None;
        answer
    }

    /// The page's reply to `ask_page` (bridge `quit_answer`).
    pub fn quit_answer(&self, id: u64, answer: String) {
        if let Some((want, tx)) = self.quit_reply.lock().unwrap().as_ref() {
            if *want == id {
                let _ = tx.send(answer);
            }
        }
    }

    /// The quit sequence; true when the app may end. Runs off the main thread. `relaunching`
    /// (Settings › Restart now): no question, the new copy already waits for this one (core
    /// `quit::needs_question`); the running work still stops.
    pub fn quit<R: Runtime>(&self, app: &AppHandle<R>, relaunching: bool) -> bool {
        if self.quitting.swap(true, Ordering::SeqCst) {
            return false;
        }
        let token = token::read(&self.support);
        let jobs = token.as_deref().map(|t| quit::running_jobs(self.endpoint, t).unwrap_or_default()).unwrap_or_default();
        // Chat answers too, as 0.5 asked for any running turn (rc.12: Quit closed at once while Arc answered).
        let answers = token.as_deref().map(|t| quit::running_answers(self.endpoint, t).unwrap_or_default()).unwrap_or_default();
        let running = quit::to_stop(&jobs, &answers);
        // The page first (unsaved editor files, N6.11): its own question already says that the work stops.
        let page = if quit::page_asked(relaunching) { self.ask_page(app, !running.is_empty()) } else { None };
        let step = quit::quit_step(running.len(), relaunching, page);
        eprintln!("[earendel-shell] quit: page answered {page:?}, next {step:?}");
        if step == quit::QuitStep::Stay {
            self.quitting.store(false, Ordering::SeqCst);
            return false;
        }
        if step == quit::QuitStep::AskRunning {
            use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
            let (title, text, go, cancel) = quit::question(self.notices.english());
            // A sheet on the window: without a parent rfd shows a system alert outside the app
            // (CFUserNotification), which a person may not connect with Earendel.
            let mut dialog = app.dialog().message(text);
            if let Some(w) = crate::main_window(app) {
                let _ = w.show();
                let _ = w.set_focus();
                dialog = dialog.parent(&w);
            }
            let go = dialog.title(title).kind(MessageDialogKind::Warning).buttons(MessageDialogButtons::OkCancelCustom(go.into(), cancel.into())).blocking_show();
            if !go {
                self.quitting.store(false, Ordering::SeqCst);
                return false;
            }
        }
        // The host and the engine stop on purpose now: nothing restarts them (N3.6), and the watchers end.
        self.leaving.store(true, Ordering::SeqCst);
        self.services.quit();
        self.update(app, |s| s.phase = Phase::Quitting);
        let mut report = Vec::new();
        if let (Some(token), false) = (token.as_deref(), running.is_empty()) {
            let stopped = quit::stop_conversations(self.endpoint, token, &running);
            report.push(format!("stop: {stopped:?}"));
            let ended = quit::wait_stopped(Duration::from_secs(10), || {
                quit::running_jobs(self.endpoint, token).map(|j| j.len()).unwrap_or(0) + quit::running_answers(self.endpoint, token).map(|a| a.len()).unwrap_or(0)
            });
            report.push(format!("work ended: {ended}"));
        }
        if let Some(pid) = self.setup_pid.lock().unwrap().take() {
            // setup-runner stops its whole process group on SIGTERM.
            // SAFETY: plain syscall on our own child.
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
            report.push(format!("setup {pid} stopped"));
        }
        let host = match self.host.stop(self, Duration::from_secs(15)) {
            Some((pid, true, after_ms)) => HostStop::Stopped { pid: pid as i32, after_ms },
            Some((pid, false, _)) => HostStop::StillRunning { pid: pid as i32 },
            None => self.platform.stop_host(15_000),
        };
        report.push(format!("host: {host:?}"));
        if matches!(host, HostStop::NotOurs { .. }) {
            report.push("the host was not started by this app: left running".into());
        }
        let _ = std::fs::create_dir_all(self.support.join("shell"));
        let _ = std::fs::write(self.support.join("shell/last-quit.txt"), format!("{}\n", report.join("\n")));
        eprintln!("[earendel-shell] quit: {}", report.join("; "));
        true
    }
}
