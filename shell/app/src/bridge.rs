//! The commands a page may call (shell/bridge.d.ts). The host's web chat gets only the bridge
//! (capabilities/host.json); the start-up controls are for the shell's own pages.

use crate::platform::Platform;
use crate::shell::{Shared, Startup};
use earendel_shell_core::{engine, http, shortcuts, token};
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};

#[tauri::command]
pub fn startup_state(shell: State<'_, Shared>) -> Startup {
    shell.snapshot()
}

/// Try again on the setup page or the shell's start-up screen. The host's chat page has the bridge too,
/// but not this: from there it would run setup again under an open chat.
#[tauri::command]
pub fn retry_setup(app: AppHandle, webview: tauri::Webview, shell: State<'_, Shared>) -> Result<(), String> {
    let from_chat = webview.url().map(|u| u.scheme().starts_with("http")).unwrap_or(true);
    if from_chat {
        return Err("retrySetup is for the setup page".into());
    }
    shell.inner().retry(app);
    Ok(())
}

/// «Enter now» on the setup page: the chat opens while setup goes on (setup page only).
#[tauri::command]
pub fn enter_now(app: AppHandle, webview: tauri::Webview, shell: State<'_, Shared>) -> Result<(), String> {
    let from_chat = webview.url().map(|u| u.scheme().starts_with("http")).unwrap_or(true);
    if from_chat {
        return Err("enterNow is for the setup page".into());
    }
    shell.inner().enter_now(app);
    Ok(())
}

#[tauri::command]
pub fn open_chat_anyway(app: AppHandle, shell: State<'_, Shared>) {
    shell.inner().open_chat(&app);
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    crate::request_quit(&app, "the page");
}

/// The session token (chat-protocol.md §2), read from the file each time (rotation).
#[tauri::command]
pub fn session_token(shell: State<'_, Shared>) -> Result<String, String> {
    token::read(&shell.support).ok_or_else(|| "the host has not made the session token yet".into())
}

#[derive(Serialize)]
pub struct ShellInfo {
    pub version: &'static str,
    pub platform: &'static str,
    pub host: String,
    pub chat: Option<String>,
    /// The person's home folder, for showing paths as `~/…` (gap C.3).
    pub home: String,
    /// Read Aloud's voice is in the app (`Resources/voice/voice.json`, the Swift presentation's check).
    pub voice: bool,
}

#[tauri::command]
pub fn shell_info(shell: State<'_, Shared>) -> ShellInfo {
    use crate::platform::Platform;
    let home = std::env::var_os("HOME").map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
    let voice = shell.platform.resources_dir().is_some_and(|r| r.join("voice/voice.json").is_file());
    ShellInfo { version: env!("CARGO_PKG_VERSION"), platform: shell.platform.name(), host: shell.endpoint.origin(), chat: shell.snapshot().chat, home, voice }
}

/// N11.5 (bridge `scanMac`): the apps and tools on this Mac, read when the person said yes in the
/// introduction's Connected apps («Yes, have a look»). Names only; the person's own Applications folder is
/// under HOME, as the Swift app's (which read it through CFFIXED_USER_HOME in a test copy).
#[tauri::command]
pub async fn scan_mac() -> Result<earendel_shell_core::inventory::Inventory, String> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    tauri::async_runtime::spawn_blocking(move || earendel_shell_core::inventory::read(&home)).await.map_err(|e| e.to_string())
}

/// Settings › Memory and backup: the newest copy's file name, null when there is none (the Swift
/// `latestBackup`, shown as «Latest copy: …» on open and after a backup).
#[tauri::command]
pub fn latest_backup() -> Option<String> {
    crate::backup::latest_name()
}

#[derive(Deserialize, Default, Clone)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct PickOptions {
    pub multiple: bool,
    pub directory: bool,
    pub title: Option<String>,
    pub start: Option<String>,
    pub filters: Vec<FileFilter>,
}

