//! View › «Use Open WebUI’s sidebar»: Open WebUI behind the host in a window of its own, signed in as
//! the Swift app signs in (logic in core `webui`). The window gets no bridge command (no capability
//! names its label); links to other sites open in the default browser; closing it closes only it.

use crate::platform::{self, Platform};
use crate::shell::Shared;
use earendel_shell_core::webui;
use std::path::PathBuf;
use tauri::webview::{DownloadEvent, NewWindowResponse};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

/// The session the Swift app's `localSession` makes: the sign-in with `.env`'s account, else (the
/// password was changed in the chat) `earendel-setup session-token`, once the chat accepts it. None
/// without an account: the page then shows Open WebUI's own sign-in.
fn session(shell: &Shared) -> Option<String> {
    let mut roots: Vec<PathBuf> = std::env::var_os("EARENDEL_ROOT").filter(|r| !r.is_empty()).map(PathBuf::from).into_iter().collect();
    roots.push(shell.support.clone());
    let account = webui::account(&roots)?;
    if let Some(token) = webui::sign_in(shell.endpoint, &account) {
        eprintln!("[earendel-shell] Open WebUI: signed in with the first-run account");
        return Some(token);
    }
    let out = crate::backup::tool(shell)?.arg("session-token").stdin(std::process::Stdio::null()).output().ok()?;
    let token = out.status.success().then(|| webui::usable(&String::from_utf8_lossy(&out.stdout))).flatten()?;
    let works = webui::session_works(shell.endpoint, &token);
    eprintln!("[earendel-shell] Open WebUI: the made session {}", if works { "works" } else { "was refused" });
    works.then_some(token)
}

/// Brings the window forward, or opens it (signing in off the main thread first).
pub fn open(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(webui::LABEL) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let shell = app.state::<Shared>().inner().clone();
        let started = std::time::Instant::now();
        let up = webui::wait_until_up(shell.endpoint, std::time::Duration::from_secs(1));
        eprintln!("[earendel-shell] Open WebUI: {} after {} ms", if up { "up" } else { "not up" }, started.elapsed().as_millis());
        let token = up.then(|| session(&shell)).flatten();
        let english = shell.notices.english();
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Err(e) = build(&handle, &shell, token.as_deref(), english) {
                eprintln!("[earendel-shell] Open WebUI's window did not open: {e}");
            }
        });
    });
}

fn build(app: &AppHandle, shell: &Shared, token: Option<&str>, english: bool) -> tauri::Result<()> {
    if app.get_webview_window(webui::LABEL).is_some() {
        return Ok(());
    }
    let origin = shell.endpoint.origin();
    let same = [origin.clone(), format!("http://localhost:{}", shell.endpoint.port)];
    let new_window = same.clone();
    let blank: tauri::Url = "about:blank".parse().expect("about:blank");
    let window = WebviewWindowBuilder::new(app, webui::LABEL, WebviewUrl::External(blank))
        .title("Open WebUI")
        .inner_size(1280.0, 820.0)
        .min_inner_size(800.0, 560.0)
        .center()
        .initialization_script(webui::start_script(token, english))
        .on_navigation(move |url| {
            if url.scheme() == "about" || same.contains(&url.origin().ascii_serialization()) {
                return true;
            }
            let _ = platform::Current.open_external(url.as_str());
            false
        })
        .on_new_window(move |url, _| {
            // Open WebUI's «open in a new tab» stays in the app's browser of choice for other sites;
            // its own pages open in this window.
            if new_window.contains(&url.origin().ascii_serialization()) {
                if let Some(w) = crate::APP.get().and_then(|a| a.get_webview_window(webui::LABEL)) {
                    let _ = w.navigate(url);
                }
            } else {
                let _ = platform::Current.open_external(url.as_str());
            }
            NewWindowResponse::Deny
        })
        .on_download(|_, event| {
            if let DownloadEvent::Requested { destination, .. } = event {
                return crate::download_to(destination);
            }
            true
        })
        .build()?;
    crate::no_backspace_back(&window);
    window.navigate(webui::address(shell.endpoint).parse().expect("the host's address"))?;
    // In front, as any window a menu item opens (behind the chat window it would not even paint).
    let _ = window.set_focus();
    Ok(())
}
