//! Arc's notifications (N10): once the chat is open the shell follows the host's app stream
//! (`GET /earendel/chat/v1/stream`, chat protocol §5.2) and posts what core `notices::Watch` plans, in
//! the language of the host's settings, under the person's switches (bridge `setNotificationPrefs`).
//! The Swift app polled `/earendel/jobs` and the confirmation lists every 5 s; the stream says the same
//! things as they happen. A click opens its conversation (main.rs).

use crate::platform::{NoticeRequest, Platform};
use crate::shell::Shared;
use earendel_shell_core::http::{self, Request};
use earendel_shell_core::notices::{asking_notice, test_blocker, test_notice, Planned, Prefs, TestResult, Watch};
use earendel_shell_core::sse;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const STREAM: &str = "/earendel/chat/v1/stream";
const SETTINGS: &str = "/earendel/chat/v1/settings";

pub struct Notices {
    prefs: Mutex<Prefs>,
    file: PathBuf,
    english: AtomicBool,
    /// The running watcher's number: a newer one ends the older at its next event.
    watcher: AtomicU64,
    /// macOS was asked for the permission in this run (at the first job, as the Swift app does).
    asked: AtomicBool,
}

impl Notices {
    pub fn new(support: &std::path::Path) -> Notices {
        let file = support.join("shell/notifications.json");
        Notices { prefs: Mutex::new(Prefs::load(&file)), file, english: AtomicBool::new(true), watcher: AtomicU64::new(0), asked: AtomicBool::new(false) }
    }

    pub fn prefs(&self) -> Prefs {
        self.prefs.lock().unwrap().clone()
    }

    pub fn set_prefs(&self, prefs: Prefs) -> Result<(), String> {
        prefs.save(&self.file).map_err(|e| e.to_string())?;
        *self.prefs.lock().unwrap() = prefs;
        Ok(())
    }

    pub fn english(&self) -> bool {
        self.english.load(Ordering::Relaxed)
    }

    /// The confirmation button's title in the app's language.
    pub fn open_title(english: bool) -> &'static str {
        if english {
            "Open"
        } else {
            "Apri"
        }
    }
}

/// Follows the app stream from now on (a new call replaces the running watcher).
pub fn watch(shell: Shared) {
    let me = shell.notices.watcher.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        let mut plan = Watch::default();
        let mut seq: Option<u64> = None;
        while shell.notices.watcher.load(Ordering::SeqCst) == me && !shell.leaving.load(Ordering::SeqCst) {
            read_language(&shell);
            crate::prefs::read(&shell);
            if let Err(why) = follow(&shell, me, &mut plan, &mut seq) {
                eprintln!("[earendel-shell] notices: stream ended ({why}); again in 2 s");
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

fn token(shell: &Shared) -> Option<String> {
    earendel_shell_core::token::read(&shell.support)
}

fn read_language(shell: &Shared) {
    let Some(token) = token(shell) else { return };
    let Some(settings) = http::send(shell.endpoint, &Request::get(SETTINGS, Some(&token))).ok().filter(|r| r.status == 200).and_then(|r| r.json()) else { return };
    if let Some(lang) = settings["language"].as_str() {
        set_language(shell, lang);
    }
    if shell.marks.lock().unwrap().with_settings(&settings) {
        crate::show_marks(shell);
    }
}

fn set_language(shell: &Shared, lang: &str) {
    let english = lang != "it";
    if shell.notices.english.swap(english, Ordering::Relaxed) != english {
        shell.platform.notices_language(Notices::open_title(english));
        // The menu items that follow the language (View › «Use Open WebUI’s sidebar»).
        if let Some(app) = crate::APP.get() {
            crate::bridge::reinstall_menu(app, if english { "menus in English" } else { "menus in Italian" });
        }
    }
}

/// One connection: reads until the host closes it or a newer watcher starts.
fn follow(shell: &Shared, me: u64, plan: &mut Watch, seq: &mut Option<u64>) -> Result<(), String> {
    let token = token(shell).ok_or("no token yet")?;
    let path = match seq {
        Some(n) => format!("{STREAM}?after={n}"),
        None => STREAM.to_string(),
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], shell.endpoint.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| e.to_string())?;
    // The host sends a keep-alive every 15 s: a minute of silence is a dead connection.
    stream.set_read_timeout(Some(Duration::from_secs(60))).map_err(|e| e.to_string())?;
    let head = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\nAccept: text/event-stream\r\nConnection: close\r\n\r\n",
        shell.endpoint.port
    );
    stream.write_all(head.as_bytes()).map_err(|e| e.to_string())?;
    let mut parser = sse::Parser::default();
    let mut header = Vec::new();
    let mut body_started = false;
    let mut buf = [0u8; 16 * 1024];
    loop {
        if shell.notices.watcher.load(Ordering::SeqCst) != me || shell.leaving.load(Ordering::SeqCst) {
            return Ok(());
        }
        let n = stream.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("closed".into());
        }
        let bytes = &buf[..n];
        if !body_started {
            header.extend_from_slice(bytes);
            let Some(at) = header.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
            let status = String::from_utf8_lossy(&header[..at]).lines().next().unwrap_or("").to_string();
            if !status.contains(" 200 ") {
                return Err(status);
            }
            body_started = true;
            let rest = header.split_off(at + 4);
            for event in parser.feed(&rest) {
                handle(shell, plan, seq, &event);
            }
            continue;
        }
        for event in parser.feed(bytes) {
            handle(shell, plan, seq, &event);
        }
    }
}

