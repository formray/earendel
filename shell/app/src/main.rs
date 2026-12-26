//! Earendel's Tauri 2 shell (0.5.0). It runs setup (which starts the engine and the host), waits on
//! the host's `/system`, loads the web chat with the session token, and does what only a desktop app
//! can: window, menus, file dialogs, drag-and-drop, Finder, links, notifications, a clean quit.
//! It holds no product state: the host is the single source of truth.

mod backup;
mod bridge;
mod browser;
mod menu;
mod notices;
mod permissions;
mod prefs;
mod host;
mod clients;
mod migrate;
mod services;
mod platform;
mod quick_entry;
mod shell;
mod webui;

use platform::Platform;
use serde::{Deserialize, Serialize};
use earendel_shell_core::ui;
use shell::{Shared, Shell};
use std::path::PathBuf;
use std::sync::OnceLock;
use tauri::ipc::CapabilityBuilder;
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent};
use tauri::window::Color;
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// The window's colour before a page paints, as the start-up page's own (ui/style.css `--bg`).
const DARK: Color = Color(0x0d, 0x10, 0x16, 0xff);
const LIGHT: Color = Color(0xf6, 0xf7, 0xf9, 0xff);
/// Height of the integrated title bar the pages leave free (and drag by): the traffic lights sit in it.
pub const TITLE_BAR: f64 = 52.0;

static APP: OnceLock<AppHandle> = OnceLock::new();
/// The setup window and the size it hands over to (core `window::Stage`).
static STAGE: OnceLock<(earendel_shell_core::window::Stage, (f64, f64))> = OnceLock::new();

/// The window is still the fixed setup window: no zoom, and its frame is not saved.
pub(crate) fn in_setup_window() -> bool {
    STAGE.get().is_some_and(|(stage, _)| stage.is_setup())
}

fn window_work_area(w: &tauri::Window) -> Option<earendel_shell_core::window::Rect> {
    let m = w.current_monitor().ok().flatten()?;
    let (a, s) = (m.work_area(), m.scale_factor());
    let (p, size) = (a.position.to_logical::<f64>(s), a.size.to_logical::<f64>(s));
    Some(earendel_shell_core::window::Rect::new(p.x, p.y, size.width, size.height))
}

/// Fit while still hidden. A move onto a different display may need a new size, but repeated
/// moves within it (including the move we cause) must leave the window alone.
fn fit_setup(w: &tauri::Window, opening: bool) {
    use earendel_shell_core::window::{setup_frame, Rect};
    static LAST_AREA: std::sync::Mutex<Option<Rect>> = std::sync::Mutex::new(None);
    let Some(area) = window_work_area(w) else { return };
    let current = if opening {
        None
    } else {
        if *LAST_AREA.lock().unwrap() == Some(area) {
            return;
        }
        let (Ok(scale), Ok(pos), Ok(size)) = (w.scale_factor(), w.outer_position(), w.inner_size()) else { return };
        let (p, size) = (pos.to_logical::<f64>(scale), size.to_logical::<f64>(scale));
        Some(Rect::new(p.x, p.y, size.width, size.height))
    };
    *LAST_AREA.lock().unwrap() = Some(area);
    let Some(f) = setup_frame(area, current) else { return };
    let _ = w.set_size(tauri::LogicalSize::new(f.width, f.height));
    let _ = w.set_position(tauri::LogicalPosition::new(f.x, f.y));
}

/// Install the chat minimum at handover. During a drag, only change it when crossing
/// to or from a work area too small for 800 × 560. Record it before any resize callback.
fn set_work_minimum(w: &tauri::Window, visible: Option<earendel_shell_core::window::Rect>, opening: bool) -> bool {
    use earendel_shell_core::window::{work_minimum, MIN_SIZE};
    static LAST: std::sync::Mutex<(f64, f64)> = std::sync::Mutex::new(MIN_SIZE);
    let minimum = work_minimum(visible);
    let previous = std::mem::replace(&mut *LAST.lock().unwrap(), minimum);
    if !opening && previous == minimum {
        return false;
    }
    let _ = w.set_min_size(Some(tauri::LogicalSize::new(minimum.0, minimum.1)));
    true
}

/// The chat's page has loaded: the setup window becomes the work window, once (founder, 2026-12-07): the
/// last saved size (else 1280 × 820), centred, resizable again down to 800 × 560 where space permits.
fn hand_over(app: &AppHandle) {
    use earendel_shell_core::window::{handover_frame, work_size_on};
    let Some((stage, saved)) = STAGE.get() else { return };
    if !stage.hand_over() {
        return;
    }
    let Some(w) = main_window(app) else { return };
    // The screen the setup window is on now (it may have been moved), not the one the size was saved on.
    let visible = window_work_area(&w);
    let _ = w.set_resizable(true);
    let _ = w.set_maximizable(true);
    set_work_minimum(&w, visible, true);
    match visible.map(|v| handover_frame(*saved, v)) {
        Some(f) => {
            let _ = w.set_size(tauri::LogicalSize::new(f.width, f.height));
            let _ = w.set_position(tauri::LogicalPosition::new(f.x, f.y));
            eprintln!("[earendel-shell] window: the setup window hands over at {} x {}, centred at {}, {}", f.width, f.height, f.x, f.y);
            // The frame set, not read back: the window still answers the setup size until the main thread resizes it.
            write_frame(app, Frame { x: f.x, y: f.y, width: f.width, height: f.height });
        }
        None => {
            let (width, height) = work_size_on(*saved, None);
            let _ = w.set_size(tauri::LogicalSize::new(width, height));
            let _ = w.center();
            eprintln!("[earendel-shell] window: the setup window hands over at {width} x {height}, centred (no screen known)");
        }
    }
}

