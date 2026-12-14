//! Settings › Memory and backup (N12.27), as the Swift app does it: the copy asks first (what is and is
//! not copied, the latest copy) and runs `earendel-setup backup native`; the restore is native from the
//! panel to the end, because setup stops the host and the chat under the page and a restored copy
//! reopens the app. Logic and texts in core `backup`. Runs off the main thread (the sheets block).

use crate::shell::Shared;
use earendel_shell_core::backup::{self, Outcome};
use earendel_shell_core::{quit, token};
use serde::Serialize;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;

/// The copy's answer to the page (core `Summary`): the page shows `title` and `detail`.
#[derive(Serialize)]
pub struct Backed {
    pub ok: bool,
    pub title: String,
    pub detail: String,
    pub path: Option<String>,
}

/// The bundle's `earendel-setup`; outside a bundle a test names one (`EARENDEL_SHELL_SETUP_BIN`).
pub(crate) fn tool(shell: &Shared) -> Option<Command> {
    use crate::platform::Platform;
    shell.platform.setup_tool().or_else(|| std::env::var_os("EARENDEL_SHELL_SETUP_BIN").map(Command::new))
}

/// One `earendel-setup backup …`: the exit code (None: it could not run) and all it wrote.
fn run(shell: &Shared, args: &[&OsStr]) -> (Option<i32>, String) {
    let Some(mut cmd) = tool(shell) else { return (None, String::new()) };
    cmd.arg("backup").args(args).stdin(Stdio::null());
    match cmd.output() {
        Ok(out) => {
            let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            (Some(out.status.code().unwrap_or(-1)), text)
        }
        Err(e) => {
            eprintln!("[earendel-shell] backup: earendel-setup did not run: {e}");
            (None, String::new())
        }
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// The copies in `dir` with their modification time.
fn copies(dir: &Path) -> Vec<(String, u64)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    entries
        .flatten()
        .filter_map(|e| {
            let modified = e.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            Some((e.file_name().to_string_lossy().into_owned(), modified))
        })
        .collect()
}

/// The newest copy in `~/Library/Application Support/Earendel/backups` (bridge `latestBackup`).
pub fn latest_name() -> Option<String> {
    backup::latest(&copies(&backup::backups_dir(&home())))
}

/// A message sheet with one button.
fn tell(app: &AppHandle, title: &str, text: &str, button: &str) {
    use tauri_plugin_dialog::{MessageDialogButtons, MessageDialogKind};
    let mut dialog = app.dialog().message(text);
    if let Some(w) = crate::main_window(app) {
        dialog = dialog.parent(&w);
    }
    dialog.title(title).kind(MessageDialogKind::Info).buttons(MessageDialogButtons::OkCustom(button.into())).blocking_show();
}

/// The folder the restore panel opens in: the copies; a test names its own.
fn panel_dir() -> PathBuf {
    std::env::var_os("EARENDEL_SHELL_SAVE_DIR").map(PathBuf::from).unwrap_or_else(|| backup::backups_dir(&home()))
}

/// Bridge `backup`: None when the person said no.
pub fn make(app: &AppHandle, shell: &Shared) -> Result<Option<Backed>, String> {
    if tool(shell).is_none() {
        return Err("earendel-setup is not known (development without EARENDEL_SHELL_SETUP_BIN)".into());
    }
    let english = shell.notices.english();
    let (status, out) = run(shell, &["left-out".as_ref()]);
    let left_out: Vec<String> = if status == Some(0) { out.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect() } else { vec![] };
    let latest = latest_name();
    let ask = backup::backup_prompt(&left_out, latest.as_deref(), english);
    if !crate::clients::sheet(app, &ask.title, &ask.text, ask.act, ask.keep) {
        return Ok(None);
    }
    let (status, out) = run(shell, &["native".as_ref()]);
    eprintln!("[earendel-shell] backup: exit {status:?}");
    let s = backup::summary(status, &out, english);
    Ok(Some(Backed { ok: s.ok, title: s.title, detail: s.detail, path: s.path }))
}

/// Bridge `restoreBackup`: "cancelled", "failed" or "restored" (the app then reopens).
pub fn restore(app: &AppHandle, shell: &Shared) -> Result<&'static str, String> {
    if tool(shell).is_none() {
        return Err("earendel-setup is not known (development without EARENDEL_SHELL_SETUP_BIN)".into());
    }
    let english = shell.notices.english();
    let parent = crate::main_window(app);
    let mut panel = app.dialog().file().set_title(backup::choose_copy(english)).add_filter("Earendel", &backup::EXTENSIONS).set_directory(panel_dir());
    if let Some(w) = &parent {
        panel = panel.set_parent(w);
    }
    let Some(archive) = panel.blocking_pick_file().and_then(|p| p.into_path().ok()) else { return Ok("cancelled") };
    let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if backup::is_legacy(&name) {
        let (title, text) = backup::legacy(english);
        tell(app, &title, &text, "OK");
        return Ok("cancelled");
    }
    // The restore stops the host, so Arc's running work stops too: said first, as the quit does.
    let working = token::read(&shell.support).is_some_and(|t| quit::running_jobs(shell.endpoint, &t).is_ok_and(|j| !j.is_empty()));
    let ask = backup::restore_prompt(&name, working, english);
    if !crate::clients::sheet(app, &ask.title, &ask.text, ask.act, ask.keep) {
        return Ok("cancelled");
    }
    let mut key: Option<PathBuf> = None;
    loop {
        // Setup stops the host and the chat on purpose: nothing restarts them meanwhile.
        shell.services.hold();
        let mut args: Vec<&OsStr> = vec!["restore".as_ref(), archive.as_os_str()];
        if let Some(k) = &key {
            args.push(k.as_os_str());
        }
        let (status, out) = run(shell, &args);
        let outcome = backup::outcome(status, &out);
        eprintln!("[earendel-shell] restore: exit {status:?}, {outcome:?}");
        match outcome {
            Outcome::Restored { files, aside, key_installed } => {
                let (title, text, button) = backup::restored(files, &aside, key_installed, english);
                tell(app, &title, &text, button);
                crate::request_relaunch(app);
                return Ok("restored");
            }
            Outcome::NeedsKey(message) => {
                // Nothing was stopped: the services watch again while the person looks for the key.
                shell.services.release(shell, app, false);
                let ask = backup::needs_key(&message, english);
                if !crate::clients::sheet(app, &ask.title, &ask.text, ask.act, ask.keep) {
                    return Ok("cancelled");
                }
                let mut pick = app.dialog().file().set_title(backup::choose_key(english));
                if let Some(w) = &parent {
                    pick = pick.set_parent(w);
                }
                let Some(chosen) = pick.blocking_pick_file().and_then(|p| p.into_path().ok()) else { return Ok("cancelled") };
                key = Some(chosen);
            }
            Outcome::Failed { message, services_stopped } => {
                shell.services.release(shell, app, services_stopped);
                let (title, text) = backup::failed(&message, services_stopped, english);
                tell(app, &title, &text, "OK");
                return Ok("failed");
            }
        }
    }
}