fn handle(shell: &Shared, plan: &mut Watch, seq: &mut Option<u64>, event: &sse::Event) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&event.data) else { return };
    let kind = value["type"].as_str().unwrap_or(&event.event).to_string();
    if kind == "hello" {
        // From now on: what happened before the app opened is not told (the Swift app's first list).
        // A host whose numbers went back (its data restored) is followed from its own number.
        let now = value["data"]["seq"].as_u64();
        if seq.is_none() || matches!((now, *seq), (Some(n), Some(last)) if n < last) {
            *seq = now;
        }
        return;
    }
    if let Some(n) = value["seq"].as_u64() {
        if seq.is_some_and(|last| n <= last) {
            return;
        }
        *seq = Some(n);
    }
    match kind.as_str() {
        "settings.updated" => {
            if let Some(lang) = value["data"]["language"].as_str() {
                set_language(shell, lang);
            }
            if shell.marks.lock().unwrap().with_settings(&value["data"]) {
                crate::show_marks(shell);
            }
        }
        "preferences.updated" => crate::prefs::apply(shell, &value["data"]),
        // Asked when the first job starts, while the person is at the Mac, not at launch.
        "job.started" | "turn.started" if shell.notices.prefs().enabled && !shell.notices.asked.swap(true, Ordering::SeqCst) => {
            let shell = shell.clone();
            std::thread::spawn(move || {
                let _ = shell.platform.authorize_notices();
            });
        }
        _ => {}
    }
    let english = shell.notices.english();
    for planned in plan.event(&value, &shell.notices.prefs(), english) {
        post_planned(shell, planned, english);
    }
}

fn post_planned(shell: &Shared, planned: Planned, english: bool) {
    let request = match planned {
        Planned::Post { id, text, chat, confirmation } => NoticeRequest { id, title: text.0, body: text.1, chat, confirmation },
        Planned::Asking { id, kind, conversation } => {
            let title = conversation_title(shell, &conversation).unwrap_or_default();
            let (title, body) = asking_notice(kind, &title, english);
            NoticeRequest { id, title, body, chat: Some(conversation), confirmation: None }
        }
    };
    match shell.platform.post_notice(&request) {
        Ok(()) => eprintln!("[earendel-shell] notices: posted {}", request.id),
        Err(why) => eprintln!("[earendel-shell] notices: {} not posted: {why}", request.id),
    }
}

fn conversation_title(shell: &Shared, id: &str) -> Option<String> {
    let token = token(shell)?;
    let path = format!("/earendel/chat/v1/conversations/{id}");
    let reply = http::send(shell.endpoint, &Request::get(&path, Some(&token))).ok().filter(|r| r.status == 200)?;
    let v = reply.json()?;
    v["title"].as_str().or_else(|| v["conversation"]["title"].as_str()).map(str::to_string)
}

/// The page's own notification (bridge `notify`).
pub fn post_from_page(shell: &Shared, title: String, body: String, conversation: Option<String>) -> Result<(), String> {
    if !shell.platform.notices_available() {
        return Err("notifications need the app bundle".into());
    }
    let _ = shell.platform.authorize_notices();
    let chat = conversation.filter(|c| earendel_shell_core::notices::valid_chat_id(c));
    let id = format!("page-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    shell.platform.post_notice(&NoticeRequest { id, title, body, chat, confirmation: None })
}

/// macOS's permission: granted, denied or not-determined.
pub fn permission(shell: &Shared) -> &'static str {
    match shell.platform.notice_settings().map(|s| s.status) {
        Some(1) => "denied",
        Some(2..) => "granted",
        _ => "not-determined",
    }
}

/// «Test notification» (`postTest`): asks when never asked, reads how alerts show, sends one and
/// checks it reached the Notification Centre.
pub fn test(shell: &Shared) -> TestResult {
    let english = shell.notices.english();
    if !shell.platform.notices_available() {
        return TestResult::Failed("notifications need the app bundle".into());
    }
    let asked = shell.platform.authorize_notices();
    let Some(settings) = shell.platform.notice_settings() else {
        return TestResult::Failed(if english { "macOS did not answer." } else { "macOS non ha risposto." }.into());
    };
    if let Some(blocker) = test_blocker(settings.status, settings.alert_style, settings.alerts) {
        return blocker;
    }
    if settings.status == 0 {
        return TestResult::Failed(asked.err().unwrap_or_else(|| {
            if english { "macOS has not answered the permission request yet." } else { "macOS non ha ancora risposto alla richiesta di permesso." }.into()
        }));
    }
    let id = format!("arc-test-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let (title, body) = test_notice(english);
    if let Err(why) = shell.platform.post_notice(&NoticeRequest { id: id.clone(), title, body, chat: None, confirmation: None }) {
        return TestResult::Failed(why);
    }
    std::thread::sleep(Duration::from_millis(1500));
    if shell.platform.delivered_notices().contains(&id) {
        TestResult::Shown
    } else {
        TestResult::NotDelivered
    }
}