/// The native open panel; the chosen paths (empty when cancelled).
#[tauri::command]
pub async fn pick_files(app: AppHandle, options: PickOptions) -> Vec<String> {
    use tauri_plugin_dialog::DialogExt;
    let mut d = app.dialog().file();
    if let Some(w) = crate::main_window(&app) {
        d = d.set_parent(&w);
    }
    if let Some(t) = options.title {
        d = d.set_title(t);
    }
    if let Some(start) = options.start.filter(|s| !s.is_empty()) {
        d = d.set_directory(start);
    }
    for f in &options.filters {
        let ext: Vec<&str> = f.extensions.iter().map(String::as_str).collect();
        d = d.add_filter(&f.name, &ext);
    }
    let picked = match (options.directory, options.multiple) {
        (true, true) => d.blocking_pick_folders().unwrap_or_default(),
        (true, false) => d.blocking_pick_folder().into_iter().collect(),
        (false, true) => d.blocking_pick_files().unwrap_or_default(),
        (false, false) => d.blocking_pick_file().into_iter().collect(),
    };
    picked.into_iter().filter_map(|p| p.into_path().ok()).map(|p| p.display().to_string()).collect()
}

#[tauri::command]
pub fn reveal_in_finder(shell: State<'_, Shared>, path: String) -> Result<(), String> {
    shell.platform.reveal(&PathBuf::from(path))
}

#[tauri::command]
pub fn open_external(shell: State<'_, Shared>, url: String) -> Result<(), String> {
    shell.platform.open_external(&url)
}

/// The page's own system notification; a click opens `conversation` when given (N10.2).
#[tauri::command]
pub async fn notify(shell: State<'_, Shared>, title: String, body: String, conversation: Option<String>) -> Result<(), String> {
    let shell = shell.inner().clone();
    tauri::async_runtime::spawn_blocking(move || crate::notices::post_from_page(&shell, title, body, conversation)).await.map_err(|e| e.to_string())?
}

