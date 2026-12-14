//! The web chat's page (chat-protocol.md §2.1, contract 1.1.0). The host serves it at
//! `/earendel/chat/` without a token; the session cookie comes from a one-time ticket that the shell
//! asks for with the bearer header and whose address the web view opens. After the host's `303` the
//! page, the API, previews, media and downloads share one origin and the cookie: the shell handles no
//! other token.

use crate::http::{self, Endpoint, Request};
use std::path::Path;

pub const UI_PATH: &str = "/earendel/chat/";
pub const TICKET_PATH: &str = "/earendel/chat/v1/session/ticket";
const OPEN_PREFIX: &str = "/earendel/chat/v1/session/open?";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    /// The address to load: the ticket's, valid once and for 60 s, so asked right before loading.
    Open(String),
    /// No chat page from this host (none built, an older host, no token yet): the shell's placeholder.
    NotServed { why: String },
    /// The host did not answer at all (refused, timed out): not a host without a page. Opening the
    /// chat shows the placeholder for it too; a reload after a restart counts it as a failed load.
    Down { why: String },
}

/// The address that opens the chat, optionally on one of its own pages (`/earendel/chat/c/<id>`).
pub fn address(endpoint: Endpoint, support: &Path, to: Option<&str>) -> Page {
    let not = |why: String| Page::NotServed { why };
    match http::send(endpoint, &Request::get(UI_PATH, None)) {
        Ok(r) if r.status == 200 => {}
        Ok(r) => return not(format!("the host serves no chat page ({})", r.status)),
        Err(e) => return Page::Down { why: format!("the host did not answer ({e:?})") },
    }
    let Some(token) = crate::token::read(support) else {
        return not("no session token yet".into());
    };
    let reply = match http::send(endpoint, &Request::post(TICKET_PATH, Some(&token), b"{}")) {
        Ok(r) if r.status == 200 => r,
        Ok(r) => return not(format!("the host made no ticket ({}): older than contract 1.1.0", r.status)),
        Err(e) => return Page::Down { why: format!("the ticket request failed ({e:?})") },
    };
    let path = reply.json().and_then(|j| j["path"].as_str().map(str::to_string)).unwrap_or_default();
    if !path.starts_with(OPEN_PREFIX) {
        return not("the ticket's address is not the host's open route".into());
    }
    let mut url = format!("{}{path}", endpoint.origin());
    if let Some(to) = to.filter(|t| is_page_path(t)) {
        url.push_str("&to=");
        url.push_str(to);
    }
    Page::Open(url)
}

/// A path of the chat's own pages, with nothing that would need escaping in a query.
fn is_page_path(to: &str) -> bool {
    to.starts_with(UI_PATH) && to.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-_.".contains(&b))
}