/// What the host's page may call (shell/bridge.d.ts), plus dragging the window by its title bar
/// (`data-tauri-drag-region`).
const BRIDGE_PERMISSIONS: &[&str] = &[
    "core:event:default",
    "core:window:allow-start-dragging",
    "allow-session-token",
    "allow-shell-info",
    "allow-pick-files",
    "allow-reveal-in-finder",
    "allow-open-external",
    "allow-notify",
    "allow-save-file",
    "allow-save-attachment",
    "allow-open-path",
    "allow-quick-look",
    "allow-keep-awake",
    "allow-fonts",
    "allow-shortcuts",
    "allow-set-shortcuts",
    "allow-zoom",
    "allow-set-zoom",
    "allow-relaunch",
    "allow-free-memory",
    "allow-retry-setup",
    "allow-enter-now",
    "allow-notification-permission",
    "allow-open-notification-settings",
    "allow-app-permissions",
    "allow-ask-app-permissions",
    "allow-set-notification-prefs",
    "allow-test-notification",
    "allow-services",
    "allow-service-pressed",
    "allow-quit-answer",
    "allow-title-double-click",
    "allow-recording-shortcut",
    "allow-confirm-change",
    "allow-manage-client",
    "allow-scan-mac",
    "allow-open-verification-report",
    "allow-export-verification",
    "allow-export-diagnostics",
    "allow-backup",
    "allow-restore-backup",
    "allow-latest-backup",
    "allow-set-quick-entry",
    "allow-browser-open",
    "allow-browser-open-html",
    "allow-browser-back",
    "allow-browser-forward",
    "allow-browser-reload",
    "allow-browser-close",
    "allow-browser-set-bounds",
    "allow-browser-import-cookies",
];

/// Every way out (menu, red button, Dock, logout, the page) comes here: the quit sequence runs on a
/// thread of its own, then the app ends. `asked_by` goes to the log: which way it was.
pub fn request_quit(app: &AppHandle, asked_by: &str) {
    eprintln!("[earendel-shell] quit: asked by {asked_by}");
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shared>().inner().clone();
        if shell.quit(&app, false) {
            shell.platform.allow_quit();
            app.exit(0);
        }
    });
}

/// The quit sequence, then the app starts again (Settings › Restart now, a language change).
pub fn request_relaunch(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shared>().inner().clone();
        if shell.quit(&app, true) {
            shell.platform.allow_quit();
            app.restart();
        }
    });
}

/// Menus with the stored shortcuts (also after Settings › Shortcuts changed them), without keys while
/// a shortcut is being recorded.
/// Puts the current check marks on the menus, from any thread.
pub fn show_marks(shell: &Shared) {
    let Some(app) = APP.get() else { return };
    let marks = shell.marks.lock().unwrap().clone();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || menu::show_marks(&handle, &marks));
}

pub fn install_menu(app: &AppHandle, stored: &std::collections::BTreeMap<String, String>) {
    let keys = earendel_shell_core::shortcuts::menu_keys(stored, &app.state::<Shared>().recorders.lock().unwrap());
    let marks = app.state::<Shared>().marks.lock().unwrap().clone();
    match menu::build(app, &keys, app.state::<Shared>().notices.english(), &marks) {
        Ok(m) => {
            if app.set_menu(m).is_ok() {
                menu::register_system_menus(app);
                finish_menu(app, &keys);
            }
        }
        Err(e) => eprintln!("[earendel-shell] menu not rebuilt: {e}"),
    }
}

/// What muda cannot say, on the installed menu bar (main thread): the keys that keep their character on
/// every layout, and the ⌥ alternates (Quit and Keep Windows) while their item keeps its default key.
fn finish_menu(app: &AppHandle, keys: &std::collections::BTreeMap<String, String>) {
    use earendel_shell_core::{menus, shortcuts};
    let english = app.state::<Shared>().notices.english();
    let literal: Vec<(String, shortcuts::Literal)> = shortcuts::literal_ids(keys).into_iter().map(|(id, l)| (menus::label(id, english).to_string(), l)).collect();
    let alternates: Vec<(String, &'static str)> = menus::ALTERNATES
        .iter()
        .filter(|a| shortcuts::current(keys, a.of) == shortcuts::DEFAULTS.iter().find(|(i, _)| *i == a.of).map(|(_, d)| d.to_string()))
        .map(|a| (menus::label(a.id, english).to_string(), a.key))
        .collect();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let platform = &handle.state::<Shared>().platform;
        platform.literal_menu_keys(&literal);
        platform.alternate_menu_items(&alternates);
    });
}

pub fn download_to(destination: &mut PathBuf) -> bool {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    // A user-initiated download still goes to the person's Downloads.
    let account = if PREVIEW_MODELS.is_some() { earendel_shell_core::preview::account(&home) } else { &home };
    match ui::download_path(account, destination) {
        Ok(target) => {
            *destination = target;
            true
        }
        Err(e) => {
            eprintln!("[earendel-shell] cannot prepare Downloads: {e}");
            false
        }
    }
}

/// Sets the interface scale (one of core `zoom::STEPS`) in the host's `/preferences`, the one scale the
/// page draws, and tells the page. The webview's own zoom stays at 1. Blocking: off the main thread.
pub fn apply_zoom(app: &AppHandle, percent: u32) -> Result<u32, String> {
    let shell = app.state::<Shared>().inner().clone();
    let percent = prefs::set_scale(&shell, percent)?;
    dispatch(app, "earendel:zoom", serde_json::json!({ "percent": percent }));
    Ok(percent)
}

fn on_system_quit() {
    if let Some(app) = APP.get() {
        request_quit(app, "macOS (Dock, logout or a quit event)");
    }
}

