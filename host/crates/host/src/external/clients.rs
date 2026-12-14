//! External clients (MCP, ACP) and their tokens.
//!
//! A client that wants to reach Arc through the host asks for a token (`request`); the token
//! works only after the person approves that client in the app (`approve`, from the signed-in
//! app). The token is shown once and kept only as its SHA-256 in
//! `<support>/external-clients.json`; the app's login it acts as is held in memory, bound when the
//! person approves or the app refreshes it, so no Open WebUI credential is written to disk.
//! Revoking is immediate. A client token reaches only the routes in [`ALLOWED`].

use crate::language::tr;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const TOKEN_PREFIX: &str = "erc_";
pub const FILE_NAME: &str = "external-clients.json";
/// Unapproved requests kept at once; older ones are dropped first.
pub const MAX_PENDING: usize = 20;
pub const MAX_NAME: usize = 60;

/// The requests a client token may make: exactly the calls of `mcp_tools`, as (method, pattern),
/// where `{id}` is one path segment of letters, digits, `-` or `_`.
pub const ALLOWED: [(&str, &str); 13] = [
    ("POST", "/api/chat/completions"),
    ("POST", "/api/v1/chats/new"),
    ("GET", "/api/v1/chats/{id}"),
    ("POST", "/api/v1/chats/{id}"),
    ("POST", "/api/v1/files/"),
    ("GET", "/earendel/sessions"),
    ("GET", "/earendel/sessions/{id}/stack"),
    ("GET", "/earendel/artifacts"),
    ("GET", "/earendel/artifacts/{id}/content"),
    ("GET", "/earendel/routines"),
    ("POST", "/earendel/routines/run"),
    ("GET", "/earendel/agents"),
    ("POST", "/earendel/agents/{id}/stop"),
];
/// Stopping a chat's job (`/api/tasks/chat/{id}/stop`), kept apart for the count above.
const STOP_CHAT: (&str, &str) = ("POST", "/api/tasks/chat/{id}/stop");

fn segment_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn matches(pattern: &str, route: &str) -> bool {
    let (p, r): (Vec<&str>, Vec<&str>) = (pattern.split('/').collect(), route.split('/').collect());
    p.len() == r.len() && p.iter().zip(&r).all(|(a, b)| if *a == "{id}" { segment_ok(b) } else { a == b })
}

/// Whether a client token may make this request.
pub fn allowed(method: &str, route: &str) -> bool {
    ALLOWED.iter().chain(std::iter::once(&STOP_CHAT)).any(|(m, pattern)| *m == method && matches(pattern, route))
}

