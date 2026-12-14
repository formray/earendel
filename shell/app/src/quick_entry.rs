//! Quick Entry in the app (native inventory N9.1–N9.4; core `quick_entry` holds the logic and its
//! tests): the global key (Carbon, `platform::hotkey`), the panel (a small always-on-top window with
//! the shell's page `ui/quick-entry.html`) and the send through the host's v1 chat. The page's
//! Settings › General calls `setQuickEntry` (shell/bridge.d.ts) and stores the choice in `/preferences`
//! once the shell accepted it; at launch the shell registers what `/preferences` holds.

use crate::platform::hotkey::{self, Carbon};
use crate::platform::Platform;
use crate::shell::Shared;
use earendel_shell_core::http::{self, Request};
use earendel_shell_core::quick_entry::{self as core, Center, FromPreferences, Outgoing, Panel, PanelView, Seen, SendFailure, Shortcut};
use earendel_shell_core::shortcuts;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder};

pub const LABEL: &str = "quick-entry";
const CHAT: &str = "/earendel/chat/v1";
/// The panel's size in points (the Swift panel's 640 × 132, plus the line that says why a send failed).
const WIDTH: f64 = 640.0;
const HEIGHT: f64 = 156.0;

#[derive(Default)]
pub struct QuickEntry {
    center: Mutex<Center>,
    panel: Mutex<Panel>,
    /// The app in front when the panel opened: it gets the keyboard back when the panel goes.
    previous: Mutex<Option<i32>>,
    /// Earendel was hidden (⌘H) when the panel opened: the main window stays out of sight (`core::main_window_after`).
    hidden_at_open: Mutex<bool>,
    /// The last `/preferences` values acted on: a GET and a `preferences.updated` with the same values
    /// arrive together at launch, and only the first registers.
    seen: Mutex<Seen>,
}

/// Runs `f` on the main thread (Carbon's event target is the application's) and waits for it. Never
/// from the main thread itself.
fn on_main<T: Send + 'static>(app: &AppHandle, f: impl FnOnce(&AppHandle) -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(f(&handle));
    })
    .ok()?;
    rx.recv().ok()
}

fn log(center: &mut Center) {
    for line in center.take_log() {
        eprintln!("[earendel-shell] quick entry: {line}");
    }
}

/// Registers the choice, or turns the key off; `start` is the launch's (a refusal is kept, not answered).
fn register(app: &AppHandle, enabled: bool, shortcut: Shortcut, dictation: Option<Option<Shortcut>>, start: bool) -> Result<(), String> {
    let shell = app.state::<Shared>().inner().clone();
    let english = shell.notices.english();
    let menu = core::menu_keys(&shortcuts::load(&shell.shortcuts_file()), english);
    on_main(app, move |app| {
        let system = hotkey::system_shortcuts();
        let state = app.state::<QuickEntry>();
        let mut center = state.center.lock().unwrap();
        if let Some(dictation) = dictation {
            center.dictation = dictation;
        }
        let result = if start {
            center.start(enabled, shortcut, &mut Carbon, &system, &menu, english).map_or(Ok(()), Err)
        } else {
            center.apply(shortcut, enabled, &mut Carbon, &system, &menu, english)
        };
        log(&mut center);
        result
    })
    .unwrap_or_else(|| Err("the app is closing".into()))
}

/// The key opens and closes the panel; set once at start-up.
pub fn install(app: &AppHandle) {
    let handle = app.clone();
    hotkey::set_action(Box::new(move || toggle(&handle)));
}

/// `/preferences` read or changed (prefs.rs): the launch's registration, then any change made elsewhere.
pub fn from_preferences(p: &serde_json::Value) {
    let Some(app) = crate::APP.get() else { return };
    // Settings › Voice and the dictation key: the panel's microphone follows them, also while open.
    if app.state::<QuickEntry>().panel.lock().unwrap().set_dictation(core::dictation_from(p)) {
        push(app);
    }
    let enabled = p["EarendelQuickEntryEnabled"].as_bool().unwrap_or(true);
    let shortcut = Shortcut::from_pref(p["EarendelQuickEntryShortcut"].as_str().unwrap_or_default());
    let state = app.state::<QuickEntry>();
    let current = {
        let center = state.center.lock().unwrap();
        (center.enabled, center.shortcut)
    };
    let first = match state.seen.lock().unwrap().next(enabled, shortcut, current) {
        FromPreferences::Nothing => return,
        FromPreferences::Start => true,
        FromPreferences::Change => false,
    };
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(why) = register(&app, enabled, shortcut, None, first) {
            eprintln!("[earendel-shell] quick entry: {} not active: {why}", shortcut.stored());
        }
    });
}