/// Defines `window.earendelShell` (shell/bridge.d.ts) before the page's own scripts, only on the
/// shell's own pages and the host's origin: any other page that ends up in the web view gets nothing.
fn init_script(shell: &Shell) -> String {
    let origins = serde_json::to_string(&shell.origins()).unwrap();
    format!(
        r#"(function(){{
  var allowed = {origins};
  if (allowed.indexOf(window.location.origin) < 0 || window.earendelShell) return;
  function call(cmd, args) {{ return window.__TAURI_INTERNALS__.invoke(cmd, args || {{}}); }}
  // N1.28: a double-click on the title bar (a drag region, by Tauri's own rule in drag.js) does what
  // System Settings says, before Tauri's document listener would maximize.
  var clickable = {{ A: 1, BUTTON: 1, INPUT: 1, SELECT: 1, TEXTAREA: 1, LABEL: 1, SUMMARY: 1 }};
  var roles = {{ button: 1, link: 1, menuitem: 1, tab: 1, checkbox: 1, radio: 1, "switch": 1, option: 1 }};
  function dragRegion(path) {{
    for (var i = 0; i < path.length; i++) {{
      var el = path[i];
      if (!(el instanceof HTMLElement)) continue;
      var attr = el.getAttribute("data-tauri-drag-region");
      var isClickable = clickable[el.tagName] || (el.hasAttribute("contenteditable") && el.getAttribute("contenteditable") !== "false") || (el.hasAttribute("tabindex") && el.getAttribute("tabindex") !== "-1") || roles[el.getAttribute("role")];
      if (isClickable && attr === null) return false;
      if (attr === null) continue;
      if (attr === "false") return false;
      if (attr === "deep") return true;
      if (attr === "" || attr === "true") return el === path[0];
    }}
    return false;
  }}
  window.addEventListener("mouseup", function (e) {{
    if (e.button !== 0 || e.detail !== 2 || !dragRegion(e.composedPath())) return;
    e.stopImmediatePropagation();
    call("title_double_click");
  }}, true);
  // Setup lines (shell.rs `say`) wait here until the page's `earendel.setup` exists, in order.
  var setupQueue = [], setupTimer = 0;
  function flushSetup() {{
    var e = window.earendel;
    if (!e || typeof e.setup !== "function") return false;
    while (setupQueue.length) {{ try {{ e.setup(setupQueue.shift()); }} catch (_) {{}} }}
    return true;
  }}
  Object.defineProperty(window, "__earendelShellSetup", {{ value: function (line) {{
    setupQueue.push(line);
    if (!flushSetup() && !setupTimer) setupTimer = setInterval(function () {{ if (flushSetup()) {{ clearInterval(setupTimer); setupTimer = 0; }} }}, 50);
  }} }});
  Object.defineProperty(window, "earendelShell", {{ value: Object.freeze({{
    version: {version:?},
    platform: {platform:?},
    token: function () {{ return call("session_token"); }},
    info: function () {{ return call("shell_info"); }},
    pickFiles: function (o) {{ return call("pick_files", {{ options: o || {{}} }}); }},
    revealInFinder: function (path) {{ return call("reveal_in_finder", {{ path: path }}); }},
    openExternal: function (url) {{ return call("open_external", {{ url: url }}); }},
    notify: function (n) {{ return call("notify", {{ title: n.title, body: n.body || "", conversation: n.conversation || null }}); }},
    notificationPermission: function () {{ return call("notification_permission"); }},
    openNotificationSettings: function () {{ return call("open_notification_settings"); }},
    appPermissions: function () {{ return call("app_permissions"); }},
    askAppPermissions: function () {{ return call("ask_app_permissions"); }},
    setNotificationPrefs: function (p) {{ return call("set_notification_prefs", {{ prefs: p }}); }},
    testNotification: function () {{ return call("test_notification"); }},
    services: function () {{ return call("services"); }},
    servicePressed: function () {{ return call("service_pressed"); }},
    saveFile: function (o) {{ return call("save_file", {{ options: o }}); }},
    saveAttachment: function (id) {{ return call("save_attachment", {{ id: id }}); }},
    openPath: function (path) {{ return call("open_path", {{ path: path }}); }},
    quickLook: function (path) {{ return call("quick_look", {{ path: path }}); }},
    keepAwake: function (on) {{ return call("keep_awake", {{ on: !!on }}); }},
    fonts: function (o) {{ return call("fonts", {{ options: o || {{}} }}); }},
    shortcuts: function () {{ return call("shortcuts"); }},
    setShortcuts: function (map) {{ return call("set_shortcuts", {{ map: map }}); }},
    recordingShortcut: function (on) {{ return call("recording_shortcut", {{ on: !!on }}); }},
    confirmChange: function (changeId) {{ return call("confirm_change", {{ changeId: String(changeId) }}); }},
    openVerificationReport: function (runId) {{ return call("open_verification_report", {{ runId: String(runId) }}); }},
    exportVerification: function (runId) {{ return call("export_verification", {{ runId: String(runId) }}); }},
    exportDiagnostics: function () {{ return call("export_diagnostics", {{}}); }},
    backup: function () {{ return call("backup", {{}}); }},
    restoreBackup: function () {{ return call("restore_backup", {{}}); }},
    latestBackup: function () {{ return call("latest_backup", {{}}); }},
    manageClient: function (action, clientId, name) {{ return call("manage_client", {{ action: String(action), clientId: String(clientId), name: String(name ?? "") }}); }},
    scanMac: function () {{ return call("scan_mac"); }},
    zoom: function () {{ return call("zoom"); }},
    setZoom: function (percent) {{ return call("set_zoom", {{ percent: percent }}); }},
    setQuickEntry: function (q) {{ return call("set_quick_entry", {{ q: q }}); }},
    relaunch: function () {{ return call("relaunch"); }},
    freeMemory: function () {{ return call("free_memory"); }},
    retrySetup: function () {{ return call("retry_setup"); }},
    enterNow: function () {{ return call("enter_now"); }},
    browser: Object.freeze({{
      open: function (url, o) {{ return call("browser_open", {{ url: String(url), options: {{ console: !!(o && o.console) }} }}); }},
      openHtml: function (html, name) {{ return call("browser_open_html", {{ html: String(html), name: String(name ?? "") }}); }},
      back: function () {{ return call("browser_back"); }},
      forward: function () {{ return call("browser_forward"); }},
      reload: function () {{ return call("browser_reload"); }},
      close: function () {{ return call("browser_close"); }},
      setBounds: function (rect) {{ return call("browser_set_bounds", {{ rect: rect || null }}); }},
      importCookies: function (from, domain) {{ return call("browser_import_cookies", {{ browser: String(from), domain: domain ?? null }}); }}
    }})
  }}) }});
}})();"#,
        version = env!("CARGO_PKG_VERSION"),
        platform = shell.platform.name(),
    )
}

