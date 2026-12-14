//! View › «Use Open WebUI’s sidebar» (EarendelWindow.swift:249): Open WebUI keeps what the new chat has
//! not natively yet (Workspace, Notes, Calendar, Automations, Playground, Channels, the admin panel), so
//! the shell opens it, behind the host as today (`http://127.0.0.1:<host port>/`), in a window of its
//! own with its sidebar shown. Signed in as the Swift app signs in (`localSession`): `.env`'s first-run
//! account at `/api/v1/auths/signin`, else (the password was changed in the chat) the session
//! `earendel-setup session-token` makes, once the chat accepts it. The token goes to the page as the
//! Swift app gives it: `localStorage.token` at document start and the chat's own `token` cookie.

use crate::http::{self, Endpoint, Request};
use std::path::{Path, PathBuf};

/// The window's label: no capability names it, so its pages get no bridge command.
pub const LABEL: &str = "openwebui";
/// The View menu item's id.
pub const MENU_ID: &str = "openWebUI";
/// The cookie Open WebUI's own sign-in sets (and its auth page adopts).
pub const COOKIE: &str = "token";
/// The cookie's life, as the Swift app sets it (28 days).
pub const COOKIE_DAYS: i64 = 28;

/// The Swift app's title for the item (it.lproj source, en.lproj translation).
pub fn menu_title(english: bool) -> &'static str {
    crate::menus::label(MENU_ID, english)
}

/// The chat's locale, as the Swift app gives it (`SettingsWindowController.chatLocale`).
pub fn locale(english: bool) -> &'static str {
    if english {
        "en-US"
    } else {
        "it-IT"
    }
}

/// The address the window opens: the host's, which serves Open WebUI as today.
pub fn address(endpoint: Endpoint) -> String {
    format!("{}/", endpoint.origin())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub email: String,
    pub password: String,
}

/// `.env`'s first-run account in the first of `roots` that has one (the Swift app's `localAccount`:
/// `EARENDEL_ROOT`, then Application Support).
pub fn account(roots: &[PathBuf]) -> Option<Account> {
    roots.iter().find_map(|root| {
        let values = env_file(&root.join(".env"));
        let get = |k: &str| values.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
        Some(Account { email: get("WEBUI_ADMIN_EMAIL")?, password: get("WEBUI_ADMIN_PASSWORD")? })
    })
}

/// `KEY=value` lines as the Swift app reads them: blank lines, `#` lines and lines without `=` are
/// skipped; the value is everything after the first `=`.
fn env_file(path: &Path) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(path) else { return vec![] };
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect()
}

/// `POST /api/v1/auths/signin` with the account: the session token when the chat accepts it.
pub fn sign_in(endpoint: Endpoint, account: &Account) -> Option<String> {
    let body = serde_json::json!({ "email": account.email, "password": account.password }).to_string();
    let reply = http::send(endpoint, &Request::post("/api/v1/auths/signin", None, body.as_bytes())).ok()?;
    if reply.status != 200 {
        return None;
    }
    usable(reply.json()?["token"].as_str()?)
}

/// A token as `earendel-setup session-token` printed it, or as the chat gave it: one line, not empty.
pub fn usable(token: &str) -> Option<String> {
    let token = token.trim();
    (!token.is_empty() && !token.contains(['\n', '\r'])).then(|| token.to_string())
}

/// The chat answers `GET /api/v1/auths/` with this session.
pub fn session_works(endpoint: Endpoint, token: &str) -> bool {
    http::send(endpoint, &Request::get("/api/v1/auths/", Some(token))).is_ok_and(|r| r.status == 200)
}

