//! The services behind the open chat (N3.6): every 5 s the host and the engine are polled, core
//! `services::ServiceRecovery` decides, and this file performs: the banner goes to the page (event
//! `earendel:services`, bridge `services()` for a page that loads later), a restart runs setup again
//! (`--engine` for the engine alone), a reload opens the chat again through a fresh ticket.
//!
//! The Swift app polled `/earendel/task-loop`, whose 503 meant Open WebUI behind the host was down. The
//! 0.6.0 chat is served by the host itself (chat protocol v1), so the poll is the protocol's own
//! `GET /earendel/chat/v1/system`: refused, silent or answering, with the same rules.

use crate::platform::Platform;
use crate::shell::Shared;
use earendel_shell_core::http::{self, Endpoint, HttpError, Request};
use earendel_shell_core::page::{self, Page};
use earendel_shell_core::services::{ServiceAction, ServiceButton, ServiceRecovery, ServiceRestart};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Runtime};

const HEALTH: &str = "/earendel/chat/v1/system";
const POLL: Duration = Duration::from_secs(5);
const POLL_TIMEOUT: Duration = Duration::from_secs(4);

/// What the page shows over the chat (shell/bridge.d.ts `ServiceBanner`).
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Banner {
    pub text: String,
    /// `reloadChat`, `restartServices` or `retry`; None: no button.
    pub button: Option<&'static str>,
    pub button_title: Option<&'static str>,
    /// A spinner: something is being done.
    pub busy: bool,
}

#[derive(Default)]
pub struct Services {
    recovery: Mutex<ServiceRecovery>,
    banner: Mutex<Option<Banner>>,
    polling: AtomicBool,
}

impl Services {
    /// False while a service is down, silent or being restarted: Quick Entry sends nothing meanwhile.
    pub fn answering(&self) -> bool {
        self.recovery.lock().unwrap().answering()
    }

    /// The banner now (None: none shown).
    pub fn banner(&self) -> Option<Banner> {
        self.banner.lock().unwrap().clone()
    }

    /// The quit goes ahead: nothing restarts what stops with it.
    pub fn quit(&self) {
        self.recovery.lock().unwrap().quit();
    }

    /// A restore stops the host and the chat on purpose: nothing restarts them until it ends.
    pub fn hold(&self) {
        self.recovery.lock().unwrap().hold();
    }

    /// The restore ended with nothing changed (`stopped`: setup had stopped the host and the chat).
    pub fn release<R: Runtime>(&self, shell: &Shared, app: &AppHandle<R>, stopped: bool) {
        let actions = self.decide(shell, |r| r.release(stopped));
        perform(shell, app, actions);
    }

    /// One decision, in the language of the host's settings.
    fn decide(&self, shell: &Shared, f: impl FnOnce(&mut ServiceRecovery) -> Vec<ServiceAction>) -> Vec<ServiceAction> {
        let mut recovery = self.recovery.lock().unwrap();
        recovery.english = shell.notices.english();
        f(&mut recovery)
    }
}

/// Starts the polls once the chat is open (once per run of the app).
pub fn watch<R: Runtime>(shell: Shared, app: AppHandle<R>) {
    if shell.services.polling.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        while !shell.leaving.load(Ordering::SeqCst) {
            std::thread::sleep(POLL);
            if shell.leaving.load(Ordering::SeqCst) {
                return;
            }
            let (code, refused) = health(&shell);
            let actions = shell.services.decide(&shell, |r| r.health(code, refused));
            perform(&shell, &app, actions);
            let (answered, refused) = engine(&shell);
            let actions = shell.services.decide(&shell, |r| r.engine(answered, refused));
            perform(&shell, &app, actions);
        }
    });
}

/// The host's reply: status code (0 for none) and whether the connection was refused.
fn health(shell: &Shared) -> (u16, bool) {
    let token = earendel_shell_core::token::read(&shell.support);
    let mut req = Request::get(HEALTH, token.as_deref());
    req.timeout = POLL_TIMEOUT;
    match http::send(shell.endpoint, &req) {
        Ok(reply) => (reply.status, false),
        Err(HttpError::Refused) => (0, true),
        Err(_) => (0, false),
    }
}

