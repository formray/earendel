//! Connected apps (N12.25): the shell's own question when an MCP app or ACP editor asks to use Arc
//! (the Swift app's `ClientApprovals`, every 5 s), and bridge `manageClient` for Settings' buttons.
//! Both ask in a sheet with the host's list read with the shell's key, and answer the host with the
//! key; a page can do neither (the host refuses it). Logic and texts in core `clients`.

use crate::shell::Shared;
use earendel_shell_core::clients::{self, Action, Client};
use earendel_shell_core::host::CONFIRM_HEADER;
use earendel_shell_core::http::{self, Request};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Runtime};

static WATCHING: AtomicBool = AtomicBool::new(false);
/// Requests already answered in this run (the Swift app's `answered`): asked once.
static ANSWERED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// The host's clients, read with the key.
pub fn list(shell: &Shared) -> Result<Vec<Client>, String> {
    let key = shell.host.key().map(|k| k.header()).ok_or("this window's host was not started by the shell: it has no key")?;
    let mut req = Request::get(clients::LIST, None);
    req.headers.push((CONFIRM_HEADER, key));
    let reply = http::send(shell.endpoint, &req).map_err(|e| format!("{e:?}"))?;
    if reply.status != 200 {
        return Err(format!("the host answered HTTP {} to the list", reply.status));
    }
    clients::parse(reply.json().as_ref()).ok_or_else(|| "the host's list has no clients".into())
}

/// Approve or revoke with the key: Ok(true) done, Ok(false) unknown to the host.
fn send(shell: &Shared, action: Action, id: &str) -> Result<bool, String> {
    let key = shell.host.key().map(|k| k.header()).ok_or("no key")?;
    let body = serde_json::json!({"client_id": id}).to_string();
    let mut req = Request::post(action.route(), None, body.as_bytes());
    req.headers.push((CONFIRM_HEADER, key));
    let reply = http::send(shell.endpoint, &req).map_err(|e| format!("{e:?}"))?;
    clients::answered(reply.status)
}

/// The sheet over the main window; true when the person pressed the button that acts. That button
/// goes second: rfd's first is the default (Return), so a key already being typed never acts.
pub fn sheet<R: Runtime>(app: &AppHandle<R>, title: &str, text: &str, act: &str, keep: &str) -> bool {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    let mut dialog = app.dialog().message(text);
    if let Some(w) = crate::main_window(app) {
        dialog = dialog.parent(&w);
    }
    let kept = dialog.title(title).kind(MessageDialogKind::Warning).buttons(MessageDialogButtons::OkCancelCustom(keep.into(), act.into())).blocking_show();
    !kept
}

/// Asks about one client and answers the host. For the shell's own question a «Don't Allow» removes
/// the request (the Swift app revokes it); from Settings a «Cancel» changes nothing.
fn ask<R: Runtime>(app: &AppHandle<R>, shell: &Shared, action: Action, client: &Client, refuse_removes: bool) -> Result<bool, String> {
    let english = shell.notices.english();
    let (title, text) = match action {
        Action::Approve => clients::approve_prompt(client, english),
        Action::Revoke => clients::revoke_prompt(client, english),
    };
    let (act, keep) = clients::buttons(action, english);
    let yes = sheet(app, &title, &text, act, keep);
    eprintln!("[earendel-shell] clients: {:?} {} → {}", action, client.id, if yes { act } else { keep });
    if yes {
        send(shell, action, &client.id)
    } else {
        if refuse_removes {
            send(shell, Action::Revoke, &client.id)?;
        }
        Ok(false)
    }
}

/// From the chat's opening on, every 5 s: the oldest request not answered yet gets the question.
pub fn watch<R: Runtime>(shell: Shared, app: AppHandle<R>) {
    if shell.host.key().is_none() || WATCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        while !shell.leaving.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(5));
            if shell.host.confirming.load(Ordering::SeqCst) {
                continue;
            }
            let Ok(all) = list(&shell) else { continue };
            let next = {
                let mut answered = ANSWERED.lock().unwrap();
                clients::next_pending(&all, answered.get_or_insert_with(HashSet::new)).cloned()
            };
            let Some(client) = next else { continue };
            if shell.host.confirming.swap(true, Ordering::SeqCst) {
                continue;
            }
            ANSWERED.lock().unwrap().get_or_insert_with(HashSet::new).insert(client.id.clone());
            if let Err(why) = ask(&app, &shell, Action::Approve, &client, true) {
                eprintln!("[earendel-shell] clients: {} not answered: {why}", client.id);
            }
            shell.host.confirming.store(false, Ordering::SeqCst);
        }
    });
}

/// Bridge `manageClient`: the page names the client, the host's list says who it is.
pub fn manage<R: Runtime>(app: &AppHandle<R>, shell: &Shared, action: Action, id: &str, page_name: &str) -> Result<bool, String> {
    let all = list(shell)?;
    let Some(client) = all.iter().find(|c| c.id == id) else { return Ok(false) };
    if client.name != page_name {
        eprintln!("[earendel-shell] clients: the page named {id} {page_name:?}, the host {:?}; the host's name is shown", client.name);
    }
    if action == Action::Approve {
        ANSWERED.lock().unwrap().get_or_insert_with(HashSet::new).insert(client.id.clone());
    }
    ask(app, shell, action, client, false)
}