/// The chat's page, found by its label. Never `get_webview_window("main")`: Tauri (2.11.5) answers None once the
/// window also holds the Browser panel's view (`is_webview_window` wants every webview of a window to carry its
/// label), and the chat then heard nothing from the shell while a page was open (rc.4: «Open the delivered page»
/// left the Browser empty, menu commands and the quit question went nowhere).
pub(crate) fn main_page<R: tauri::Runtime>(app: &impl Manager<R>) -> Option<tauri::Webview<R>> {
    app.get_webview("main")
}

/// The chat's window (show, focus, a sheet's parent), by the same rule as [`main_page`].
pub(crate) fn main_window<R: tauri::Runtime>(app: &impl Manager<R>) -> Option<tauri::Window<R>> {
    app.get_window("main")
}

/// Backspace outside a text field stays on the page (platform `no_backspace_back`). WebKit would go back
/// in the window's history, and the main window's starts on the setup page: the chat was gone until the
/// app quit, Reload and New session reloading setup (rc.12 walk, 2026-12-08). Only the windows that show
/// the host's pages; the Browser panel keeps its Back.
pub(crate) fn no_backspace_back<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) {
    let label = window.label().to_string();
    let named = label.clone();
    let done = window.with_webview(move |view| {
        if !platform::Current.no_backspace_back(view.inner()) {
            eprintln!("[earendel-shell] {named}: this WebKit has no switch for Backspace going back");
        }
    });
    if let Err(e) = done {
        eprintln!("[earendel-shell] {label}: Backspace going back not turned off: {e}");
    }
}

pub(crate) fn dispatch(app: &AppHandle, event: &str, detail: serde_json::Value) {
    if let Some(w) = main_page(app) {
        let _ = w.eval(format!("window.dispatchEvent(new CustomEvent({}, {{ detail: {} }}))", serde_json::to_string(event).unwrap(), detail));
    }
}

/// A menu command for the page: `window.earendel.command(id, arg)` when the page defines it, else the
/// `earendel:menu` event (shell/bridge.d.ts).
pub(crate) fn page_command(app: &AppHandle, id: &str, arg: Option<&str>) {
    // The setup page is the chat's build before the host runs: a command would start the app's page
    // with no host behind it. Setup's own controls are on the page.
    if app.state::<Shared>().on_setup_page() {
        return;
    }
    if let Some(w) = main_page(app) {
        let id = serde_json::to_string(id).unwrap();
        let arg = serde_json::to_string(&arg).unwrap();
        let _ = w.eval(format!(
            "(window.earendel && typeof window.earendel.command === 'function') ? window.earendel.command({id}, {arg} ?? undefined) : window.dispatchEvent(new CustomEvent('earendel:menu', {{ detail: {{ id: {id}, arg: {arg} ?? undefined }} }}))"
        ));
    }
}

/// A notification was clicked (or its «Open»): the window in front, then its conversation.
fn open_from_notice(app: &AppHandle, chat: Option<String>) {
    if let Some(w) = main_window(app) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    if let Some(chat) = chat.filter(|c| earendel_shell_core::notices::valid_chat_id(c)) {
        page_command(app, "open-conversation", Some(&chat));
    }
}

fn handle_menu(app: &AppHandle, id: &str) {
    use menu::Action;
    let shell = app.state::<Shared>().inner().clone();
    let window = main_page(app);
    // A check item flips its own mark when chosen: it shows the stored state until the page stores the new one.
    if earendel_shell_core::menus::CHECKABLE.contains(&id) {
        show_marks(&shell);
    }
    let Some(action) = menu::action(id) else { return };
    match action {
        Action::Quit => request_quit(app, "the menu (Quit or ⌘Q)"),
        Action::Page(command, arg) => page_command(app, command, arg.as_deref()),
        Action::Responder(selector) => shell.platform.send_action(selector),
        // Ask the composer to open its own file input. Only WebKit's selection grants it the bytes.
        Action::AttachFiles => dispatch(app, "earendel:pick-files", serde_json::Value::Null),
        Action::Zoom(direction) => {
            let app = app.clone();
            std::thread::spawn(move || {
                let now = prefs::scale(app.state::<Shared>().inner());
                if let Err(e) = apply_zoom(&app, earendel_shell_core::zoom::step(now, direction)) {
                    eprintln!("[earendel-shell] zoom: {e}");
                }
            });
        }
        Action::Reload => {
            if let Some(w) = window {
                let _ = w.eval("window.location.reload()");
            }
        }
        Action::OpenWebUI => webui::open(app),
        Action::ShowLogs => {
            let log = shell.support.join("task-loop.log");
            let _ = shell.platform.reveal(if log.exists() { &log } else { &shell.support });
        }
    }
}