/// The engine where it is now (`<support>/engine-port`): answered, refused.
fn engine(shell: &Shared) -> (bool, bool) {
    let port = earendel_shell_core::engine::port(std::env::var("EARENDEL_ENGINE_PORT").ok().as_deref(), &shell.platform.support_dir());
    let mut req = Request::get("/api/version", None);
    req.timeout = POLL_TIMEOUT;
    match http::send(Endpoint { port }, &req) {
        Ok(reply) => (reply.status == 200, false),
        Err(HttpError::Refused) => (false, true),
        Err(_) => (false, false),
    }
}

/// The banner's button (bridge `servicePressed`).
pub fn pressed<R: Runtime>(shell: &Shared, app: &AppHandle<R>) {
    let actions = shell.services.decide(shell, |r| r.pressed());
    perform(shell, app, actions);
}

/// The chat page finished loading from the host.
pub fn page_loaded<R: Runtime>(shell: &Shared, app: &AppHandle<R>) {
    if !shell.services.polling.load(Ordering::SeqCst) {
        return;
    }
    let actions = shell.services.decide(shell, |r| r.page_loaded());
    perform(shell, app, actions);
}

/// What core decided, done.
pub fn perform<R: Runtime>(shell: &Shared, app: &AppHandle<R>, actions: Vec<ServiceAction>) {
    for action in actions {
        match action {
            ServiceAction::Show { text, button, busy } => {
                let english = shell.notices.english();
                show(app, shell, Some(Banner { text, button: button.map(ServiceButton::key), button_title: button.map(|b| b.title(english)), busy }));
            }
            ServiceAction::Hide => show(app, shell, None),
            ServiceAction::Restart(kind) => {
                let (shell, app) = (shell.clone(), app.clone());
                std::thread::spawn(move || {
                    let ended = shell.restart_setup(kind == ServiceRestart::Engine);
                    let actions = shell.services.decide(&shell, |r| match &ended {
                        Ok(()) => r.restart_ended(true, None),
                        Err(reason) => r.restart_ended(false, reason.as_deref()),
                    });
                    perform(&shell, &app, actions);
                });
            }
            ServiceAction::ReloadChat { after } => {
                let (shell, app) = (shell.clone(), app.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(after));
                    reload(&shell, &app);
                });
            }
        }
    }
}

fn show<R: Runtime>(app: &AppHandle<R>, shell: &Shared, banner: Option<Banner>) {
    {
        let mut now = shell.services.banner.lock().unwrap();
        if *now == banner {
            return;
        }
        now.clone_from(&banner);
    }
    eprintln!("[earendel-shell] services: banner {}", banner.as_ref().map(|b| b.text.as_str()).unwrap_or("hidden"));
    if let Some(w) = crate::main_page(app) {
        let detail = serde_json::to_string(&banner).unwrap_or_else(|_| "null".into());
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('earendel:services', {{ detail: {detail} }}))"));
    }
}

/// The chat again on the page it showed, with a fresh ticket, by the same rule as opening it (an
/// override, or the placeholder for a host that serves no page); a host that does not answer is a
/// failed load (core decides when to try again).
pub(crate) fn reload<R: Runtime>(shell: &Shared, app: &AppHandle<R>) {
    if shell.leaving.load(Ordering::SeqCst) {
        return;
    }
    let Some(w) = crate::main_page(app) else { return };
    let here = w.url().ok().filter(|u| u.origin().ascii_serialization() == shell.endpoint.origin()).map(|u| u.path().to_string());
    let target = match (&shell.ui_override, page::address(shell.endpoint, &shell.support, here.as_deref())) {
        (Some(url), _) => url.clone(),
        (None, Page::Open(url)) => url,
        (None, Page::NotServed { why }) => {
            eprintln!("[earendel-shell] services: the host serves no chat page ({why}): the placeholder");
            format!("tauri://localhost/{}", crate::shell::PLACEHOLDER)
        }
        (None, Page::Down { why }) => {
            eprintln!("[earendel-shell] services: chat not reloaded ({why})");
            let actions = shell.services.decide(shell, |r| r.page_failed(false));
            perform(shell, app, actions);
            return;
        }
    };
    if let Ok(u) = target.parse() {
        let _ = w.navigate(u);
    }
}