/// Waits for Open WebUI behind the host as the Swift app's `chatIsUp` does before signing in: `GET /`
/// until it answers 200; a refused connection, or 60 s of other answers (503 while the host's chat
/// supervisor starts it), ends the wait. Opened from the menu right after launch, the chat may still be
/// starting: signing in then would leave the window signed out.
pub fn wait_until_up(endpoint: Endpoint, pause: std::time::Duration) -> bool {
    use crate::services::{chat_probe_step, ChatProbeStep};
    let start = std::time::Instant::now();
    loop {
        let (code, refused) = match http::send(endpoint, &Request::get("/", None)) {
            Ok(r) => (r.status, false),
            Err(http::HttpError::Refused) => (0, true),
            Err(_) => (0, false),
        };
        match chat_probe_step(code, refused, start.elapsed().as_secs_f64()) {
            ChatProbeStep::Up => return true,
            ChatProbeStep::Down => return false,
            ChatProbeStep::Again => std::thread::sleep(pause),
        }
    }
}

/// At document start in the window: the session and locale as the Swift app gives them, the theme
/// following the system, and Open WebUI's sidebar open unless the person closed it in this window
/// before (Open WebUI keeps that choice in `localStorage.sidebar`; with none stored it starts closed).
///
/// The chat's own `token` cookie (image and file links carry no bearer) is set here too, by the page,
/// on the chat's origin: set from the shell (`set_cookie`) it spun the main run loop inside the
/// event loop's handler and the app froze for good (rc.11).
pub fn start_script(token: Option<&str>, english: bool) -> String {
    let cookie = token
        .map(|t| {
            let value = format!("{COOKIE}={}; path=/; max-age={}; samesite=lax", t, COOKIE_DAYS * 86_400);
            format!("try{{if(location.protocol==='http:')document.cookie={};}}catch(e){{}}", serde_json::Value::from(value))
        })
        .unwrap_or_default();
    let token = token.map(|t| format!("localStorage.setItem('token',{});", serde_json::Value::from(t))).unwrap_or_default();
    format!(
        "(function(){{try{{{token}localStorage.setItem('locale','{}');localStorage.setItem('theme','system');\
         if(localStorage.getItem('sidebar')===null)localStorage.setItem('sidebar','true');}}catch(e){{}}{cookie}}})();",
        locale(english)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// A chat on loopback that keeps each request's head and body.
    fn chat(answer: impl Fn(&str, &str, &str) -> (u16, String) + Send + 'static) -> (Endpoint, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut s = stream.unwrap();
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    raw.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&raw).to_string();
                    let done = text.find("\r\n\r\n").is_some_and(|at| {
                        let len = text.lines().find_map(|l| l.strip_prefix("Content-Length: ")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                        raw.len() >= at + 4 + len
                    });
                    if done || n == 0 {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&raw).to_string();
                let first = text.lines().next().unwrap_or("").to_string();
                let auth = text.lines().find_map(|l| l.strip_prefix("Authorization: ")).unwrap_or("").to_string();
                let body = text.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
                log.lock().unwrap().push(format!("{first} | {auth} | {body}"));
                let (status, reply) = answer(&first, &auth, &body);
                let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reply}", reply.len());
            }
        });
        (Endpoint { port }, seen)
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("earendel-shell-webui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_item_has_the_swift_apps_title_in_both_languages() {
        assert_eq!(menu_title(false), "Usa la barra laterale di Open WebUI");
        assert_eq!(menu_title(true), "Use Open WebUI’s sidebar");
        assert_eq!(address(Endpoint { port: 47321 }), "http://127.0.0.1:47321/");
    }

    #[test]
    fn the_account_is_envs_first_run_one_in_the_first_root_that_has_it() {
        let root = dir("root");
        let support = dir("support");
        std::fs::write(root.join(".env"), "# no account here\nWEBUI_SECRET_KEY=k\nWEBUI_ADMIN_EMAIL=\n").unwrap();
        std::fs::write(support.join(".env"), "WEBUI_SECRET_KEY=s=e=c\n\nWEBUI_ADMIN_EMAIL=a@earendel.local\nWEBUI_ADMIN_PASSWORD=p=w\n").unwrap();
        let roots = [root.clone(), support.clone()];
        assert_eq!(account(&roots), Some(Account { email: "a@earendel.local".into(), password: "p=w".into() }));
        std::fs::write(root.join(".env"), "WEBUI_ADMIN_EMAIL=r@earendel.local\nWEBUI_ADMIN_PASSWORD=r\n").unwrap();
        assert_eq!(account(&roots).map(|a| a.email).as_deref(), Some("r@earendel.local"));
        assert_eq!(account(&[dir("none")]), None);
    }

    #[test]
    fn signing_in_sends_the_account_and_takes_the_chats_token() {
        let (endpoint, seen) = chat(|first, _, body| {
            let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
            match (first, v["password"].as_str()) {
                ("POST /api/v1/auths/signin HTTP/1.1", Some("p\"w")) => (200, r#"{"token":"eyJ.a.b","token_type":"Bearer"}"#.into()),
                _ => (400, r#"{"detail":"The email or password provided is incorrect."}"#.into()),
            }
        });
        let good = Account { email: "a@earendel.local".into(), password: "p\"w".into() };
        assert_eq!(sign_in(endpoint, &good).as_deref(), Some("eyJ.a.b"));
        let sent = seen.lock().unwrap()[0].clone();
        assert!(sent.ends_with(r#"| {"email":"a@earendel.local","password":"p\"w"}"#), "{sent}");
        assert!(sent.contains("|  |"), "no bearer on the sign-in: {sent}");
        assert_eq!(sign_in(endpoint, &Account { password: "changed".into(), ..good }), None);
    }

    #[test]
    fn a_made_session_counts_only_when_the_chat_accepts_it() {
        let (endpoint, _) = chat(|first, auth, _| match (first, auth) {
            ("GET /api/v1/auths/ HTTP/1.1", "Bearer good") => (200, "{}".into()),
            _ => (401, "{}".into()),
        });
        assert!(session_works(endpoint, "good"));
        assert!(!session_works(endpoint, "old"));
        assert!(!session_works(Endpoint { port: 1 }, "good"), "no chat, no session");
        assert_eq!(usable("  eyJ.a.b\n").as_deref(), Some("eyJ.a.b"));
        assert_eq!(usable("one\ntwo"), None);
        assert_eq!(usable(" \n"), None);
    }

    #[test]
    fn the_window_waits_for_the_chat_as_the_swift_app_does() {
        let asked = Arc::new(Mutex::new(0));
        let n = asked.clone();
        let (endpoint, seen) = chat(move |first, _, _| {
            let mut n = n.lock().unwrap();
            *n += 1;
            match (first, *n) {
                ("GET / HTTP/1.1", 3..) => (200, "<title>Open WebUI</title>".into()),
                _ => (503, r#"{"detail":"the chat is starting"}"#.into()),
            }
        });
        assert!(wait_until_up(endpoint, std::time::Duration::from_millis(10)), "up at the third answer");
        assert_eq!(seen.lock().unwrap().len(), 3, "asked until it answered 200, then no more");
        assert!(!wait_until_up(Endpoint { port: 1 }, std::time::Duration::from_millis(10)), "no host: not waited for");
    }

    #[test]
    fn the_page_starts_signed_in_with_its_sidebar_unless_closed_before() {
        let script = start_script(Some("eyJ'a\".b"), false);
        assert!(script.contains(r#"localStorage.setItem('token',"eyJ'a\".b");"#), "{script}");
        assert!(script.contains("localStorage.setItem('locale','it-IT');"), "{script}");
        assert!(script.contains("localStorage.setItem('theme','system');"), "{script}");
        assert!(script.contains("if(localStorage.getItem('sidebar')===null)localStorage.setItem('sidebar','true');"), "{script}");
        let plain = start_script(Some("abc.def"), false);
        assert!(plain.contains(r#"document.cookie="token=abc.def; path=/; max-age=2419200; samesite=lax";"#), "{plain}");
        let without = start_script(None, true);
        assert!(!without.contains("'token'"), "{without}");
        assert!(!without.contains("document.cookie"), "{without}");
        assert!(without.contains("'locale','en-US'"), "{without}");
    }
}
