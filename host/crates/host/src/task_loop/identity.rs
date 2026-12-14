//! Who calls one of the host's own `/earendel/` routes (chat protocol §2.2): one person per Mac.
//!
//! A request with the chat's session (its bearer, or its cookie under the chat's own host names with
//! an allowed `Origin`: `ChatService::admits`) is **the local person**, with no other login: the web
//! chat's pages and the Tauri shell. Without it, as before while the 0.5.x releases ship Open WebUI:
//! the native app (local `Host`, no browser origin, a bearer) with its Open WebUI login, which Open
//! WebUI names (`GET /api/v1/auths/`). Every route that used to ask Open WebUI who is calling asks
//! here instead.

use super::state::Host;
use super::view::{self, auth_from, header, Headers};
use super::Res;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;

/// The caller of a native route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// The id every per-person store is keyed by (memory profile, routines, projects folder, cloud
    /// keys): Open WebUI's user id, or the local person's (`local_id`).
    pub id: String,
    /// Open WebUI's admin, or the local person (the only one on this Mac).
    pub admin: bool,
    /// Recognised by the chat's session.
    pub chat: bool,
}

/// Why not: a web page or another host name (`403 {"reason"}`), or no valid login (`403 {}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    Page(&'static str),
    Login,
}

impl Refused {
    /// The answer as the routes always wrote it.
    pub fn body(&self) -> String {
        match self {
            Refused::Page(reason) => json!({"reason": reason}).to_string(),
            Refused::Login => "{}".into(),
        }
    }
}

/// The chat's session, by the chat's own rules (`ChatService::admits`). Its bearer is the person
/// from any allowed origin: the shell's web view (`tauri://localhost`) calls across origins with
/// it, and a bearer is never sent by a browser on its own. The cookie is, so it counts only from
/// the chat's own page or a native caller: a browser request another site started
/// (`Sec-Fetch-Site` `same-site` or `cross-site`, such as a project's preview on another port
/// loading an image or navigating here) carries the cookie but is not the person, even without an
/// `Origin`.
pub fn chat_session(headers: &Headers) -> bool {
    let Some(chat) = crate::chat_v1::service() else { return false };
    let mut request = request_of(headers);
    request.headers.retain(|(k, _)| !k.eq_ignore_ascii_case("cookie"));
    if request.header("Authorization").is_some() && chat.admits(&request) {
        return true;
    }
    let site = header(headers, "sec-fetch-site");
    if !(site.is_empty() || site == "same-origin" || site == "none") {
        return false;
    }
    chat.admits(&request_of(headers))
}

/// The request's `Origin` when the chat allows it (the shell's web view, the chat's own page):
/// the host's own routes answer it with CORS, as the chat's do.
pub fn chat_origin(headers: &Headers) -> Option<String> {
    let origin = header(headers, "origin");
    if origin.is_empty() {
        return None;
    }
    crate::chat_v1::service().filter(|chat| chat.allows_origin(origin)).map(|_| origin.to_string())
}

fn request_of(headers: &Headers) -> earendel_chat::Request {
    earendel_chat::Request {
        method: "GET".into(),
        target: String::new(),
        headers: headers.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect(),
        body: Vec::new(),
    }
}

/// The native app's caller as the browser-page refusal reads it (`capabilities::refusal`).
pub fn native_caller(headers: &Headers) -> crate::web_search::Caller {
    crate::web_search::Caller {
        host: header(headers, "host").to_string(),
        origin: header(headers, "origin").to_string(),
        fetch_site: header(headers, "sec-fetch-site").to_string(),
        authorization: header(headers, "authorization").to_string(),
    }
}

/// Who calls: the local person with the chat's session, else the native app's Open WebUI login.
pub async fn person(host: &Host, headers: &Headers) -> Res<Result<Person, Refused>> {
    if chat_session(headers) {
        return Ok(Ok(local_person()));
    }
    if let Some(reason) = crate::capabilities::refusal(&native_caller(headers)) {
        return Ok(Err(Refused::Page(reason)));
    }
    Ok(open_webui_login(host, &auth_from(headers)).await?.ok_or(Refused::Login))
}

/// Who calls, without the page refusal (routes the old chat page also reads, and the window's own
/// controls): the local person with the chat's session, else an Open WebUI login.
pub async fn caller(host: &Host, headers: &Headers) -> Res<Option<Person>> {
    if chat_session(headers) {
        return Ok(Some(local_person()));
    }
    open_webui_login(host, &auth_from(headers)).await
}

