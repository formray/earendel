//! The chat's own page (contract §2.1): the built web chat served at `/earendel/chat/` from the
//! host's origin, so every preview, media `Range` request and Download is a plain URL carrying the
//! session cookie; and the one-time ticket that puts the cookie in a browser.
//!
//! Loading the page never hands out the session: anything on this Mac can connect to loopback
//! (another account included) and send any header, while only the person's own processes can read
//! the 0600 token file. So the cookie comes only from a ticket a bearer call made: the shell (or a
//! person with `curl`) asks for one and opens its address; the ticket works once, for a minute,
//! and only under the chat's own host names.

use crate::api::{Body, Reply, Request, BASE, COOKIE};
use crate::service::ChatService;
use crate::store::{hex, random_bytes};
use std::path::Path;
use std::time::Instant;

/// Where the page lives.
pub const PAGE: &str = "/earendel/chat/";

/// The cookie for the session (§2): `HttpOnly`, `SameSite=Strict`, sent to the page and the API.
pub fn session_cookie(token: &str) -> String {
    format!("{COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/earendel/")
}

/// The `Host` header names one of the chat's own host names (absent: not a browser, accepted).
pub fn host_ok(svc: &ChatService, req: &Request) -> bool {
    match req.header("Host") {
        None => true,
        Some(h) => svc.0.config.host_names().iter().any(|n| n.eq_ignore_ascii_case(h.trim())),
    }
}

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl ChatService {
    /// A new one-time ticket (`POST /session/ticket`).
    pub fn new_ticket(&self) -> String {
        let ticket = hex(&random_bytes(32));
        let ttl = self.0.config.ticket_ttl;
        let mut tickets = lock(&self.0.tickets);
        tickets.retain(|(_, made)| made.elapsed() < ttl);
        tickets.push((ticket.clone(), Instant::now()));
        ticket
    }

    /// Takes `ticket` if it is live: true once.
    fn take_ticket(&self, ticket: &str) -> bool {
        let ttl = self.0.config.ticket_ttl;
        let mut tickets = lock(&self.0.tickets);
        tickets.retain(|(_, made)| made.elapsed() < ttl);
        match tickets.iter().position(|(t, _)| crate::token::same(t, ticket)) {
            Some(i) => {
                tickets.remove(i);
                true
            }
            None => false,
        }
    }

    /// `GET /session/open?ticket=…[&to=…]`: the cookie, then the page (`to`, a page of the chat).
    pub(crate) fn open_session(&self, req: &Request, ticket: Option<&str>, to: Option<&str>) -> Reply {
        if !host_ok(self, req) {
            return Reply::error(403, "forbidden", "this host name may not open the chat");
        }
        if !ticket.is_some_and(|t| self.take_ticket(t)) {
            return Reply::error(401, "unauthorized", "this ticket is not valid: ask the app for a new one");
        }
        let landing = to.filter(|t| landing_ok(t)).unwrap_or(PAGE);
        Reply::empty(303)
            .header("Location", landing)
            .header("Set-Cookie", session_cookie(&self.token()))
            .header("Referrer-Policy", "no-referrer")
    }

    /// A request for the page or one of its files (no token: the files are the app's own code).
    pub(crate) fn page(&self, req: &Request, path: &str) -> Reply {
        if path == "/earendel/chat" {
            return Reply::empty(308).header("Location", PAGE);
        }
        if req.method != "GET" && req.method != "HEAD" {
            return Reply::error(405, "invalid", "the page is only read");
        }
        let Some(dir) = &self.0.config.ui_dir else {
            return Reply::error(404, "not_found", "this host has no built chat page");
        };
        let Some(rel) = path.strip_prefix(PAGE) else {
            return Reply::error(404, "not_found", "no such page");
        };
        let Some(parts) = clean(rel) else {
            return Reply::error(400, "invalid", "not a path of the page");
        };
        let file = parts.iter().fold(dir.clone(), |p, s| p.join(s));
        let last = parts.last().map(String::as_str).unwrap_or("");
        let (file, is_index) = if !parts.is_empty() && inside(dir, &file) && file.is_file() {
            (file, false)
        } else if !last.contains('.') {
            // The app's own routes (`/earendel/chat/c/<id>`): its page.
            (dir.join("index.html"), true)
        } else {
            return Reply::error(404, "not_found", "no such file in the page");
        };
        let Ok(bytes) = std::fs::read(&file) else {
            return Reply::error(404, "not_found", "this host has no built chat page");
        };
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let cache = if !is_index && parts.first().is_some_and(|p| p == "assets") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        Reply {
            status: 200,
            headers: vec![
                ("Content-Type".into(), media_type(name).into()),
                ("Cache-Control".into(), cache.into()),
                ("X-Content-Type-Options".into(), "nosniff".into()),
                ("Content-Security-Policy".into(), "frame-ancestors 'none'".into()),
                ("Referrer-Policy".into(), "no-referrer".into()),
            ],
            body: Body::Bytes(if req.method == "HEAD" { vec![] } else { bytes }),
        }
    }
}

/// The path's segments, decoded, or None when one could leave the folder or is empty mid-path.
fn clean(rel: &str) -> Option<Vec<String>> {
    if rel.is_empty() {
        return Some(vec![]);
    }
    let rel = rel.strip_suffix('/').unwrap_or(rel);
    let mut out = Vec::new();
    for raw in rel.split('/') {
        let seg = crate::attachments::percent_decode(raw);
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(['/', '\\', '\0']) {
            return None;
        }
        out.push(seg);
    }
    Some(out)
}

/// `file` is inside `dir` once links are followed.
fn inside(dir: &Path, file: &Path) -> bool {
    match (dir.canonicalize(), file.canonicalize()) {
        (Ok(d), Ok(f)) => f.starts_with(d),
        _ => false,
    }
}

/// A landing page after the ticket: a path of the chat's page, nothing else.
fn landing_ok(to: &str) -> bool {
    to.starts_with(PAGE) && !to.starts_with(&format!("{BASE}/")) && !to.contains("//") && !to.contains("..") && !to.contains(['\\', '\r', '\n'])
}

fn media_type(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
