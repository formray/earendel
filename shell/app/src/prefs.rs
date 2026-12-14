//! The host's `/preferences` (chat protocol 1.21.0) that the shell itself acts on: the notification
//! switches, the menus' shortcuts and the interface scale that View › Zoom steps (core `zoom`). Read when the app stream connects and on every
//! `preferences.updated`, so a change made by any page or client reaches the menus and the notices.
//! The host is the one store: a shortcut set through the bridge is written to it as well, in the form
//! the Swift app stored (a key code), and `<support>/shell/shortcuts.json` is the copy the menus are
//! built from before the host answers (no released Mac has one: the host's map always wins).

use crate::platform::Platform;
use crate::shell::Shared;
use earendel_shell_core::http::{self, Request};
use earendel_shell_core::notices::Prefs;
use earendel_shell_core::{shortcuts, zoom};
use std::collections::BTreeMap;

const ROUTE: &str = "/earendel/chat/v1/preferences";

fn token(shell: &Shared) -> Option<String> {
    earendel_shell_core::token::read(&shell.support)
}

/// GET /preferences and apply it (when the stream connects).
pub fn read(shell: &Shared) {
    let Some(token) = token(shell) else { return };
    if let Some(p) = http::send(shell.endpoint, &Request::get(ROUTE, Some(&token))).ok().filter(|r| r.status == 200).and_then(|r| r.json()) {
        apply(shell, &p);
    }
}

/// The whole `Preferences` (a GET or a `preferences.updated`'s data).
pub fn apply(shell: &Shared, p: &serde_json::Value) {
    crate::quick_entry::from_preferences(p);
    if shell.marks.lock().unwrap().with_preferences(p) {
        crate::show_marks(shell);
    }
    if let Some(choice) = p.get("EarendelLanguage").and_then(|v| v.as_str()) {
        let mut applied = shell.apple_languages.lock().unwrap();
        if applied.as_deref() != Some(choice) {
            if let Some(language) = earendel_shell_core::ui::apple_languages(choice) {
                shell.platform.set_apple_languages(language);
                eprintln!("[earendel-shell] language: macOS's texts in {} from the next start", language.unwrap_or("the Mac's language"));
            }
            *applied = Some(choice.to_string());
        }
    }
    if let Some(prefs) = Prefs::from_preferences(p) {
        if prefs != shell.notices.prefs() {
            if let Err(e) = shell.notices.set_prefs(prefs) {
                eprintln!("[earendel-shell] preferences: notification switches not stored ({e})");
            }
        }
    }
    let Some(host) = p.get("EarendelShortcuts") else { return };
    let file = shell.shortcuts_file();
    let local = shortcuts::load(&file);
    let wanted = shortcuts::from_host(host);
    if wanted == local {
        return;
    }
    match shortcuts::save(&file, &wanted) {
        Ok(stored) => {
            eprintln!("[earendel-shell] preferences: menus take the host's shortcuts ({} changed)", stored.len());
            if let Some(app) = crate::APP.get() {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || crate::install_menu(&handle, &stored));
            }
        }
        Err((id, c)) => eprintln!("[earendel-shell] preferences: shortcuts not stored ({id}: {})", c.code()),
    }
}

/// Writes the menus' map to the host (after `setShortcuts`), off the caller's thread.
pub fn push(shell: &Shared, map: &BTreeMap<String, String>) {
    let shell = shell.clone();
    let body = serde_json::json!({ "EarendelShortcuts": shortcuts::to_host(map) }).to_string();
    std::thread::spawn(move || {
        let Some(token) = token(&shell) else { return };
        match http::send(shell.endpoint, &Request::patch(ROUTE, Some(&token), body.as_bytes())) {
            Ok(r) if r.status == 200 => {}
            Ok(r) => eprintln!("[earendel-shell] preferences: shortcuts refused by the host (HTTP {})", r.status),
            Err(e) => eprintln!("[earendel-shell] preferences: shortcuts not sent ({e:?})"),
        }
    });
}

/// The interface scale the page draws (/preferences EarendelInterfaceScale), [`zoom::ACTUAL`] when the
/// host does not answer. Blocking: call it off the main thread.
pub fn scale(shell: &Shared) -> u32 {
    let Some(token) = token(shell) else { return zoom::ACTUAL };
    http::send(shell.endpoint, &Request::get(ROUTE, Some(&token)))
        .ok()
        .filter(|r| r.status == 200)
        .and_then(|r| r.json())
        .map_or(zoom::ACTUAL, |p| zoom::from_preferences(&p))
}

/// Stores the interface scale in the host (one of `zoom::STEPS`); the page applies it on
/// `preferences.updated`. Blocking: call it off the main thread.
pub fn set_scale(shell: &Shared, percent: u32) -> Result<u32, String> {
    let body = zoom::patch(percent).ok_or_else(|| format!("{percent} is not one of {:?}", zoom::STEPS))?.to_string();
    let token = token(shell).ok_or("no host session yet")?;
    match http::send(shell.endpoint, &Request::patch(ROUTE, Some(&token), body.as_bytes())) {
        Ok(r) if r.status == 200 => Ok(percent),
        Ok(r) => Err(format!("the host refused the interface scale (HTTP {})", r.status)),
        Err(e) => Err(format!("the interface scale was not sent ({e:?})")),
    }
}