/// A shortcut recorder started or stopped (bridge `recordingShortcut`): the key is off meanwhile.
pub fn recording(app: &AppHandle, on: bool) {
    let _ = app.run_on_main_thread({
        let app = app.clone();
        move || {
            let state = app.state::<QuickEntry>();
            let mut center = state.center.lock().unwrap();
            if on {
                center.pause(&mut Carbon);
            } else {
                center.resume(&mut Carbon);
            }
            log(&mut center);
        }
    });
}

/// The page loaded again: no recorder listens any more.
pub fn page_reset(app: &AppHandle) {
    let _ = app.run_on_main_thread({
        let app = app.clone();
        move || {
            let state = app.state::<QuickEntry>();
            let mut center = state.center.lock().unwrap();
            center.reset(&mut Carbon);
            log(&mut center);
        }
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    enabled: bool,
    /// The host's form ("control+option+49"; "" is ⌃⌥Space).
    shortcut: String,
    #[serde(default)]
    dictation_shortcut: Option<String>,
}

#[derive(Serialize)]
pub struct Answer {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    conflict: Option<String>,
}

/// Settings › General › Quick Entry (bridge `setQuickEntry`): registers the key or turns it off. A
/// refused combination changes nothing (the previous key stays) and comes back with the reason in the
/// app's language; the page stores the choice only after `ok`.
#[tauri::command]
pub async fn set_quick_entry(app: AppHandle, q: Choice) -> Result<Answer, String> {
    let shortcut = if q.shortcut.is_empty() { Some(Shortcut::STANDARD) } else { Shortcut::parse(&q.shortcut) };
    let Some(shortcut) = shortcut else { return Ok(Answer { ok: false, conflict: None }) };
    let dictation = q.dictation_shortcut.map(|d| Shortcut::parse(&d));
    tauri::async_runtime::spawn_blocking(move || match register(&app, q.enabled, shortcut, dictation, false) {
        Ok(()) => Answer { ok: true, conflict: None },
        Err(why) => Answer { ok: false, conflict: Some(why) },
    })
    .await
    .map_err(|e| e.to_string())
}

/// The key: opens the panel, or closes it when it is open (on the main thread, from Carbon).
pub fn toggle(app: &AppHandle) {
    let open = app.state::<QuickEntry>().panel.lock().unwrap().is_open();
    if open {
        close(app);
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let options = core::options(&recent(&app), app.state::<Shared>().notices.english());
        app.state::<QuickEntry>().panel.lock().unwrap().open(options);
        let _ = app.run_on_main_thread({
            let app = app.clone();
            move || show(&app)
        });
    });
}

/// The recent conversations, newest first (none when the host does not answer: a new session only).
fn recent(app: &AppHandle) -> Vec<core::Recent> {
    let shell = app.state::<Shared>().inner().clone();
    let Some(token) = earendel_shell_core::token::read(&shell.support) else { return Vec::new() };
    let path = format!("{CHAT}/conversations?limit=50");
    http::send(shell.endpoint, &Request::get(&path, Some(&token))).ok().filter(|r| r.status == 200).and_then(|r| r.json()).map(|v| core::recent_from_list(&v)).unwrap_or_default()
}

fn window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(w) = app.get_webview_window(LABEL) {
        return Some(w);
    }
    let built = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("quick-entry.html".into()))
        .title("Quick Entry")
        .inner_size(WIDTH, HEIGHT)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .decorations(false)
        .shadow(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true)
        .visible(false)
        .build();
    match built {
        Ok(w) => Some(w),
        Err(e) => {
            eprintln!("[earendel-shell] quick entry: panel not built: {e}");
            None
        }
    }
}