/// The window's frame, kept between runs (the shell's only file: `<support>/shell/window.json`).
#[derive(Serialize, Deserialize, Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn frame_file(shell: &Shell) -> PathBuf {
    shell.support.join("shell/window.json")
}

fn saved_frame(shell: &Shell) -> Option<Frame> {
    let f: Frame = serde_json::from_slice(&std::fs::read(frame_file(shell)).ok()?).ok()?;
    earendel_shell_core::window::valid_work_size((f.width, f.height)).then_some(f)
}

/// N1.29: the saved frame brought inside the screen it is mostly on (core `window::fit`, Swift's
/// `fitWindowFrame`): a frame saved on a screen that is gone, or larger than this one, comes back in.
fn fitted(app: &tauri::App, f: Frame) -> Frame {
    use earendel_shell_core::window::{fit, screen_for, Rect};
    let primary = app.primary_monitor().ok().flatten().map(|m| m.name().cloned());
    let mut monitors = app.available_monitors().unwrap_or_default();
    // The main screen first: a frame on no screen comes back there.
    monitors.sort_by_key(|m| Some(m.name().cloned()) != primary);
    let screens: Vec<Rect> = monitors
        .iter()
        .map(|m| {
            let (a, s) = (m.work_area(), m.scale_factor());
            Rect::new(a.position.x as f64 / s, a.position.y as f64 / s, a.size.width as f64 / s, a.size.height as f64 / s)
        })
        .collect();
    let frame = Rect::new(f.x, f.y, f.width, f.height);
    let r = fit(frame, screen_for(&frame, &screens), earendel_shell_core::window::MIN_SIZE);
    if r != frame {
        eprintln!("[earendel-shell] window: the saved frame {frame:?} fitted to {r:?}");
    }
    Frame { x: r.x, y: r.y, width: r.width, height: r.height }
}

/// A temporarily smaller minimum must not follow the chat back onto a normal display.
/// Keep the dragged position where possible and size from the last usable preference.
fn fit_compact_chat(w: &tauri::Window) -> bool {
    use earendel_shell_core::window::{fit, work_minimum, work_size, Rect, MIN_SIZE};
    let Some(area) = window_work_area(w) else { return false };
    if !set_work_minimum(w, Some(area), false) {
        return work_minimum(Some(area)) != MIN_SIZE;
    }
    let saved = saved_frame(w.state::<Shared>().inner());
    let (width, height) = work_size(saved.map(|f| (f.width, f.height)));
    let (Ok(scale), Ok(pos)) = (w.scale_factor(), w.outer_position()) else { return true };
    let p = pos.to_logical::<f64>(scale);
    let f = fit(Rect::new(p.x, p.y, width, height), Some(area), MIN_SIZE);
    let _ = w.set_size(tauri::LogicalSize::new(f.width, f.height));
    let _ = w.set_position(tauri::LogicalPosition::new(f.x, f.y));
    true
}

fn save_frame(app: &AppHandle) {
    let Some(w) = main_window(app) else { return };
    if in_setup_window() {
        return;
    }
    if w.is_fullscreen().unwrap_or(false) || w.is_minimized().unwrap_or(false) || fit_compact_chat(&w) {
        return;
    }
    let scale = w.scale_factor().unwrap_or(1.0);
    let (Ok(pos), Ok(size)) = (w.outer_position(), w.inner_size()) else { return };
    let (pos, size) = (pos.to_logical::<f64>(scale), size.to_logical::<f64>(scale));
    write_frame(app, Frame { x: pos.x, y: pos.y, width: size.width, height: size.height });
}

fn write_frame(app: &AppHandle, frame: Frame) {
    if !earendel_shell_core::window::valid_work_size((frame.width, frame.height)) {
        return;
    }
    let shell = app.state::<Shared>();
    let _ = std::fs::create_dir_all(shell.support.join("shell"));
    let _ = std::fs::write(frame_file(&shell), serde_json::to_vec(&frame).unwrap());
}

// Set in the shell executable by build-app.sh. LaunchServices may discard
// an inherited environment, including HOME, when reopening a bundle.
const PREVIEW_MODELS: Option<&str> = option_env!("EARENDEL_PREVIEW_MODELS_DIR");