/// Whether macOS lets Earendel notify (N10.3).
#[tauri::command]
pub async fn notification_permission(shell: State<'_, Shared>) -> Result<&'static str, String> {
    let shell = shell.inner().clone();
    tauri::async_runtime::spawn_blocking(move || crate::notices::permission(&shell)).await.map_err(|e| e.to_string())
}

/// System Settings › Notifications, at Earendel.
#[tauri::command]
pub fn open_notification_settings(shell: State<'_, Shared>) -> Result<(), String> {
    shell.platform.open_notification_settings()
}

/// The person's switches (Settings › Notifications), kept by the shell for the notices it posts.
#[tauri::command]
pub fn set_notification_prefs(shell: State<'_, Shared>, prefs: earendel_shell_core::notices::Prefs) -> Result<(), String> {
    shell.notices.set_prefs(prefs)
}

#[derive(Serialize)]
pub struct TestAnswer {
    result: &'static str,
    /// What the settings page shows, in the app's language (the Swift app's sentence).
    text: String,
    /// macOS's own words, for `failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

/// «Test notification» (N10.3).
#[tauri::command]
pub async fn test_notification(shell: State<'_, Shared>) -> Result<TestAnswer, String> {
    let shell = shell.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let result = crate::notices::test(&shell);
        let reason = match &result {
            earendel_shell_core::notices::TestResult::Failed(why) => Some(why.clone()),
            _ => None,
        };
        TestAnswer { result: result.code(), text: result.text(shell.notices.english()), reason }
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveOptions {
    pub title: Option<String>,
    pub default_name: String,
    #[serde(default)]
    pub filters: Vec<FileFilter>,
    pub text: String,
    /// Where the panel opens: "downloads" (a chat's export, B10), else the Mac's last folder.
    #[serde(default)]
    pub start: Option<String>,
}

fn save_panel(app: &AppHandle, name: &str, title: Option<&str>, start: Option<&str>, filters: &[FileFilter]) -> Option<PathBuf> {
    use tauri_plugin_dialog::DialogExt;
    let mut d = app.dialog().file().set_file_name(name);
    if let Some(w) = crate::main_window(app) {
        d = d.set_parent(&w);
    }
    let test_dir = std::env::var_os("EARENDEL_SHELL_SAVE_DIR").map(PathBuf::from);
    if let Some(dir) = earendel_shell_core::ui::save_panel_folder(start, test_dir, app.path().download_dir().ok()) {
        d = d.set_directory(dir);
    }
    if let Some(t) = title {
        d = d.set_title(t);
    }
    for f in filters {
        let ext: Vec<&str> = f.extensions.iter().map(String::as_str).collect();
        d = d.add_filter(&f.name, &ext);
    }
    d.blocking_save_file()?.into_path().ok()
}

/// The native save panel; writes the text and answers the path, or None when cancelled.
#[tauri::command]
pub async fn save_file(app: AppHandle, options: SaveOptions) -> Result<Option<String>, String> {
    let Some(path) = save_panel(&app, &options.default_name, options.title.as_deref(), options.start.as_deref(), &options.filters) else { return Ok(None) };
    std::fs::write(&path, options.text).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

/// The page can name an attachment, never a source or destination path.
#[tauri::command]
pub async fn save_attachment(app: AppHandle, shell: State<'_, Shared>, id: String) -> Result<Option<&'static str>, String> {
    sheets(&shell, move |shell| {
        let title = if shell.notices.english() { "Save As…" } else { "Salva con nome…" };
        let choose = |name: &str| save_panel(&app, name, Some(title), Some("downloads"), &[]);
        match earendel_shell_core::attachment::save(shell.endpoint, &shell.support, &id, choose) {
            Ok(true) => Ok(Some("saved")),
            Ok(false) => Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(Some("exists")),
            Err(e) => Err(e.to_string()),
        }
    }).await
}

#[tauri::command]
pub fn open_path(shell: State<'_, Shared>, path: String) -> Result<(), String> {
    shell.platform.open_path(&PathBuf::from(path))
}

#[tauri::command]
pub fn quick_look(shell: State<'_, Shared>, path: String) -> Result<(), String> {
    shell.platform.quick_look(&PathBuf::from(path))
}

#[tauri::command]
pub fn keep_awake(shell: State<'_, Shared>, on: bool) -> Result<(), String> {
    shell.platform.keep_awake(on)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct FontOptions {
    pub monospaced: bool,
}

#[tauri::command]
pub fn fonts(shell: State<'_, Shared>, options: FontOptions) -> Vec<String> {
    shell.platform.font_families(options.monospaced)
}

/// The stored shortcut choices (`{id: accelerator}`, "" for none; missing ids keep the default).
#[tauri::command]
pub fn shortcuts(shell: State<'_, Shared>) -> BTreeMap<String, String> {
    shortcuts::load(&shell.shortcuts_file())
}

#[derive(Serialize)]
pub struct Refused {
    pub id: String,
    /// `Conflict::code`: unknown-id, invalid, no-modifier, taken, quick-entry, system, unwritable.
    pub reason: &'static str,
    /// The shortcut that already has the key (reason "taken").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}

/// Stores a whole map and rebuilds the menus with it; a map with an unknown id, an invalid key, a
/// key without ⌘, ⌃ or ⌥, or a key used twice is refused as a whole.
#[tauri::command]
pub fn set_shortcuts(app: AppHandle, shell: State<'_, Shared>, map: BTreeMap<String, String>) -> Result<(), Refused> {
    let stored = shortcuts::save(&shell.shortcuts_file(), &map).map_err(|(id, c)| Refused { id, reason: c.code(), other: c.other().map(str::to_string) })?;
    crate::install_menu(&app, &stored);
    crate::prefs::push(shell.inner(), &stored);
    Ok(())
}

/// N12.31: a change that loosens Arc's limits, held by the host, confirmed by the person in the shell's
/// own sheet. The shell reads the change with its key (the host's words, never the page's) and on
/// Allow confirms it. True: applied; false: declined, or unknown, expired or already used. Rejected
/// when this run did not start the host (no key), for a malformed id, while another sheet is open.
#[tauri::command]
pub async fn confirm_change(app: AppHandle, shell: State<'_, Shared>, change_id: String) -> Result<bool, String> {
    use earendel_shell_core::host::{self, Held};
    use earendel_shell_core::http::{self, Request};
    use std::sync::atomic::Ordering;
    if !host::valid_change_id(&change_id) {
        return Err("not a change id".into());
    }
    let Some(key) = shell.host.key().map(|k| k.header()) else {
        return Err("this window's host was not started by the shell: it has no key".into());
    };
    if shell.host.confirming.swap(true, Ordering::SeqCst) {
        return Err("another confirmation is open".into());
    }
    let owner = shell.inner().clone();
    let shell = owner.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let path = format!("/earendel/chat/v1/settings/pending/{change_id}");
        let mut req = Request::get(&path, None);
        req.headers.push((host::CONFIRM_HEADER, key.clone()));
        let reply = http::send(shell.endpoint, &req).map_err(|e| format!("{e:?}"))?;
        let (title, text) = match host::held(reply.status, reply.json().as_ref()) {
            Held::Ask { title, text } => (title, text),
            Held::Gone => return Ok(false),
            Held::Refused(why) => return Err(why),
        };
        let (allow, cancel) = host::confirm_buttons(shell.notices.english());
        // Cancel is the default button (Return), Allow needs a click: the page chooses when the sheet
        // appears, and a Return already being typed must not loosen anything.
        let yes = crate::clients::sheet(&app, &title, &text, allow, cancel);
        eprintln!("[earendel-shell] confirmChange: the person answered {}", if yes { "Allow" } else { "Cancel" });
        if !yes {
            return Ok(false);
        }
        let confirm = format!("{path}/confirm");
        let mut req = Request::post(&confirm, None, b"");
        req.headers.push((host::CONFIRM_HEADER, key));
        let reply = http::send(shell.endpoint, &req).map_err(|e| format!("{e:?}"))?;
        host::confirmed(reply.status)
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    owner.host.confirming.store(false, Ordering::SeqCst);
    result
}

/// Approve or revoke a connected app (N12.25) from Settings: the shell asks in a sheet with the host's
/// own list and answers the host with its key. Resolves true when done, false when the person said no
/// or the host does not know the client.
#[tauri::command]
pub async fn manage_client(app: AppHandle, shell: State<'_, Shared>, action: String, client_id: String, name: String) -> Result<bool, String> {
    use earendel_shell_core::clients::{self, Action};
    use std::sync::atomic::Ordering;
    let action = Action::parse(&action).ok_or("action is approve or revoke")?;
    if !clients::valid_client_id(&client_id) {
        return Err("not a client id".into());
    }
    if shell.host.key().is_none() {
        return Err("this window's host was not started by the shell: it has no key".into());
    }
    if shell.host.confirming.swap(true, Ordering::SeqCst) {
        return Err("another confirmation is open".into());
    }
    let owner = shell.inner().clone();
    let shell = owner.clone();
    let result = tauri::async_runtime::spawn_blocking(move || crate::clients::manage(&app, &shell, action, &client_id, &name)).await.map_err(|e| e.to_string()).and_then(|r| r);
    owner.host.confirming.store(false, Ordering::SeqCst);
    result
}

fn person_home() -> Result<PathBuf, String> {
    std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| "no home folder".into())
}

/// Verifica Earendel › Show report (V.1): opens the run's `LEGGIMI.txt` with its default app. False
/// when the run has no readable report (yet).
#[tauri::command]
pub fn open_verification_report(shell: State<'_, Shared>, run_id: String) -> Result<bool, String> {
    use earendel_shell_core::verification;
    if !verification::valid_run_id(&run_id) {
        return Err("not a run id".into());
    }
    let report = verification::readable_report(&person_home()?, &run_id);
    if !report.is_file() {
        return Ok(false);
    }
    shell.platform.open_path(&report).map(|()| true)
}

#[derive(Serialize)]
pub struct Exported {
    pub ok: bool,
    pub path: String,
}

/// Verifica Earendel › Export (V.1): a save panel for the run's archive, then `earendel-host
/// verification export` writes it. None when the person cancelled; `ok` false when the host could not
/// (the Swift app then said «Choose a writable folder and try again»).
#[tauri::command]
pub async fn export_verification(app: AppHandle, shell: State<'_, Shared>, run_id: String) -> Result<Option<Exported>, String> {
    use earendel_shell_core::verification;
    if !verification::valid_run_id(&run_id) {
        return Err("not a run id".into());
    }
    let english = shell.notices.english();
    save_and_run(&app, &shell, "verification export", verification::export_name(&run_id), verification::export_message(english), move |dest| verification::export_args(&run_id, dest)).await
}

/// Settings › Memory and backup › Back up now (N12.27): the shell asks, then `earendel-setup backup
/// native`. None when the person said no; otherwise what the page shows.
#[tauri::command]
pub async fn backup(app: AppHandle, shell: State<'_, Shared>) -> Result<Option<crate::backup::Backed>, String> {
    sheets(&shell, move |shell| crate::backup::make(&app, shell)).await
}

/// Settings › Memory and backup › Restore (N12.27): native from the panel to the end. "cancelled",
/// "failed" (the shell said why) or "restored" (the app reopens on the copy).
#[tauri::command]
pub async fn restore_backup(app: AppHandle, shell: State<'_, Shared>) -> Result<&'static str, String> {
    sheets(&shell, move |shell| crate::backup::restore(&app, shell)).await
}

/// `f` off the main thread, with the one-sheet-at-a-time lock (`host.confirming`) held throughout.
async fn sheets<T: Send + 'static>(shell: &State<'_, Shared>, f: impl FnOnce(&Shared) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    use std::sync::atomic::Ordering;
    if shell.host.confirming.swap(true, Ordering::SeqCst) {
        return Err("another question, backup or restore is open".into());
    }
    let owner = shell.inner().clone();
    let inner = owner.clone();
    let result = tauri::async_runtime::spawn_blocking(move || f(&inner)).await.map_err(|e| e.to_string()).and_then(|r| r);
    owner.host.confirming.store(false, Ordering::SeqCst);
    result
}

/// Settings › Diagnostics › Export (N12.28): a save panel, then `earendel-host diagnostics export`
/// writes the last 24 hours of runtime diagnostics. None when the person cancelled.
#[tauri::command]
pub async fn export_diagnostics(app: AppHandle, shell: State<'_, Shared>) -> Result<Option<Exported>, String> {
    use earendel_shell_core::diagnostics;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let english = shell.notices.english();
    save_and_run(&app, &shell, "diagnostics export", diagnostics::export_name(now), diagnostics::export_message(english), diagnostics::export_args).await
}

/// The save panel over the main window (a ZIP named `name`, `message` as its line), then one
/// `earendel-host` command that writes the chosen file; `ok` from its exit code, stderr logged.
async fn save_and_run(
    app: &AppHandle,
    shell: &Shared,
    what: &'static str,
    name: String,
    message: &str,
    args: impl FnOnce(&std::path::Path) -> Vec<String> + Send + 'static,
) -> Result<Option<Exported>, String> {
    use tauri_plugin_dialog::DialogExt;
    let Some((bin, scripts)) = shell.host.tool().map(|(b, s)| (b.to_path_buf(), s.map(PathBuf::from))) else {
        return Err("the host program is not known (development with a stand-in)".into());
    };
    let mut d = app.dialog().file().set_file_name(name).set_title(message).add_filter("ZIP", &["zip"]);
    if let Some(w) = crate::main_window(app) {
        d = d.set_parent(&w);
    }
    // Development: a test names the folder the panel opens in (never the person's own folders).
    if let Some(dir) = std::env::var_os("EARENDEL_SHELL_SAVE_DIR") {
        d = d.set_directory(dir);
    }
    let Some(destination) = d.blocking_save_file().and_then(|p| p.into_path().ok()) else { return Ok(None) };
    let path = destination.display().to_string();
    let ok = tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = std::process::Command::new(&bin);
        cmd.args(args(&destination)).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
        if let Some(scripts) = scripts {
            cmd.env("EARENDEL_SCRIPTS_DIR", scripts);
        }
        match cmd.output() {
            Ok(out) => {
                if !out.status.success() {
                    eprintln!("[earendel-shell] {what}: {} {}", out.status, String::from_utf8_lossy(&out.stderr).trim());
                }
                out.status.success()
            }
            Err(e) => {
                eprintln!("[earendel-shell] {what}: {e}");
                false
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(Some(Exported { ok, path }))
}

/// A shortcut recorder in the page starts (`on`) or stops listening. While any listens the menus carry
/// no keys, so every combination reaches the recorder, and Quick Entry's global key is off (core
/// `shortcuts::Recorders`, `quick_entry::Center::pause`). The page also calls `preventDefault` on the keys it
/// records: WebKit then keeps them from the menu (tried live, ⌘1 and ⌘A).
#[tauri::command]
pub fn recording_shortcut(app: AppHandle, shell: State<'_, Shared>, on: bool) {
    let changed = {
        let mut recorders = shell.recorders.lock().unwrap();
        if on {
            recorders.start()
        } else {
            recorders.stop()
        }
    };
    if changed {
        reinstall_menu(&app, if on { "recording a shortcut: menu keys off" } else { "recording ended: menu keys back" });
    }
    crate::quick_entry::recording(&app, on);
}

/// The menus again from the stored shortcuts (the recorders decide whether they carry keys).
pub fn reinstall_menu(app: &AppHandle, why: &str) {
    let stored = shortcuts::load(&app.state::<Shared>().shortcuts_file());
    eprintln!("[earendel-shell] {why}");
    crate::install_menu(app, &stored);
}

/// The interface scale in percent: the host's /preferences EarendelInterfaceScale (View › Zoom; Settings ›
/// Appearance), the one scale the page draws.
#[tauri::command]
pub async fn zoom(shell: State<'_, Shared>) -> Result<u32, String> {
    let shell = shell.inner().clone();
    tauri::async_runtime::spawn_blocking(move || crate::prefs::scale(&shell)).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_zoom(app: AppHandle, percent: u32) -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(move || crate::apply_zoom(&app, percent)).await.map_err(|e| e.to_string())?
}

/// Relaunches the app after the quit sequence (a language change, Settings › Restart now).
#[tauri::command]
pub fn relaunch(app: AppHandle) {
    crate::request_relaunch(&app);
}

/// What the engine answered to «unload the idle models».
#[derive(Serialize)]
pub struct Freed {
    pub status: u16,
    pub answer: serde_json::Value,
}

/// Verification › Free memory (N13.2): the engine's `POST /earendel/models/unload-idle`, as the Swift
/// app sends it. The page cannot call the engine itself (another origin, no token); the shell finds the
/// engine where it is now (`<support>/engine-port`).
#[tauri::command]
pub async fn free_memory(shell: State<'_, Shared>) -> Result<Freed, String> {
    let port = engine::port(std::env::var("EARENDEL_ENGINE_PORT").ok().as_deref(), &shell.platform.support_dir());
    tauri::async_runtime::spawn_blocking(move || {
        let mut req = http::Request::post("/earendel/models/unload-idle", None, b"");
        req.timeout = std::time::Duration::from_secs(60);
        match http::send(http::Endpoint { port }, &req) {
            Ok(reply) => Ok(Freed { status: reply.status, answer: reply.json().unwrap_or(serde_json::Value::Null) }),
            Err(http::HttpError::Refused) => Err(format!("the engine does not answer on port {port}")),
            Err(e) => Err(format!("{e:?}")),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// N3.6: the banner shown over the chat now (null: none), for a page that loads after it was raised;
/// changes come as the `earendel:services` event.
#[tauri::command]
pub fn services(shell: State<'_, Shared>) -> Option<crate::services::Banner> {
    shell.services.banner()
}

/// N3.6: the banner's button was pressed (reload the chat, restart the services or try again: the
/// shell decides which from what it knows now).
#[tauri::command]
pub fn service_pressed(app: AppHandle, shell: State<'_, Shared>) {
    let (shell, app) = (shell.inner().clone(), app.clone());
    std::thread::spawn(move || crate::services::pressed(&shell, &app));
}

/// The page's answer to `earendel.beforeQuit` during a quit (sent by the shell's own script).
#[tauri::command]
pub fn quit_answer(shell: State<'_, Shared>, id: u64, answer: String) {
    shell.quit_answer(id, answer);
}

/// N1.28: a double-click on the page's title bar (a `data-tauri-drag-region`), done as System Settings
/// says (zoom, minimize or nothing) instead of Tauri's own maximize.
#[tauri::command]
pub fn title_double_click(window: tauri::Window, shell: State<'_, Shared>) {
    use earendel_shell_core::window::{title_double_click, TitleAction};
    let setting = shell.platform.title_double_click();
    let action = title_double_click(setting.as_deref());
    eprintln!("[earendel-shell] title bar double-click: AppleActionOnDoubleClick {setting:?} -> {action:?}");
    match action {
        // The setup window keeps its size (founder, 2026-12-07).
        TitleAction::Zoom if crate::in_setup_window() => {}
        TitleAction::Zoom => {
            if window.is_maximized().unwrap_or(false) {
                let _ = window.unmaximize();
            } else {
                let _ = window.maximize();
            }
        }
        TitleAction::Minimize => {
            let _ = window.minimize();
        }
        TitleAction::None => {}
    }
}