/// The short code shown in the app's prompt and by the client that asked (`mcp pair`), so the
/// person can tell their own request from another one with the same name.
pub fn pairing_code(token: &str) -> String {
    sha256(token)[..6].to_ascii_uppercase()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Client {
    pub id: String,
    pub name: String,
    /// [`pairing_code`] of its token.
    pub code: String,
    pub kind: String,
    pub created: f64,
    pub approved: Option<f64>,
    /// The Open WebUI user id that approved it (the account the client acts as).
    pub user: Option<String>,
    pub last_used: Option<f64>,
    token_sha256: String,
}

impl Client {
    fn to_json(&self, with_hash: bool) -> Value {
        let mut v = json!({"id": self.id, "name": self.name, "code": self.code, "kind": self.kind, "created": self.created,
                           "approved": self.approved, "user": self.user, "last_used": self.last_used});
        if with_hash {
            v["token_sha256"] = json!(self.token_sha256);
        }
        v
    }

    fn from_json(v: &Value) -> Option<Client> {
        Some(Client {
            id: v.get("id")?.as_str()?.to_string(),
            name: v.get("name")?.as_str()?.to_string(),
            code: v.get("code").and_then(Value::as_str).unwrap_or("").to_string(),
            kind: v.get("kind").and_then(Value::as_str).unwrap_or("mcp").to_string(),
            created: v.get("created").and_then(Value::as_f64).unwrap_or(0.0),
            approved: v.get("approved").and_then(Value::as_f64),
            user: v.get("user").and_then(Value::as_str).map(str::to_string),
            last_used: v.get("last_used").and_then(Value::as_f64),
            token_sha256: v.get("token_sha256")?.as_str()?.to_string(),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Approved, with the login headers to act as (`None`: the app has not bound them since the
    /// host started; the person opens Earendel).
    Approved { id: String, user: String, auth: Option<Map<String, Value>> },
    Pending { id: String, name: String },
    Unknown,
}

pub struct Registry {
    file: Option<PathBuf>,
    clients: Mutex<Vec<Client>>,
    /// user id → the app's login headers (memory only).
    auth: Mutex<HashMap<String, Map<String, Value>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn sha256(text: &str) -> String {
    pycompat::text::sha256_hex(text.as_bytes())
}

fn random_hex() -> String {
    crate::resident_model::io::uuid4_hex()
}

/// A name a person can read in the approval prompt: printable, trimmed, at most 60 characters.
pub fn clean_name(name: &str) -> Option<String> {
    let cleaned: String = name.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(MAX_NAME).collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

impl Registry {
    /// A registry kept in `file` (`None`: memory only, for tests).
    pub fn open(file: Option<PathBuf>) -> Registry {
        let clients = file
            .as_deref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            .and_then(|v| v.get("clients").and_then(Value::as_array).cloned())
            .map(|list| list.iter().filter_map(Client::from_json).collect())
            .unwrap_or_default();
        Registry { file, clients: Mutex::new(clients), auth: Mutex::new(HashMap::new()) }
    }

    /// `<support>/external-clients.json`.
    pub fn for_support(support: &Path) -> Registry {
        Registry::open(Some(support.join(FILE_NAME)))
    }

    fn save(&self, clients: &[Client]) {
        let Some(file) = &self.file else { return };
        let body = json!({"version": 1, "clients": clients.iter().map(|c| c.to_json(true)).collect::<Vec<_>>()});
        let tmp = file.with_extension("json.tmp");
        let written = std::fs::write(&tmp, serde_json::to_vec_pretty(&body).unwrap_or_default()).and_then(|_| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
            std::fs::rename(&tmp, file)
        });
        if let Err(e) = written {
            eprintln!("[earendel-host] external clients not saved: {e}");
        }
    }

    /// A new pending client; returns its id and the token (shown once).
    pub fn request(&self, name: &str, kind: &str, now: f64) -> Option<(String, String)> {
        let name = clean_name(name)?;
        let kind = if kind == "acp" { "acp" } else { "mcp" };
        let id: String = random_hex().chars().take(12).collect();
        let token = format!("{TOKEN_PREFIX}{}{}", random_hex(), random_hex());
        let mut clients = lock(&self.clients);
        let pending: Vec<usize> = clients.iter().enumerate().filter(|(_, c)| c.approved.is_none()).map(|(i, _)| i).collect();
        if pending.len() >= MAX_PENDING {
            let oldest = pending[0];
            clients.remove(oldest);
        }
        clients.push(Client { id: id.clone(), name, code: pairing_code(&token), kind: kind.into(), created: now, approved: None, user: None, last_used: None, token_sha256: sha256(&token) });
        self.save(&clients);
        Some((id, token))
    }

    /// The person approved `id` from the app signed in as `user` with `auth`.
    pub fn approve(&self, id: &str, user: &str, auth: Map<String, Value>, now: f64) -> bool {
        if !self.approve_for(id, user, now) {
            return false;
        }
        self.bind(user, auth);
        true
    }

    /// `approve` with no login bound: the shell approved it for the local person (N12.25).
    pub fn approve_for(&self, id: &str, user: &str, now: f64) -> bool {
        let mut clients = lock(&self.clients);
        let Some(client) = clients.iter_mut().find(|c| c.id == id) else { return false };
        if client.user.as_deref().is_some_and(|u| u != user) {
            return false; // approved by another account: only that account manages it
        }
        client.approved = Some(now);
        client.user = Some(user.to_string());
        self.save(&clients);
        true
    }

    /// The app's current login for `user` (after a restart, or when it changes).
    pub fn bind(&self, user: &str, auth: Map<String, Value>) {
        lock(&self.auth).insert(user.to_string(), auth);
    }

    /// Binds `auth` for `user` only when one of its clients is approved (the app's poll).
    pub fn refresh(&self, user: &str, auth: Map<String, Value>) {
        let approved = lock(&self.clients).iter().any(|c| c.approved.is_some() && c.user.as_deref() == Some(user));
        if approved {
            self.bind(user, auth);
        }
    }

    /// Removes `id` if `user` may manage it (its approver, or anyone while it is pending).
    pub fn revoke(&self, id: &str, user: &str) -> bool {
        let mut clients = lock(&self.clients);
        let before = clients.len();
        clients.retain(|c| !(c.id == id && c.user.as_deref().is_none_or(|u| u == user)));
        let removed = clients.len() != before;
        if removed {
            self.save(&clients);
        }
        removed
    }

    pub fn verify(&self, token: &str, now: f64) -> Verdict {
        if !token.starts_with(TOKEN_PREFIX) {
            return Verdict::Unknown;
        }
        let hash = sha256(token);
        let mut clients = lock(&self.clients);
        let Some(client) = clients.iter_mut().find(|c| c.token_sha256 == hash) else { return Verdict::Unknown };
        match (client.approved, client.user.clone()) {
            (Some(_), Some(user)) => {
                client.last_used = Some(now);
                let id = client.id.clone();
                drop(clients);
                let auth = lock(&self.auth).get(&user).cloned();
                Verdict::Approved { id, user, auth }
            }
            _ => Verdict::Pending { id: client.id.clone(), name: client.name.clone() },
        }
    }

    /// What the app shows: pending requests (to everyone signed in) and this account's clients.
    pub fn list(&self, user: &str) -> Value {
        let clients = lock(&self.clients);
        let rows: Vec<Value> = clients
            .iter()
            .filter(|c| c.user.as_deref().is_none_or(|u| u == user))
            .map(|c| {
                let mut row = c.to_json(false);
                // A pending request named like a client already approved: the prompt warns.
                let twin = c.approved.is_none() && clients.iter().any(|o| o.approved.is_some() && o.name.eq_ignore_ascii_case(&c.name));
                row["same_name_approved"] = json!(twin);
                row
            })
            .collect();
        json!({"clients": rows})
    }
}

/// `/earendel/clients…` on the host. `app` is the signed-in caller (user id and login headers),
/// `None` for a request without a valid app login; only `request` works without one.
pub fn answer(reg: &Registry, method: &str, route: &str, body: &[u8], app: Option<(&str, &Map<String, Value>)>, now: f64) -> (u16, Value) {
    let body: Value = if body.is_empty() { json!({}) } else { serde_json::from_slice(body).unwrap_or(Value::Null) };
    let field = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match (method, route) {
        ("POST", "/earendel/clients/request") => match reg.request(&field("name"), &field("kind"), now) {
            Some((id, token)) => (201, json!({"client_id": id, "code": pairing_code(&token), "token": token, "state": "pending",
                                              "approve": tr("Apri Earendel e approva questo collegamento: lo chiede da sé, oppure menu Earendel › App collegate.")})),
            None => (400, json!({"reason": "name_required"})),
        },
        _ => {
            let Some((user, auth)) = app else { return (403, json!({"reason": "authentication_required"})) };
            reg.bind(user, auth.clone());
            match (method, route) {
                ("GET", "/earendel/clients") => (200, reg.list(user)),
                ("POST", "/earendel/clients/refresh") => (200, json!({"bound": true})),
                ("POST", "/earendel/clients/approve") => {
                    if reg.approve(&field("client_id"), user, auth.clone(), now) {
                        (200, json!({"approved": true}))
                    } else {
                        (404, json!({"reason": "unknown_client"}))
                    }
                }
                ("POST", "/earendel/clients/revoke") => {
                    if reg.revoke(&field("client_id"), user) {
                        (200, json!({"revoked": true}))
                    } else {
                        (404, json!({"reason": "unknown_client"}))
                    }
                }
                _ => (404, json!({})),
            }
        }
    }
}

/// `/earendel/clients…` from the Tauri shell with its key (N12.25): the local person `user`
/// manages its clients with no Open WebUI login; none is bound (the gateway serves them as the local
/// person, `gate`'s `local`).
pub fn answer_local(reg: &Registry, method: &str, route: &str, body: &[u8], user: &str, now: f64) -> (u16, Value) {
    let body: Value = if body.is_empty() { json!({}) } else { serde_json::from_slice(body).unwrap_or(Value::Null) };
    let id = body.get("client_id").and_then(Value::as_str).unwrap_or("");
    match (method, route) {
        ("GET", "/earendel/clients") => (200, reg.list(user)),
        ("POST", "/earendel/clients/approve") if reg.approve_for(id, user, now) => (200, json!({"approved": true})),
        ("POST", "/earendel/clients/revoke") if reg.revoke(id, user) => (200, json!({"revoked": true})),
        ("POST", "/earendel/clients/approve" | "/earendel/clients/revoke") => (404, json!({"reason": "unknown_client"})),
        _ => (404, json!({})),
    }
}

/// `GET /earendel/clients/self` with a client token: whether it is approved (and the app bound),
/// for a transport that checks before it serves (`mcp_http`) and for `mcp pair`.
/// `local`: the local person's id while the chat's session can serve their clients (N12.25).
pub fn self_state(reg: &Registry, token: &str, local: Option<&str>, now: f64) -> (u16, Value) {
    match reg.verify(token, now) {
        Verdict::Unknown => (401, json!({"state": "unknown"})),
        Verdict::Pending { name, .. } => (200, json!({"state": "pending", "name": name})),
        Verdict::Approved { auth: None, user, id } if local == Some(user.as_str()) => (200, json!({"state": "approved", "client_id": id})),
        Verdict::Approved { auth: None, .. } => (200, json!({"state": "app_signed_out"})),
        Verdict::Approved { id, .. } => (200, json!({"state": "approved", "client_id": id})),
    }
}

/// What the gateway does with a request that carries `Authorization: Bearer erc_…`.
#[derive(Debug, Clone, PartialEq)]
pub enum Gate {
    /// Forward with these headers (the client's token replaced by the app's login).
    Forward(Map<String, Value>),
    Refuse(u16, Value),
}

/// The token of `authorization` when it is a client token.
pub fn client_token(authorization: &str) -> Option<&str> {
    authorization.strip_prefix("Bearer ").map(str::trim).filter(|t| t.starts_with(TOKEN_PREFIX))
}

/// Gate one request: the token must be approved, the route allowed, and the app's login bound.
/// `local` is the local person (its id, and the chat's session headers): a client of theirs with no
/// login bound reaches the host's own routes as them (N12.25), never Open WebUI's.
pub fn gate(reg: &Registry, token: &str, method: &str, route: &str, headers: &Map<String, Value>, local: Option<(&str, &Map<String, Value>)>, now: f64) -> Gate {
    let signed_out = || Gate::Refuse(503, json!({"reason": "app_signed_out", "detail": tr("Apri Earendel: il collegamento riprende da solo.")}));
    match reg.verify(token, now) {
        Verdict::Unknown => Gate::Refuse(401, json!({"reason": "unknown_client"})),
        Verdict::Pending { name, .. } => Gate::Refuse(401, json!({"reason": "client_not_approved", "name": name,
                                                                  "detail": tr("Approva questo collegamento in Earendel: menu Earendel › App collegate.")})),
        Verdict::Approved { auth: None, user, .. } => {
            let Some((_, session)) = local.filter(|(id, _)| *id == user) else { return signed_out() };
            if !allowed(method, route) {
                return Gate::Refuse(403, json!({"reason": "route_not_allowed"}));
            }
            if !route.starts_with("/earendel/") {
                // Open WebUI's own routes: only with a login of Open WebUI, which the shell has none of.
                return Gate::Refuse(503, json!({"reason": "open_webui_login_required"}));
            }
            let mut forwarded: Map<String, Value> = headers.iter().filter(|(k, _)| !matches!(k.as_str(), "authorization" | "cookie")).map(|(k, v)| (k.clone(), v.clone())).collect();
            for (k, v) in session {
                forwarded.insert(k.clone(), v.clone());
            }
            Gate::Forward(forwarded)
        }
        Verdict::Approved { auth: Some(auth), .. } => {
            if !allowed(method, route) {
                return Gate::Refuse(403, json!({"reason": "route_not_allowed"}));
            }
            let mut forwarded: Map<String, Value> = headers.iter().filter(|(k, _)| !matches!(k.as_str(), "authorization" | "cookie")).map(|(k, v)| (k.clone(), v.clone())).collect();
            for (k, v) in auth {
                forwarded.insert(k, v);
            }
            Gate::Forward(forwarded)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(token: &str) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("authorization".into(), json!(format!("Bearer {token}")));
        m
    }

    #[test]
    fn a_token_works_only_after_the_person_approves_it_and_until_revoked() {
        let dir = std::env::temp_dir().join(format!("earendel-clients-{}", random_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        let reg = Registry::for_support(&dir);
        let (id, token) = reg.request("Claude Desktop", "mcp", 1.0).unwrap();
        assert!(token.starts_with(TOKEN_PREFIX) && token.len() == 4 + 64);
        assert!(matches!(reg.verify(&token, 2.0), Verdict::Pending { .. }));
        let headers = auth(&token);
        assert!(matches!(gate(&reg, &token, "GET", "/earendel/artifacts", &headers, None, 2.0), Gate::Refuse(401, _)));
        // The file keeps only the hash.
        let saved = std::fs::read_to_string(dir.join(FILE_NAME)).unwrap();
        assert!(!saved.contains(&token) && saved.contains(&sha256(&token)));
        assert!(reg.approve(&id, "u1", auth("app-jwt"), 3.0));
        match gate(&reg, &token, "GET", "/earendel/artifacts", &headers, None, 4.0) {
            Gate::Forward(h) => assert_eq!(h["authorization"], json!("Bearer app-jwt")),
            other => panic!("{other:?}"),
        }
        // Not every route: capabilities, verification and project controls stay app-only.
        for (m, r) in [("POST", "/earendel/capabilities/web_search"), ("POST", "/earendel/verification/start"), ("POST", "/earendel/projects/import"), ("POST", "/earendel/routines/delete"),
                       ("DELETE", "/api/v1/chats/c1"), ("POST", "/api/v1/chats/c1/share"), ("GET", "/api/v1/files/f1/content"), ("GET", "/api/v1/chats/../auths")] {
            assert!(matches!(gate(&reg, &token, m, r, &headers, None, 4.0), Gate::Refuse(403, _)), "{m} {r}");
        }
        // After a host restart the approval stays, the login must be bound again.
        let reopened = Registry::for_support(&dir);
        assert!(matches!(gate(&reopened, &token, "GET", "/earendel/artifacts", &headers, None, 5.0), Gate::Refuse(503, _)));
        reopened.refresh("u2", auth("other"));
        assert!(matches!(gate(&reopened, &token, "GET", "/earendel/artifacts", &headers, None, 5.0), Gate::Refuse(503, _)), "only the approver's login binds");
        reopened.refresh("u1", auth("app-jwt-2"));
        assert!(matches!(gate(&reopened, &token, "GET", "/earendel/artifacts", &headers, None, 5.0), Gate::Forward(_)));
        // Another account cannot revoke or take it over.
        assert!(!reopened.revoke(&id, "u2") && !reopened.approve(&id, "u2", auth("x"), 6.0));
        assert!(reopened.revoke(&id, "u1"));
        assert_eq!(reopened.verify(&token, 7.0), Verdict::Unknown);
        assert_eq!(reg.verify("not-a-client-token", 7.0), Verdict::Unknown);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// N12.25: the shell, with its key, approves a client for the local person (no Open WebUI
    /// login). Its calls to the host's own routes go as the local person, with the chat's session,
    /// also after a restart; Open WebUI's routes are not served without a login of Open WebUI.
    #[test]
    fn a_client_the_shell_approved_acts_as_the_local_person() {
        let reg = Registry::open(None);
        let (id, token) = reg.request("Zed", "acp", 1.0).unwrap();
        let headers = auth(&token);
        let session = auth("chat-session-token");
        let local = Some(("me", &session));
        let body = format!(r#"{{"client_id":"{id}"}}"#);
        assert_eq!(answer_local(&reg, "POST", "/earendel/clients/approve", body.as_bytes(), "me", 2.0), (200, json!({"approved": true})));
        match gate(&reg, &token, "GET", "/earendel/artifacts", &headers, local, 3.0) {
            Gate::Forward(h) => assert_eq!(h["authorization"], json!("Bearer chat-session-token")),
            other => panic!("{other:?}"),
        }
        match gate(&reg, &token, "POST", "/api/chat/completions", &headers, local, 3.0) {
            Gate::Refuse(503, why) => assert_eq!(why["reason"], json!("open_webui_login_required"), "Open WebUI's routes need its login"),
            other => panic!("{other:?}"),
        }
        // A transport that asks before it serves (mcp_http, `mcp pair`) hears it is approved.
        assert_eq!(self_state(&reg, &token, Some("me"), 3.0).1["state"], json!("approved"));
        assert_eq!(self_state(&reg, &token, None, 3.0).1["state"], json!("app_signed_out"));
        assert!(matches!(gate(&reg, &token, "POST", "/earendel/capabilities/x", &headers, local, 3.0), Gate::Refuse(403, _)));
        assert!(matches!(gate(&reg, &token, "GET", "/earendel/artifacts", &headers, Some(("someone-else", &session)), 3.0), Gate::Refuse(503, _)));
        assert!(matches!(gate(&reg, &token, "GET", "/earendel/artifacts", &headers, None, 3.0), Gate::Refuse(503, _)));
        // The Swift app's own login, when it binds one, is used as before.
        reg.refresh("me", auth("app-jwt"));
        match gate(&reg, &token, "POST", "/api/chat/completions", &headers, local, 4.0) {
            Gate::Forward(h) => assert_eq!(h["authorization"], json!("Bearer app-jwt")),
            other => panic!("{other:?}"),
        }
        let (code, listed) = answer_local(&reg, "GET", "/earendel/clients", b"", "me", 5.0);
        assert_eq!((code, listed["clients"][0]["name"].clone()), (200, json!("Zed")));
        assert_eq!(answer_local(&reg, "POST", "/earendel/clients/revoke", body.as_bytes(), "me", 6.0).0, 200);
        assert_eq!(reg.verify(&token, 7.0), Verdict::Unknown);
        assert_eq!(answer_local(&reg, "POST", "/earendel/clients/approve", body.as_bytes(), "me", 8.0).0, 404);
    }

    #[test]
    fn host_routes_need_the_app_login_except_the_request() {
        let reg = Registry::open(None);
        let (code, created) = answer(&reg, "POST", "/earendel/clients/request", br#"{"name":"Cursor\u0007","kind":"mcp"}"#, None, 1.0);
        assert_eq!(code, 201);
        let id = created["client_id"].as_str().unwrap().to_string();
        assert_eq!(answer(&reg, "POST", "/earendel/clients/request", br#"{"name":"   "}"#, None, 1.0).0, 400);
        assert_eq!(answer(&reg, "POST", "/earendel/clients/approve", format!(r#"{{"client_id":"{id}"}}"#).as_bytes(), None, 2.0).0, 403);
        let login = auth("jwt");
        let (code, listed) = answer(&reg, "GET", "/earendel/clients", b"", Some(("u1", &login)), 2.0);
        assert_eq!(code, 200);
        assert_eq!(listed["clients"][0]["name"], json!("Cursor"));
        assert!(listed["clients"][0].get("token_sha256").is_none());
        assert_eq!(answer(&reg, "POST", "/earendel/clients/approve", format!(r#"{{"client_id":"{id}"}}"#).as_bytes(), Some(("u1", &login)), 3.0).0, 200);
        assert_eq!(answer(&reg, "POST", "/earendel/clients/approve", br#"{"client_id":"nope"}"#, Some(("u1", &login)), 3.0).0, 404);
        let token = created["token"].as_str().unwrap();
        assert_eq!(self_state(&reg, token, None, 3.5).1["state"], json!("approved"));
        assert_eq!(answer(&reg, "POST", "/earendel/clients/revoke", format!(r#"{{"client_id":"{id}"}}"#).as_bytes(), Some(("u1", &login)), 4.0).0, 200);
        assert_eq!(self_state(&reg, token, None, 5.0), (401, json!({"state": "unknown"})));
    }

    #[test]
    fn pending_requests_are_capped_oldest_first() {
        let reg = Registry::open(None);
        let first = reg.request("a", "mcp", 0.0).unwrap().1;
        for i in 0..MAX_PENDING {
            reg.request(&format!("c{i}"), "acp", i as f64).unwrap();
        }
        assert_eq!(reg.verify(&first, 1.0), Verdict::Unknown);
        assert_eq!(lock(&reg.clients).len(), MAX_PENDING);
        assert!(allowed("POST", "/earendel/routines/run") && !allowed("POST", "/earendel/routines/create"));
        assert!(allowed("POST", "/api/tasks/chat/c1/stop") && !allowed("GET", "/earendel/clients"));
        assert!(allowed("GET", "/api/v1/chats/c-1") && !allowed("GET", "/api/v1/chats/") && !allowed("GET", "/api/v1/chats/a/b"));
        assert!(allowed("POST", "/api/v1/files/") && !allowed("POST", "/api/v1/files/f1/process"));
        assert_eq!(pairing_code("erc_x").len(), 6);
    }
}