// A background verification must not take over another application's input.
// Launch Services -g alone cannot override the webview's explicit set_focus.
static PREVIEW_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() {
    if PREVIEW_MODELS.is_some_and(|p| !p.is_empty()) {
        if std::env::args_os().any(|arg| arg == "--earendel-preview-background") {
            PREVIEW_HIDDEN.store(true, std::sync::atomic::Ordering::Release);
        }
        // Before Tauri or any of our threads start. Give helpers which still
        // use HOME directly (backup, diagnostics) the same isolated profile.
        let home = PathBuf::from(std::env::var_os("HOME").expect("preview needs a home directory"));
        assert!(home.is_absolute() && home.parent().is_some(), "invalid preview home");
        let (private, support) = earendel_shell_core::preview::profile(&home);
        let isolated = std::env::var("EARENDEL_TEST_ISOLATION").as_deref() == Ok("1");
        for (k, v) in std::env::vars_os() {
            if earendel_shell_core::preview::discard_inherited(&k, &v, isolated) {
                std::env::remove_var(k);
            }
        }
        std::env::set_var("HOME", &private);
        std::env::set_var("CFFIXED_USER_HOME", &private);
        std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
        std::env::set_var("EARENDEL_ROOT", &support);
        std::env::set_var("EARENDEL_MODEL_ENGINE", "embedded");
        std::env::set_var("EARENDEL_ENGINE_PORT", earendel_shell_core::preview::ENGINE_PORT.to_string());
        std::env::set_var("EARENDEL_PREVIEW_PROFILE", "080");
        std::env::set_var("EARENDEL_SHELL_SWIFT_DOMAIN", "com.formray.earendel.preview080.swift");
        std::env::set_var("EARENDEL_SHELL_PORT", "47481");
        std::env::set_var("EARENDEL_SHELL_CHAT_PORT", "47482");
        std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    }
    let shell = Shell::from_env();
    shell.platform.type_as_written();
    let script = init_script(&shell);
    let started = shell.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(shell.clone())
        .manage(quick_entry::QuickEntry::default())
        .manage(browser::Browser::default())
        // The bundled web chat, served by the shell before the host runs (core `ui`): the setup page.
        .register_asynchronous_uri_scheme_protocol(ui::SCHEME, |ctx, request, responder| {
            let root = ctx.app_handle().state::<Shared>().setup_ui.clone();
            let path = request.uri().path().to_string();
            std::thread::spawn(move || {
                let found = root.as_deref().and_then(|r| ui::resolve(r, &path)).and_then(|f| std::fs::read(&f).ok().map(|bytes| (f, bytes)));
                let reply = match found {
                    Some((file, bytes)) => tauri::http::Response::builder().status(200).header("Content-Type", ui::content_type(&file)).header("Cache-Control", "no-cache").body(bytes),
                    None => tauri::http::Response::builder().status(404).header("Content-Type", "text/plain").body(b"not found".to_vec()),
                };
                if let Ok(reply) = reply {
                    responder.respond(reply);
                }
            });
        })
        .menu(|app| {
            let stored = earendel_shell_core::shortcuts::load(&app.state::<Shared>().shortcuts_file());
            let marks = app.state::<Shared>().marks.lock().unwrap().clone();
            menu::build(app, &stored, app.state::<Shared>().notices.english(), &marks)
        })
        .on_menu_event(|app, event| handle_menu(app, event.id().as_ref()))
        .invoke_handler(tauri::generate_handler![
            bridge::startup_state,
            bridge::retry_setup,
            bridge::enter_now,
            bridge::open_chat_anyway,
            bridge::quit_app,
            bridge::session_token,
            bridge::shell_info,
            bridge::pick_files,
            bridge::reveal_in_finder,
            bridge::open_external,
            bridge::notify,
            bridge::save_file,
            bridge::save_attachment,
            bridge::open_path,
            bridge::quick_look,
            bridge::keep_awake,
            bridge::fonts,
            bridge::shortcuts,
            bridge::set_shortcuts,
            bridge::zoom,
            bridge::set_zoom,
            bridge::relaunch,
            bridge::free_memory,
            bridge::notification_permission,
            bridge::open_notification_settings,
            bridge::set_notification_prefs,
            bridge::test_notification,
            bridge::services,
            bridge::service_pressed,
            bridge::quit_answer,
            bridge::title_double_click,
            bridge::recording_shortcut,
            bridge::confirm_change,
            bridge::manage_client,
            bridge::scan_mac,
            bridge::open_verification_report,
            bridge::export_verification,
            bridge::export_diagnostics,
            bridge::backup,
            bridge::restore_backup,
            bridge::latest_backup,
            quick_entry::set_quick_entry,
            quick_entry::quick_entry_view,
            quick_entry::quick_entry_typed,
            quick_entry::quick_entry_send,
            quick_entry::quick_entry_close,
            quick_entry::quick_entry_transcribe,
            browser::browser_open,
            browser::browser_open_html,
            browser::browser_back,
            browser::browser_forward,
            browser::browser_reload,
            browser::browser_close,
            browser::browser_set_bounds,
            browser::browser_import_cookies,
            browser::browser_console,
            permissions::app_permissions,
            permissions::ask_app_permissions,
        ])
        .setup(move |app| {
            let shell = app.state::<Shared>().inner().clone();
            quick_entry::install(app.handle());
            // use_app's macOS permissions are asked by the app, whose window the person sees (permissions.rs).
            permissions::watch(app.handle().clone(), shell.platform.support_dir());
            // The builder's menu bar is the app's once the loop runs: register its Window and Help menus then.
            let handle = app.handle().clone();
            let stored = earendel_shell_core::shortcuts::load(&shell.shortcuts_file());
            let _ = app.handle().run_on_main_thread(move || menu::register_system_menus(&handle));
            finish_menu(app.handle(), &stored);
            // A click on a notification brings the window back and opens its conversation (N10.2).
            let handle = app.handle().clone();
            shell.platform.install_notices(
                Box::new(move |chat| {
                    let app = handle.clone();
                    let _ = handle.run_on_main_thread(move || open_from_notice(&app, chat));
                }),
                notices::Notices::open_title(shell.notices.english()),
            );
            // The host's page gets the bridge only, never the start-up controls. Its origins follow
            // the port the host listens on (contract §2), so this capability is made here, not in
            // capabilities/.
            let mut host = CapabilityBuilder::new("host").window("main");
            for origin in shell.origins().iter().filter(|o| *o != "tauri://localhost") {
                host = host.remote(format!("{origin}/*"));
            }
            for permission in BRIDGE_PERMISSIONS {
                host = host.permission(*permission);
            }
            app.add_capability(host)?;
            let origins = shell.origins();
            let nav_origins = origins.clone();
            let saved = saved_frame(&shell);
            let frame = saved.map(|f| fitted(app, f));
            // The setup page opens in a fixed, compact window; the chat's page in the work size.
            use earendel_shell_core::window::{handover_size, work_size, Stage, MIN_SIZE, SETUP_SIZE};
            let setup = shell.setup_ui.is_some();
            let work = work_size(frame.map(|f| (f.width, f.height)));
            let preferred = handover_size(work, saved.map(|f| (f.width, f.height)));
            let _ = STAGE.set((Stage::new(setup), preferred));
            let size = if setup { SETUP_SIZE } else { work };
            // With the bundled chat, the window opens on its setup page; without it, on the shell's own
            // start-up screen.
            let first = match &shell.setup_ui {
                Some(_) => WebviewUrl::CustomProtocol(ui::setup_url().parse().expect("setup url")),
                None => WebviewUrl::App("index.html".into()),
            };
            let mut builder = WebviewWindowBuilder::new(app, "main", first)
                .title("Earendel")
                // Shown once the first page has loaded, on the window's own colour: no white flash.
                .visible(false)
                .background_color(if shell.platform.prefers_dark() { DARK } else { LIGHT })
                .inner_size(size.0, size.1)
                // The setup window moves and minimises; it does not resize, zoom or go full screen.
                .resizable(!setup)
                .maximizable(!setup)
                .minimizable(true)
                // HTML5 drag-and-drop and <input type=file> reach the page as File objects, as in a
                // browser: the chat uploads the bytes (POST /attachments).
                .disable_drag_drop_handler()
                .initialization_script(&script)
                .on_page_load(|webview, payload| {
                    let shell = webview.app_handle().state::<Shared>().inner().clone();
                    match payload.event() {
                        PageLoadEvent::Started => {
                            shell.setup_page_left();
                            // A page that goes away records nothing any more: the menu keys come back.
                            if shell.recorders.lock().unwrap().reset() {
                                bridge::reinstall_menu(webview.app_handle(), "the page left while recording");
                            }
                            quick_entry::page_reset(webview.app_handle());
                        }
                        PageLoadEvent::Finished if payload.url().scheme() == ui::SCHEME => shell.setup_page_loaded(webview.app_handle()),
                        PageLoadEvent::Finished if payload.url().origin().ascii_serialization() == shell.endpoint.origin() => {
                            crate::services::page_loaded(&shell, webview.app_handle())
                        }
                        PageLoadEvent::Finished => {}
                    }
                    if payload.event() == PageLoadEvent::Finished && ![ui::SCHEME, "about"].contains(&payload.url().scheme()) {
                        hand_over(webview.app_handle());
                    }
                    if payload.event() == PageLoadEvent::Finished {
                        if let Some(w) = main_window(webview.app_handle()) {
                            if !PREVIEW_HIDDEN.load(std::sync::atomic::Ordering::Acquire) && !w.is_visible().unwrap_or(true) {
                                let _ = w.show();
                                let _ = w.set_focus();
                            }
                        }
                    }
                })
                .on_navigation(move |url| {
                    let origin = url.origin().ascii_serialization();
                    if url.scheme() == "tauri" || url.scheme() == ui::SCHEME || url.scheme() == "about" || nav_origins.contains(&origin) {
                        return true;
                    }
                    // Anything else is a link out: the default browser, never this window.
                    let _ = platform::Current.open_external(url.as_str());
                    false
                })
                .on_new_window(move |url, _| {
                    if !origins.contains(&url.origin().ascii_serialization()) {
                        let _ = platform::Current.open_external(url.as_str());
                    }
                    NewWindowResponse::Deny
                })
                .on_download(|webview, event| {
                    let (url, success, allow) = match event {
                        DownloadEvent::Requested { url, destination } => {
                            if download_to(destination) {
                                return true;
                            }
                            (url, false, false)
                        }
                        DownloadEvent::Finished { url, success, .. } => (url, success, true),
                        _ => return true,
                    };
                    let detail = serde_json::json!({ "url": url.as_str(), "success": success });
                    let _ = webview.eval(format!("window.dispatchEvent(new CustomEvent('earendel:download', {{ detail: {detail} }}))"));
                    allow
                });
            #[cfg(target_os = "macos")]
            {
                // The title bar is part of the page, as in Claude, ChatGPT or Codex: no title text,
                // the traffic lights inset in a 52-point bar the pages leave free and drag by.
                builder = builder
                    .title_bar_style(tauri::TitleBarStyle::Overlay)
                    .hidden_title(true)
                    .traffic_light_position(tauri::LogicalPosition::new(18.0, 28.0));
            }
            // A small display can have less room than the chat minimum. hand_over installs it later.
            if !setup {
                builder = builder.min_inner_size(MIN_SIZE.0, MIN_SIZE.1);
            }
            if let Some(f) = frame.filter(|_| !setup) {
                builder = builder.position(f.x, f.y);
            } else {
                builder = builder.center();
            }
            no_backspace_back(&builder.build()?);
            if let Some(w) = main_window(app) {
                if setup {
                    fit_setup(&w, true);
                } else {
                    fit_compact_chat(&w);
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the shell could not start")
        .run(move |app, event| match event {
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } if PREVIEW_HIDDEN.swap(false, std::sync::atomic::Ordering::AcqRel) => {
                // A subsequent explicit open (Finder or Dock) reveals the running preview.
                open_from_notice(app, None);
            }
            RunEvent::Ready => {
                let _ = APP.set(app.clone());
                started.platform.install_quit_hook(on_system_quit);
                started.start(app.clone());
            }
            RunEvent::WindowEvent { label, event: WindowEvent::CloseRequested { api, .. }, .. } if label == "main" => {
                api.prevent_close();
                request_quit(app, "the main window's close button");
            }
            RunEvent::WindowEvent { label, event: WindowEvent::CloseRequested { api, .. }, .. } if label == quick_entry::LABEL => {
                api.prevent_close();
                quick_entry::close(app);
            }
            RunEvent::WindowEvent { label, event: WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. }, .. } if label == "main" && in_setup_window() => {
                if let Some(w) = main_window(app) {
                    fit_setup(&w, false);
                }
            }
            RunEvent::WindowEvent { label, event: WindowEvent::Moved(_) | WindowEvent::Resized(_), .. } if label == "main" => save_frame(app),
            RunEvent::ExitRequested { api, code: None, .. } => {
                // The last window going away: quit through the sequence instead.
                api.prevent_exit();
                request_quit(app, "the last window going away");
            }
            _ => {}
        });
}

#[cfg(test)]
mod tests {
    use tauri::{LogicalPosition, LogicalSize, Manager, WebviewUrl};

    /// rc.4: with a page open in the Browser panel, the chat heard nothing from the shell (the address bar stayed
    /// empty, menu commands and the quit question went nowhere). The cause is Tauri's own rule: a window that also
    /// holds the Browser's view is no longer a "webview window", so `get_webview_window("main")` is None.
    #[test]
    fn the_chat_is_found_while_the_browser_view_is_open() {
        let app = tauri::test::mock_app();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", WebviewUrl::default()).build().unwrap();
        let view = tauri::webview::WebviewBuilder::new(crate::browser::LABEL, WebviewUrl::External("about:blank".parse().unwrap()));
        window.as_ref().window().add_child(view, LogicalPosition::new(0.0, 0.0), LogicalSize::new(1.0, 1.0)).unwrap();
        let label = window.label().to_string();
        assert!(app.get_webview_window(&label).is_none(), "Tauri 2.11.5's rule, the cause");
        assert_eq!(super::main_page(&app).map(|p| p.label().to_string()).as_deref(), Some("main"));
        assert_eq!(super::main_window(&app).map(|w| w.label().to_string()).as_deref(), Some("main"));
    }

    /// Every part of the shell reaches the chat through `main_page` / `main_window`, never Tauri's webview-window
    /// lookup or a command's `WebviewWindow` argument (both fail while the Browser's view is open).
    #[test]
    fn nothing_reaches_the_chat_as_a_webview_window() {
        let lookup = concat!("get_webview_", "window(");
        let argument = concat!(": tauri::", "WebviewWindow,");
        let mut found = Vec::new();
        let mut dirs = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    for (n, line) in text.lines().enumerate() {
                        let code = line.trim_start();
                        if code.starts_with("//") {
                            continue;
                        }
                        if (code.contains(lookup) && code.contains("\"main\"")) || code.contains(argument) {
                            found.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        assert!(found.is_empty(), "the chat looked up as a webview window: {found:#?}");
    }

    /// rc.12 walk: Backspace with no text field focused took the main window back to the setup page
    /// (WebKit's `_backspaceKeyNavigationEnabled`, YES by default on macOS), and nothing brought the chat
    /// back. Both windows that show the host's pages (the main one, and Open WebUI's, which starts on
    /// about:blank) turn it off once built. The switch itself is proved live (a real key event).
    #[test]
    fn the_pages_windows_never_go_back_on_backspace() {
        let main = include_str!("main.rs");
        let setup = &main[main.find("let mut builder = WebviewWindowBuilder::new(app, \"main\"").unwrap()..main.find("#[cfg(test)]").unwrap()];
        assert!(setup.contains("no_backspace_back(&"), "the main window keeps WebKit's Backspace-goes-back");
        let webui = include_str!("webui.rs");
        let build = &webui[webui.find("fn build(").unwrap()..];
        assert!(build.contains("no_backspace_back(&"), "Open WebUI's window keeps WebKit's Backspace-goes-back");
    }

    /// Backspace aside, WebKit's own right-click menu on the chat's background offers «Back» (no
    /// switch turns that item off), and it leads to the same setup page with nothing behind it. The
    /// setup page loading once the chat was opened brings the chat back, as the services' reload does.
    #[test]
    fn the_setup_page_after_the_chat_brings_the_chat_back() {
        let shell = include_str!("shell.rs");
        let loaded = &shell[shell.find("pub fn setup_page_loaded").unwrap()..];
        let loaded = &loaded[..loaded.find("\n    }\n").unwrap()];
        assert!(loaded.contains("chat_opened.load"), "the setup page does not look whether the chat was opened");
        assert!(loaded.contains("services::reload("), "the setup page does not bring the chat back");
    }

    /// rc.5 walk: the introduction's «Yes, have a look» suggested nothing, because `scanMac` was declared in
    /// bridge.d.ts and never defined in `window.earendelShell`; the page then took the shell for one without it.
    /// Every method the contract declares (EarendelShell and ShellBrowser) is defined in the injected script, and
    /// every command that script calls is one the app registers and permits.
    #[test]
    fn every_method_of_the_bridge_contract_is_in_the_page() {
        let contract = include_str!("../../bridge.d.ts");
        let source = include_str!("main.rs");
        let script = &source[source.find("fn init_script").unwrap()..source.find("/// The chat's page, found by its label").unwrap()];
        let mut missing = Vec::new();
        for interface in ["export interface EarendelShell {", "export interface ShellBrowser {"] {
            let block = &contract[contract.find(interface).unwrap()..];
            let block = &block[..block.find("\n}").unwrap()];
            for line in block.lines() {
                let Some(name) = line.strip_prefix("  ").and_then(|l| l.split('(').next()).filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric())) else { continue };
                if !line[2..].starts_with(&format!("{name}(")) {
                    continue;
                }
                if !script.contains(&format!("{name}: function")) {
                    missing.push(name.to_string());
                }
            }
        }
        assert!(missing.is_empty(), "declared in shell/bridge.d.ts, not defined in window.earendelShell: {missing:?}");
        let build = include_str!("../build.rs");
        let local = include_str!("../capabilities/local.json");
        for call in script.split("call(\"").skip(1) {
            let command = call.split('"').next().unwrap();
            let permission = format!("allow-{}", command.replace('_', "-"));
            assert!(build.contains(&format!("\"{command}\"")), "{command} is not among build.rs's commands");
            assert!(source.contains(&format!("\"{permission}\"")), "{permission} is not in BRIDGE_PERMISSIONS");
            assert!(local.contains(&format!("\"{permission}\"")), "{permission} is not in capabilities/local.json");
        }
    }
}