/// Centred on the screen with the pointer, a fifth of the way down (the Swift panel's place).
fn place(app: &AppHandle, w: &tauri::WebviewWindow) {
    let cursor = app.cursor_position().ok();
    let monitors = w.available_monitors().unwrap_or_default();
    let found = cursor.and_then(|c| {
        monitors.iter().find(|m| {
            let (p, s) = (m.position(), m.size());
            c.x >= p.x as f64 && c.x < p.x as f64 + s.width as f64 && c.y >= p.y as f64 && c.y < p.y as f64 + s.height as f64
        })
    });
    let Some(monitor) = found.cloned().or_else(|| w.primary_monitor().ok().flatten()) else { return };
    let (p, s, scale) = (monitor.position(), monitor.size(), monitor.scale_factor());
    let x = p.x as f64 + (s.width as f64 - WIDTH * scale) / 2.0;
    let y = p.y as f64 + s.height as f64 * 0.22;
    let _ = w.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
}

fn show(app: &AppHandle) {
    let Some(w) = window(app) else { return };
    let state = app.state::<QuickEntry>();
    if !w.is_visible().unwrap_or(false) {
        *state.previous.lock().unwrap() = hotkey::frontmost_other_app();
        let hidden = app.state::<Shared>().platform.app_hidden();
        *state.hidden_at_open.lock().unwrap() = hidden;
        if hidden {
            // Showing the panel activates the app, which unhides every window: the main one goes first.
            if let Some(main) = crate::main_window(app) {
                let _ = main.hide();
            }
        }
        place(app, &w);
    }
    let _ = w.show();
    let _ = w.set_focus();
    push(app);
    eprintln!("[earendel-shell] quick entry: panel opened");
}

/// Esc, the key again, or a send that went: the panel goes and the app the person was in is active again.
pub fn close(app: &AppHandle) {
    let state = app.state::<QuickEntry>();
    state.panel.lock().unwrap().close();
    hide(app, false);
}

/// The panel goes; `sent` when a send opened its conversation.
fn hide(app: &AppHandle, sent: bool) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.hide();
    }
    let hidden = std::mem::take(&mut *app.state::<QuickEntry>().hidden_at_open.lock().unwrap());
    if let Some(main) = crate::main_window(app) {
        match core::main_window_after(hidden, sent) {
            core::MainWindow::Untouched => {}
            core::MainWindow::Show => {
                let _ = main.show();
            }
            core::MainWindow::HideAgain => {
                if let Ok(window) = main.ns_window() {
                    app.state::<Shared>().platform.hide_app_keeping(window);
                }
            }
        }
    }
    if let Some(pid) = app.state::<QuickEntry>().previous.lock().unwrap().take() {
        hotkey::activate(pid);
    }
    push(app);
}

/// The panel's state to its page.
fn push(app: &AppHandle) {
    let view = view_of(app);
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent('quick-entry:view', {{ detail: {} }}))", serde_json::to_string(&view).unwrap()));
    }
}

fn view_of(app: &AppHandle) -> PanelView {
    let english = app.state::<Shared>().notices.english();
    app.state::<QuickEntry>().panel.lock().unwrap().view(english)
}

#[tauri::command]
pub fn quick_entry_view(app: AppHandle) -> PanelView {
    view_of(&app)
}

/// What is in the field, kept for a reopening.
#[tauri::command]
pub fn quick_entry_typed(state: State<'_, QuickEntry>, text: String) {
    state.panel.lock().unwrap().typed(&text);
}

#[tauri::command]
pub fn quick_entry_close(app: AppHandle) {
    close(&app);
}

/// Return in the panel: false when there was nothing to send or a send is pending.
#[tauri::command]
pub fn quick_entry_send(app: AppHandle, text: String, selected: usize) -> bool {
    let Some(out) = app.state::<QuickEntry>().panel.lock().unwrap().submit(&text, selected) else { return false };
    push(&app);
    let handle = app.clone();
    std::thread::spawn(move || deliver(&handle, out));
    true
}