/// Who an Open WebUI login is (`None`: not a valid login). Only the login headers are sent.
pub async fn open_webui_login(host: &Host, auth: &Headers) -> Res<Option<Person>> {
    let ex = host.exchange("GET", "/api/v1/auths/", auth, None, 3.0).await?;
    if ex.status != 200 {
        return Ok(None);
    }
    let value = view::loads_bytes(&ex.payload).unwrap_or(Value::Null);
    let Some(id) = value.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) else { return Ok(None) };
    let admin = value.get("role").and_then(Value::as_str) == Some("admin");
    Ok(Some(Person { id: id.to_string(), admin, chat: false }))
}

/// The local person: the chat's session holder, the Mac's one person.
pub fn local_person() -> Person {
    Person { id: local_id(), admin: true, chat: true }
}

/// What `local_id` falls back to on a Mac that never had Open WebUI.
pub const LOCAL: &str = "local";
static ID: Mutex<Option<String>> = Mutex::new(None);

/// The local person's id, decided once and kept in `<support>/chat/person.json`: Open WebUI's admin
/// when this Mac has Open WebUI's data (the same memory profile, routines, projects folder and cloud
/// keys as before), else [`LOCAL`].
pub fn local_id() -> String {
    let mut cached = ID.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(id) = cached.as_ref() {
        return id.clone();
    }
    let id = decide(&crate::chat_v1::data_dir().join("person.json"), &crate::lessons::webui_db());
    *cached = Some(id.clone());
    id
}

/// `local_id` at these paths (no cache): the kept id, else decided now and kept.
pub fn decide(file: &Path, webui_db: &Path) -> String {
    let kept = std::fs::read(file).ok().and_then(|raw| serde_json::from_slice::<Value>(&raw).ok());
    if let Some(id) = kept.as_ref().and_then(|v| v.get("id")).and_then(Value::as_str).filter(|id| valid(id)) {
        return id.to_string();
    }
    let (id, from) = match open_webui_admin(webui_db) {
        Some(id) => (id, "open_webui_admin"),
        None => (LOCAL.to_string(), "local"),
    };
    if let Err(e) = keep(file, &json!({"id": id, "from": from})) {
        eprintln!("[earendel-host] identity: cannot keep {}: {e}", file.display());
    }
    id
}

fn valid(id: &str) -> bool {
    (1..=128).contains(&id.len()) && !id.chars().any(char::is_control)
}

/// Open WebUI's first admin, read only (the person's data is never written).
fn open_webui_admin(db: &Path) -> Option<String> {
    if !db.is_file() {
        return None;
    }
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = rusqlite::Connection::open_with_flags(db, flags).ok()?;
    conn.query_row("SELECT id FROM user WHERE role = 'admin' ORDER BY created_at LIMIT 1", [], |r| r.get::<_, String>(0))
        .ok()
        .filter(|id| valid(id))
}

fn keep(file: &Path, value: &Value) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = file.with_extension("json.tmp");
    let mut out = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&temporary)?;
    out.write_all(value.to_string().as_bytes())?;
    out.sync_all()?;
    std::fs::rename(&temporary, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("earendel-identity-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn webui_db(dir: &Path, users: &[(&str, &str, i64)]) -> std::path::PathBuf {
        let path = dir.join("webui.db");
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute("CREATE TABLE user (id TEXT PRIMARY KEY, role TEXT, created_at INTEGER)", []).unwrap();
        for (id, role, at) in users {
            conn.execute("INSERT INTO user VALUES (?1, ?2, ?3)", rusqlite::params![id, role, at]).unwrap();
        }
        path
    }

    #[test]
    fn the_local_person_is_open_webuis_first_admin_kept_once() {
        let dir = scratch("admin");
        let db = webui_db(&dir, &[("guest-1", "user", 1), ("owner-2", "admin", 2), ("admin-3", "admin", 3)]);
        let file = dir.join("chat/person.json");
        assert_eq!(decide(&file, &db), "owner-2");
        let kept: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(kept, json!({"id": "owner-2", "from": "open_webui_admin"}));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        // Kept: a later Open WebUI change does not move the person's data.
        std::fs::remove_file(&db).unwrap();
        assert_eq!(decide(&file, &db), "owner-2");
    }

    #[test]
    fn a_mac_that_never_had_open_webui_has_the_local_person() {
        let dir = scratch("local");
        let file = dir.join("person.json");
        assert_eq!(decide(&file, &dir.join("missing.db")), LOCAL);
        // A database with no admin either.
        let other = scratch("no-admin");
        let db = webui_db(&other, &[("guest", "user", 1)]);
        assert_eq!(decide(&other.join("person.json"), &db), LOCAL);
        // A damaged file is decided again.
        std::fs::write(&file, b"{not json").unwrap();
        assert_eq!(decide(&file, &dir.join("missing.db")), LOCAL);
    }

    #[test]
    fn refusals_keep_the_routes_old_bodies() {
        assert_eq!(Refused::Page("browser_origin").body(), r#"{"reason":"browser_origin"}"#);
        assert_eq!(Refused::Login.body(), "{}");
    }
}