/// The panel's microphone (core `Dictation`; the Swift app's `QuickEntryDictation`): the recording as
/// WebKit made it (the raw body) and its type (`X-Media-Type`), transcribed by the host's voice
/// (`POST /voice/transcribe`, as the chat's composer does). Ok("") when nothing was heard; Err is the
/// reason in the app's language.
#[tauri::command]
pub async fn quick_entry_transcribe(app: AppHandle, request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let shell = app.state::<Shared>().inner().clone();
    let english = shell.notices.english();
    let tauri::ipc::InvokeBody::Raw(audio) = request.body() else { return Err(core::transcript(400, &serde_json::Value::Null, english).unwrap_err()) };
    let audio = audio.clone();
    let media = core::recording_type(request.headers().get("x-media-type").and_then(|v| v.to_str().ok()));
    eprintln!("[earendel-shell] quick entry: transcribing {} bytes of {media}", audio.len());
    tauri::async_runtime::spawn_blocking(move || transcribe(&shell, &audio, &media, english)).await.map_err(|e| e.to_string())?
}

fn transcribe(shell: &Shared, audio: &[u8], media: &str, english: bool) -> Result<String, String> {
    let token = earendel_shell_core::token::read(&shell.support).ok_or_else(|| core::dictation_unanswered(english))?;
    let result = core::transcribe(shell.endpoint, &token, audio, media, english);
    match &result {
        Ok(text) => eprintln!("[earendel-shell] quick entry: transcribed {} characters", text.chars().count()),
        Err(why) => eprintln!("[earendel-shell] quick entry: not transcribed ({why})"),
    }
    result
}

/// The send, then the panel's answer: sent closes it and opens the conversation in the chat; a failure
/// shows the panel again with the text and the reason (also when it was closed meanwhile).
fn deliver(app: &AppHandle, out: Outgoing) {
    let shell = app.state::<Shared>().inner().clone();
    let english = shell.notices.english();
    let result = post(&shell, &out);
    match &result {
        Ok(id) => eprintln!("[earendel-shell] quick entry: sent to {id}"),
        Err(why) => eprintln!("[earendel-shell] quick entry: not sent ({why:?})"),
    }
    let current = app.state::<QuickEntry>().panel.lock().unwrap().finished(out.attempt, result.as_ref().map(|_| ()).map_err(|f| core::failure_text(f, english)));
    if !current {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || match result {
        Ok(id) => {
            hide(&handle, true);
            crate::page_command(&handle, "open-conversation", Some(&id));
        }
        Err(_) => show(&handle),
    });
}

fn refused(reply: &http::Reply) -> SendFailure {
    let words = reply.json().and_then(|v| v["error"]["message"].as_str().or(v["reason"].as_str()).map(str::to_string));
    SendFailure::Refused(words.unwrap_or_else(|| format!("HTTP {}", reply.status)))
}

/// A new conversation when none was chosen (the host's defaults: Arc picks the model), then the message.
fn post(shell: &Shared, out: &Outgoing) -> Result<String, SendFailure> {
    if !shell.services.answering() {
        return Err(SendFailure::ServicesDown);
    }
    let token = earendel_shell_core::token::read(&shell.support).ok_or(SendFailure::NotReady)?;
    let id = match &out.target {
        Some(id) => id.clone(),
        None => {
            let path = format!("{CHAT}/conversations");
            let reply = http::send(shell.endpoint, &Request::post(&path, Some(&token), b"{}")).map_err(|_| SendFailure::NoAnswer)?;
            if !(200..300).contains(&reply.status) {
                return Err(refused(&reply));
            }
            reply.json().and_then(|v| v["id"].as_str().map(str::to_string)).ok_or(SendFailure::NoAnswer)?
        }
    };
    let body = serde_json::json!({ "client_message_id": new_id(), "text": out.text, "attachments": [], "references": [] }).to_string();
    let path = format!("{CHAT}/conversations/{id}/messages");
    let reply = http::send(shell.endpoint, &Request::post(&path, Some(&token), body.as_bytes())).map_err(|_| SendFailure::NoAnswer)?;
    if (200..300).contains(&reply.status) {
        Ok(id)
    } else {
        Err(refused(&reply))
    }
}

/// 32 hex digits from the system's random source (the host takes 1–64 of A-Z a-z 0-9 _ -).
fn new_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).is_err() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        bytes = nanos.to_le_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
