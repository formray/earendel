//! `/earendel/chat/v1`: authentication, routes and the event stream (contract §2, §4, §5). Not
//! tied to a server: the host's own HTTP loop (and `http::serve` in tests) hands a [`Request`] and
//! writes the [`Reply`].

mod project_actions;
use project_actions::Action as ProjectAction;
use crate::attachments;
use crate::documents;
use crate::model::*;
use crate::service::{error_body, ChatService};
use crate::store::{self, StoreError, APP};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};

pub const BASE: &str = "/earendel/chat/v1";
pub const COOKIE: &str = "earendel_chat";
pub const KEEP_ALIVE: Duration = Duration::from_secs(2);
/// A comment this soon after the last event (6a, WebKit): a page's fetch reader holds the last chunk
/// until another write arrives, so a lone event (a Stop's `turn.finished`) would wait for the next.
pub const RELEASE: Duration = Duration::from_millis(250);

pub struct Request {
    pub method: String,
    /// Path and query as received (`/earendel/chat/v1/...?...`).
    pub target: String,
    /// Header names in any case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub enum Body {
    Bytes(Vec<u8>),
    /// Chunks to write as they come (the stream); ends when the sender closes.
    Stream(mpsc::Receiver<Vec<u8>>),
}

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

impl Reply {
    pub fn json<T: Serialize>(status: u16, value: &T) -> Reply {
        let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
        Reply {
            status,
            headers: vec![
                (
                    "Content-Type".into(),
                    "application/json; charset=utf-8".into(),
                ),
                ("Cache-Control".into(), "no-store".into()),
            ],
            body: Body::Bytes(body),
        }
    }

    pub fn empty(status: u16) -> Reply {
        Reply {
            status,
            headers: vec![("Cache-Control".into(), "no-store".into())],
            body: Body::Bytes(vec![]),
        }
    }

    pub fn error(status: u16, code: &str, message: &str) -> Reply {
        Reply::json(status, &error_body(code, message))
    }

    pub fn header(mut self, name: &str, value: impl Into<String>) -> Reply {
        self.headers.push((name.into(), value.into()));
        self
    }
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        416 => "Range Not Satisfiable",
        423 => "Locked",
        428 => "Precondition Required",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

pub(crate) fn from_store(e: StoreError) -> Reply {
    let status = match e.code {
        "not_found" => 404,
        "unavailable" => 503,
        "no_project" | "project_changed" | "conflict" => 409,
        "invalid" => 400,
        "id_reused" => 409,
        "busy" => 409,
        // The memory's refusals of a `memory` card (1.47.1), as its own route answers them.
        "full" | "too_many_pending" => 409,
        "too_long" | "empty" => 400,
        "too_large" => 413,
        _ => 500,
    };
    Reply::error(status, e.code, &e.message)
}

/// Whether `target` belongs to the chat.
/// The API under [`BASE`] and the page under `/earendel/chat/` (§2.1).
pub fn is_chat(target: &str) -> bool {
    target == "/earendel/chat"
        || target.starts_with("/earendel/chat/")
        || target.starts_with("/earendel/chat?")
}

fn is_api(path: &str) -> bool {
    path == BASE || path.starts_with(&format!("{BASE}/"))
}

fn query(target: &str) -> Vec<(String, String)> {
    let Some((_, q)) = target.split_once('?') else {
        return vec![];
    };
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (
                attachments::percent_decode(&k.replace('+', " ")),
                attachments::percent_decode(&v.replace('+', " ")),
            )
        })
        .collect()
}

struct Q(Vec<(String, String)>);

impl Q {
    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    fn bool(&self, name: &str) -> Option<bool> {
        self.get(name).and_then(|v| match v {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        })
    }
    fn int(&self, name: &str) -> Option<i64> {
        self.get(name).and_then(|v| v.parse().ok())
    }
}

fn parse<T: DeserializeOwned + Default>(body: &[u8]) -> Result<T, Reply> {
    if body.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(T::default());
    }
    serde_json::from_slice(body)
        .map_err(|e| Reply::error(400, "invalid", &format!("the body is not valid: {e}")))
}

/// A Controls patch that names what it got wrong (`error.field`, 1.33.0; the variables 1.34.0); the typed parse that follows
/// refuses everything else as before.
fn controls_refusal(body: &[u8], person: bool) -> Result<(), Reply> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else { return Ok(()) };
    match crate::controls::patch_refusal(&v, person) {
        Some((field, message)) => Err(Reply::json(400, &serde_json::json!({"error": {"code": "invalid", "message": message, "field": field}}))),
        None => Ok(()),
    }
}

fn parse_required<T: DeserializeOwned>(body: &[u8]) -> Result<T, Reply> {
    serde_json::from_slice(body)
        .map_err(|e| Reply::error(400, "invalid", &format!("the body is not valid: {e}")))
}

macro_rules! tri {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(r) => return r,
        }
    };
}

macro_rules! st {
    ($e:expr) => {
        match $e {
            Ok(v) => v,
            Err(e) => return from_store(e),
        }
    };
}

impl ChatService {
    /// Checks the origin (§2) and the token: None when the request may go on.
    /// Whether `req` carries the chat's session by the API's own rules (§2): the host's other
    /// `/earendel/` routes take it as the local person (§2.2), with no other login.
    /// Whether a page at `origin` may call the chat (and, with its bearer, the host's own routes).
    pub fn allows_origin(&self, origin: &str) -> bool {
        self.0.config.origins.iter().any(|o| o == origin)
    }

    pub fn admits(&self, req: &Request) -> bool {
        self.refuse(req).is_none()
    }

    fn refuse(&self, req: &Request) -> Option<Reply> {
        if let Some(origin) = req.header("Origin") {
            if !self.0.config.origins.iter().any(|o| o == origin) {
                return Some(Reply::error(
                    403,
                    "forbidden",
                    "this origin may not use the chat",
                ));
            }
        }
        let token = self.token();
        let bearer = req
            .header("Authorization")
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim);
        // Every `earendel_chat` the browser sends: one of an earlier path may come first.
        let cookie_ok = req.header("Cookie").is_some_and(|c| {
            c.split(';')
                .filter_map(|p| p.trim().split_once('='))
                .any(|(k, v)| k == COOKIE && crate::token::same(v.trim(), &token))
        });
        if bearer.is_some_and(|b| crate::token::same(b, &token)) {
            return None;
        }
        if cookie_ok {
            // The cookie only under the chat's own host names (§2.1: a DNS-rebinding page).
            return (!crate::page::host_ok(self, req))
                .then(|| Reply::error(403, "forbidden", "this host name may not use the chat"));
        }
        Some(Reply::error(401, "unauthorized", "a valid session token is required"))
    }

    pub async fn handle(&self, req: Request) -> Reply {
        let origin = req
            .header("Origin")
            .filter(|o| self.0.config.origins.iter().any(|a| a == o))
            .map(str::to_string);
        let reply = if req.method == "OPTIONS" {
            // The shell's web view (`tauri://localhost`) is another origin: its preflight carries
            // no token and is answered before the token check, only for allowed origins.
            match &origin {
                Some(_) => Reply::empty(204)
                    .header("Access-Control-Allow-Methods", "GET, POST, PUT, PATCH, DELETE, OPTIONS")
                    .header("Access-Control-Allow-Headers", "Authorization, Content-Type, Last-Event-ID, Range, If-Match, If-None-Match, X-Name, X-Conversation-Id, X-Client-Request-Id")
                    .header("Access-Control-Max-Age", "600"),
                None => Reply::error(403, "forbidden", "this origin may not use the chat"),
            }
        } else {
            self.route(req).await
        };
        match origin {
            Some(o) => reply
                .header("Access-Control-Allow-Origin", o)
                .header("Vary", "Origin")
                .header(
                    "Access-Control-Expose-Headers",
                    "Content-Disposition, Content-Range, Content-Length, ETag",
                ),
            None => reply,
        }
    }

    async fn route(&self, req: Request) -> Reply {
        let path = req.target.split('?').next().unwrap_or("");
        // The page and the ticket's address need no token (§2.1).
        if !is_api(path) {
            return self.page(&req, path);
        }
        if path == format!("{BASE}/session/open") {
            if req.method != "GET" {
                return Reply::error(405, "invalid", "method not allowed here");
            }
            let q = Q(query(&req.target));
            return self.open_session(&req, q.get("ticket"), q.get("to"));
        }
        if let Some(refused) = self.refuse(&req) {
            return refused;
        }
        let rest = path.strip_prefix(BASE).unwrap_or("").trim_matches('/');
        // A temporary chat's id as a client may encode it (`temporary%3A…`) is the same id (1.39.0).
        let named: Vec<String> = if rest.is_empty() {
            vec![]
        } else {
            rest.split('/')
                .map(|seg| match seg.get(..12) {
                    Some(head) if head.eq_ignore_ascii_case("temporary%3A") => format!("{TEMPORARY}{}", &seg[12..]),
                    _ => seg.to_string(),
                })
                .collect()
        };
        let segments: Vec<&str> = named.iter().map(String::as_str).collect();
        let q = Q(query(&req.target));
        let m = req.method.as_str();
        let body = &req.body;
        match (m, segments.as_slice()) {
            // The import of a 0.5 install's chats (1.51.0, §9): running, or how it ended; null if none.
            ("GET", ["import"]) => Reply::json(200, &serde_json::json!({"import": self.import_status()})),
            ("GET", ["system"]) => {
                let (ready, reasons) = (self.0.config.readiness)();
                Reply::json(
                    200,
                    &SystemInfo {
                        protocol: PROTOCOL.into(),
                        host_version: self.0.config.host_version.clone(),
                        ready,
                        reasons,
                        voice: self.0.config.voice.as_ref().map(|f| f()).unwrap_or_default(),
                    },
                )
            }
            ("POST", ["session"]) => {
                if req.header("Authorization").is_none() {
                    return Reply::error(
                        401,
                        "unauthorized",
                        "POST /session needs the bearer header",
                    );
                }
                Reply::empty(204).header("Set-Cookie", crate::page::session_cookie(&self.token()))
            }
            ("POST", ["session", "ticket"]) => {
                // Only the bearer: a page holding the cookie cannot make itself another session.
                if req.header("Authorization").is_none() {
                    return Reply::error(
                        401,
                        "unauthorized",
                        "POST /session/ticket needs the bearer header",
                    );
                }
                let ticket = self.new_ticket();
                Reply::json(
                    200,
                    &SessionTicket {
                        path: format!("{BASE}/session/open?ticket={ticket}"),
                        ticket,
                        expires_in_ms: self.0.config.ticket_ttl.as_millis() as i64,
                    },
                )
            }
            ("POST", ["session", "rotate"]) => {
                st!(self.rotate_token());
                Reply::empty(204).header("Set-Cookie", crate::page::session_cookie(&self.token()))
            }
            ("GET", ["conversations"]) => {
                let list = st!(self.list_conversations(
                    q.bool("archived"),
                    q.bool("pinned"),
                    q.get("folder"),
                    q.get("q"),
                    q.int("limit").unwrap_or(50),
                    q.int("before")
                ));
                Reply::json(200, &list)
            }
            ("POST", ["conversations"]) => {
                let cmd: CreateConversation = tri!(parse(body));
                let (status, conv) = st!(self.create_conversation(cmd));
                Reply::json(status, &conv)
            }
            ("GET", ["conversations", id]) => Reply::json(200, &st!(self.snapshot(id))),
            ("PATCH", ["conversations", id]) => {
                tri!(controls_refusal(body, false));
                let cmd: PatchConversation = tri!(parse(body));
                Reply::json(200, &st!(self.patch_conversation(id, cmd)))
            }
            ("DELETE", ["conversations", id]) => {
                st!(self.delete_conversation(id));
                Reply::empty(204)
            }
            ("POST", ["conversations", id, "messages"]) => {
                let cmd: SendMessage = tri!(parse_required(body));
                let (status, value) = st!(self.send(id, cmd, body));
                Reply::json(status, &value)
            }
            ("POST", ["conversations", id, "stop"]) => {
                let _: StopRequest = tri!(parse(body));
                Reply::json(202, &st!(self.stop(id)))
            }
            ("POST", ["messages", id, "edit"]) => {
                let cmd: EditMessage = tri!(parse_required(body));
                let (status, value) = st!(self.edit(id, cmd, body));
                Reply::json(status, &value)
            }
            ("POST", ["messages", id, "regenerate"]) => {
                let cmd: Regenerate = tri!(parse_required(body));
                let (status, value) = st!(self.regenerate(id, cmd, body));
                Reply::json(status, &value)
            }
            ("POST", ["messages", id, "continue"]) => {
                let cmd: ContinueAnswer = tri!(parse(body));
                Reply::json(202, &st!(self.continue_answer(id, cmd)))
            }
            ("PATCH", ["messages", id]) => {
                let cmd: EditAnswer = tri!(parse_required(body));
                let (status, value) = st!(self.edit_answer(id, cmd, body));
                Reply::json(status, &value)
            }
            ("POST", ["messages", id, "feedback"]) => {
                let cmd: RateAnswer = tri!(parse_required(body));
                Reply::json(200, &st!(self.rate(id, cmd)))
            }
            ("POST", ["conversations", id, "save"]) => {
                let cmd: SaveConversation = if body.is_empty() { SaveConversation::default() } else { tri!(parse_required(body)) };
                let (status, conv) = st!(self.save_temporary(id, cmd, body));
                Reply::json(status, &conv)
            }
            ("POST", ["conversations", id, "fork"]) => {
                let cmd: ForkConversation = tri!(parse_required(body));
                let (status, conv) = st!(self.fork(id, cmd, body));
                Reply::json(status, &conv)
            }
            ("POST", ["voice", "speak"]) => {
                let cmd: SpeakRequest = tri!(parse_required(body));
                self.speak(cmd).await
            }
            ("POST", ["voice", "transcribe"]) => {
                let media = req.header("Content-Type").unwrap_or("application/octet-stream").to_string();
                self.transcribe(body.to_vec(), media, q.get("language").map(str::to_string)).await
            }
            ("POST", ["voice", "log"]) => self.voice_log(body),
            ("GET", ["conversations", id, "variable-fields"]) => Reply::json(200, &st!(self.variable_fields(id))),
            ("GET", ["variable-fields"]) => Reply::json(200, &st!(self.new_chat_variable_fields(q.get("model")))),
            ("GET", ["prompts"]) => self.from_open_webui(|w| crate::composer::prompts(w)).await,
            ("GET", ["skills"]) => {
                let typed = q.get("q").map(str::to_string);
                self.from_open_webui(move |w| crate::composer::skills(w, typed.as_deref())).await
            }
            ("GET", ["knowledge"]) => {
                let typed = q.get("q").map(str::to_string);
                self.from_open_webui(move |w| crate::composer::knowledge(w, typed.as_deref())).await
            }
            ("GET", ["conversations", id, "export"]) => {
                self.export(id, q.get("format").unwrap_or("json"))
            }
            ("GET", ["conversations", id, "stream"]) => {
                st!(self.store_of(id).read(|c| store::get_conversation(c, id)));
                self.stream(id, after(&req, &q))
            }
            ("GET", ["stream"]) => self.stream(APP, after(&req, &q)),
            ("POST", ["attachments"]) => {
                let name = attachments::percent_decode(req.header("X-Name").unwrap_or("file"));
                let media = req
                    .header("Content-Type")
                    .unwrap_or("application/octet-stream")
                    .to_string();
                let (status, a) = st!(attachments::upload(
                    self,
                    &name,
                    &media,
                    body,
                    AttachmentSource::Upload,
                    req.header("X-Conversation-Id"),
                    None,
                    req.header("X-Client-Request-Id")
                ));
                Reply::json(status, &a)
            }
            ("POST", ["attachments", "url"]) => {
                let cmd: UrlAttachment = tri!(parse_required(body));
                self.fetch_attachment(cmd).await
            }
            ("GET", ["attachments", id]) => Reply::json(
                200,
                &st!(self.store_of_row("attachments", id).read(|c| store::get_attachment(c, id))),
            ),
            ("GET", ["attachments", id, "content"]) => {
                self.content(id, q.get("download") == Some("1"), req.header("Range"), req.header("If-None-Match"))
            }
            ("GET", ["documents", "search"]) => {
                let svc = self.clone();
                let text = q.get("q").unwrap_or("").to_string();
                let conversation = q.get("conversation").map(str::to_string);
                let limit = q.int("limit").unwrap_or(8) as usize;
                let found = tokio::task::spawn_blocking(move || {
                    documents::search(&svc, &text, conversation.as_deref(), limit)
                })
                .await;
                match found {
                    Ok(r) => Reply::json(200, &st!(r)),
                    Err(e) => Reply::error(500, "storage", &e.to_string()),
                }
            }
            ("GET", ["search"]) => Reply::json(
                200,
                &st!(documents::search_chats(
                    self,
                    q.get("q").unwrap_or(""),
                    q.int("limit").unwrap_or(20) as usize
                )),
            ),
            ("GET", ["folders"]) => Reply::json(
                200,
                &FolderList {
                    folders: st!(self.store().read(store::folders)),
                },
            ),
            ("POST", ["folders"]) => {
                let cmd: FolderInput = tri!(parse_required(body));
                let (status, f) = st!(self.create_folder(cmd));
                Reply::json(status, &f)
            }
            ("PATCH", ["folders", id]) => {
                let cmd: FolderInput = tri!(parse(body));
                Reply::json(200, &st!(self.patch_folder(id, cmd)))
            }
            ("DELETE", ["folders", id]) => {
                st!(self.delete_folder(id));
                Reply::empty(204)
            }
            ("GET", ["jobs"]) => {
                let running = q.bool("running").unwrap_or(false);
                let jobs_store = q.get("conversation").map_or(self.store(), |c| self.store_of(c));
                let mut jobs = st!(jobs_store.read(|c| store::jobs_where(
                    c,
                    q.get("conversation"),
                    running
                )));
                if let Some(project) = q.get("project") {
                    jobs.retain(|j| j.project == project);
                }
                if let Some(client) = q.get("client_id") {
                    let mine = st!(jobs_store.read(|c| jobs_of_client(c, client)));
                    jobs.retain(|j| mine.contains(&j.message_id));
                }
                Reply::json(200, &JobList { jobs })
            }
            ("GET", ["turns"]) => {
                let list = st!(self.store().read(|c| Ok(TurnList { turns: store::running_turns(c)?, seq: store::seq_of(c, store::APP)? })));
                Reply::json(200, &list)
            }
            ("GET", ["jobs", id, "restart"]) => Reply::json(200, &st!(self.restart_permission(id, None))),
            ("POST", ["jobs", id, "restart"]) => {
                #[derive(serde::Deserialize)]
                struct Permission { enabled: bool }
                let cmd: Permission = tri!(parse_required(body));
                Reply::json(200, &st!(self.restart_permission(id, Some(cmd.enabled))))
            }
            ("GET", ["jobs", id, "commands"]) => self.job_commands(id, None),
            ("GET", ["jobs", id, "review"]) => self.job_undo_route(crate::workspace::undo::Ask::Review, id, body),
            ("POST", ["jobs", id, "undo"]) => self.job_undo_route(crate::workspace::undo::Ask::Undo, id, body),
            ("POST", ["jobs", id, "redo"]) => self.job_undo_route(crate::workspace::undo::Ask::Redo, id, body),
            ("GET", ["jobs", id, "commands", output, "output"]) => self.job_commands(id, Some((output, q.int("tail")))),
            ("GET", ["jobs", id]) => {
                Reply::json(200, &st!(self.store_of_row("jobs", id).read(|c| store::get_job(c, id))))
            }
            ("GET", ["approvals"]) => {
                // pending (the default), answered, expired, withdrawn or all; one conversation's
                // when asked (a reload draws its answered cards again, §4.2).
                let status = match q.get("status").unwrap_or("pending") {
                    "all" => None,
                    s @ ("pending" | "answered" | "expired" | "withdrawn") => Some(s),
                    _ => {
                        return Reply::error(
                            400,
                            "invalid",
                            "status is pending, answered, expired, withdrawn or all",
                        )
                    }
                };
                let conversation = q.get("conversation");
                Reply::json(
                    200,
                    &ApprovalList {
                        approvals: st!(conversation
                            .map_or(self.store(), |c| self.store_of(c))
                            .read(|c| store::approvals_with(c, conversation, status))),
                    },
                )
            }
            ("POST", ["approvals", id]) => {
                let cmd: AnswerApproval = tri!(parse_required(body));
                Reply::json(200, &st!(self.answer(id, cmd)))
            }
            ("GET", ["models"]) => Reply::json(200, &self.models()),
            ("GET", ["tools"]) => Reply::json(200, &self.tools()),
            ("POST", ["models", "download"]) => {
                let cmd: ModelDownload = tri!(parse_required(body));
                if cmd.model.trim().is_empty() {
                    return Reply::error(400, "invalid", "name the model");
                }
                let Some(download) = &self.0.config.download_model else {
                    return Reply::error(503, "unavailable", "this host does not download models");
                };
                match download(&cmd.model) {
                    Ok(answer) => {
                        let _ = self.models_changed();
                        let mut out = serde_json::json!({"model": cmd.model});
                        if let (Some(o), Some(a)) = (out.as_object_mut(), answer.as_object()) {
                            for (k, v) in a {
                                o.entry(k.clone()).or_insert_with(|| v.clone());
                            }
                        }
                        Reply::json(200, &out)
                    }
                    Err((status, reason)) => match status {
                        400 | 404 => Reply::error(400, "invalid", &reason),
                        403 => Reply::error(403, "forbidden", &reason),
                        _ => Reply::error(503, "unavailable", &reason),
                    },
                }
            }
            ("POST", ["activity"]) => {
                if let Some(activity) = &self.0.config.activity {
                    activity();
                }
                Reply::empty(204)
            }
            ("GET", ["conversations", id, "project", "files"]) => {
                let Some(list) = &self.0.config.project_files else {
                    return Reply::error(503, "unavailable", "this host does not list project files");
                };
                let Some((_, project_dir)) = tri!(self.project_of(id)).0 else {
                    return Reply::json(200, &ProjectFiles { project_dir: None, files: vec![], truncated: false });
                };
                let (files, cut) = match list(std::path::Path::new(&project_dir)) {
                    Ok(found) => found,
                    Err(why) => return Reply::error(404, "not_found", &format!("the project folder cannot be read: {why}")),
                };
                let typed = q.get("q").unwrap_or("").trim().to_lowercase();
                let limit = q.int("limit").unwrap_or(50).clamp(1, 500) as usize;
                let mut matching = files.into_iter().filter(|f| f.to_lowercase().contains(&typed));
                let shown: Vec<String> = matching.by_ref().take(limit).collect();
                let truncated = cut || matching.next().is_some();
                Reply::json(200, &ProjectFiles { project_dir: Some(project_dir), files: shown, truncated })
            }
            (m, ["conversations", id, "project", tail @ ..]) if crate::workspace::routes::serves(m, tail) => {
                self.project(m, id, tail, &req, q.get("path"), q.get("q"))
            }
            (m, ["git", tail @ ..]) if crate::workspace::git::serves(m, tail) => {
                self.git_route(m, tail, body, q.get("project"), q.get("conversation")).await
            }
            ("GET", ["assignments"]) => self.project_action(ProjectAction::Assignments(q.get("conversation_id").unwrap_or("").into(), q.get("project").unwrap_or("").into())).await,
            ("POST", ["assignments"]) => self.project_action(ProjectAction::Assign(tri!(parse_required(body)))).await,
            ("POST", ["assignments", "stop"]) => self.project_action(ProjectAction::Stop(tri!(parse_required(body)))).await,
            ("POST", ["assignments", "apply"]) => self.project_action(ProjectAction::Apply(tri!(parse_required(body)))).await,
            ("POST", ["assignments", "undo"]) => self.project_action(ProjectAction::Undo(tri!(parse_required(body)))).await,
            ("GET", ["project-notes"]) => self.project_action(ProjectAction::Notes(q.get("conversation_id").unwrap_or("").into(), q.get("project").unwrap_or("").into())).await,
            ("POST", ["project-notes"]) => self.project_action(ProjectAction::Add(tri!(parse_required(body)))).await,
            ("POST", ["project-notes", "remove"]) => self.project_action(ProjectAction::Remove(tri!(parse_required(body)))).await,
            ("GET", ["terminals", "sessions"]) => {
                let conversation = q.get("conversation_id").unwrap_or("").to_string();
                self.terminal_session(crate::terminal::sessions::Action::List { conversation }).await
            }
            ("POST", ["terminals", "sessions"]) => {
                self.terminal_session(crate::terminal::sessions::Action::Open(tri!(parse_required(body)))).await
            }
            ("POST", ["terminals", "sessions", "stop"]) => {
                self.terminal_session(crate::terminal::sessions::Action::Stop(tri!(parse_required(body)))).await
            }
            ("GET", ["terminals"]) => Reply::json(200, &TerminalList { terminals: self.0.terminals.list(q.get("conversation")) }),
            ("POST", ["terminals"]) => {
                let cmd: CreateTerminal = tri!(parse(body));
                self.open_terminal(cmd)
            }
            ("GET", ["terminals", id]) => match self.0.terminals.get(id) {
                Some(t) => Reply::json(200, &t.info()),
                None => Reply::error(404, "not_found", "no such terminal"),
            },
            ("DELETE", ["terminals", id]) => {
                if self.0.terminals.close(id) {
                    Reply::empty(204)
                } else {
                    Reply::error(404, "not_found", "no such terminal")
                }
            }
            ("GET", ["terminals", id, "stream"]) => match self.0.terminals.get(id) {
                Some(t) => crate::terminal::stream(t, after(&req, &q).unwrap_or(0)),
                None => Reply::error(404, "not_found", "no such terminal"),
            },
            ("POST", ["terminals", id, "input"]) => {
                let Some(t) = self.0.terminals.get(id) else {
                    return Reply::error(404, "not_found", "no such terminal");
                };
                let cmd: TerminalInput = tri!(parse(body));
                let Some(data) = cmd.data.filter(|d| !d.is_empty()) else {
                    return Reply::error(400, "invalid", "data is required");
                };
                if t.info().exit_code.is_some() {
                    return Reply::error(409, "ended", "this terminal's shell has ended");
                }
                match t.input(data.as_bytes()) {
                    Ok(()) => Reply::empty(204),
                    Err(_) => Reply::error(409, "ended", "this terminal's shell has ended"),
                }
            }
            ("POST", ["terminals", id, "interrupt"]) => match self.0.terminals.get(id) {
                Some(t) if t.info().exit_code.is_none() && t.interrupt().is_ok() => Reply::empty(204),
                Some(_) => Reply::error(409, "ended", "this terminal's shell has ended"),
                None => Reply::error(404, "not_found", "no such terminal"),
            },
            ("POST", ["terminals", id, "resize"]) => {
                let Some(t) = self.0.terminals.get(id) else {
                    return Reply::error(404, "not_found", "no such terminal");
                };
                let size: TerminalSize = tri!(parse_required(body));
                if !sized(size.cols) || !sized(size.rows) {
                    return Reply::error(400, "invalid", "cols and rows are 1 to 1000");
                }
                match t.resize(&size) {
                    Ok(()) => Reply::empty(204),
                    Err(_) => Reply::error(409, "ended", "this terminal's shell has ended"),
                }
            }
            ("GET", ["settings"]) => Reply::json(200, &st!(self.settings())),
            ("GET", ["preferences"]) => Reply::json(200, &st!(self.preferences())),
            ("GET", ["workspace", "repositories"]) => {
                let svc = self.clone();
                match tokio::task::spawn_blocking(move || svc.repositories()).await {
                    Ok(found) => Reply::json(200, &st!(found)),
                    Err(e) => Reply::error(500, "storage", &e.to_string()),
                }
            }
            ("PATCH", ["preferences"]) => {
                let cmd: PatchPreferences = tri!(parse(body));
                Reply::json(200, &st!(self.patch_preferences(cmd)))
            }
            ("POST", ["onboarding", "greeting"]) => {
                let cmd: GreetingRequest = tri!(parse(body));
                let svc = self.clone();
                match tokio::task::spawn_blocking(move || svc.greeting(cmd)).await {
                    Ok(done) => Reply::json(200, &st!(done)),
                    Err(e) => Reply::error(500, "storage", &e.to_string()),
                }
            }
            ("POST", ["onboarding"]) => {
                let cmd: OnboardingAnswers = tri!(parse(body));
                Reply::json(200, &st!(self.onboarding(cmd)))
            }
            ("PATCH", ["settings"]) => {
                tri!(controls_refusal(body, true));
                let cmd: PatchSettings = tri!(parse(body));
                Reply::json(200, &st!(self.patch_settings(cmd)))
            }
            (_, ["git", tail @ ..]) if crate::workspace::git::known(tail) => Reply::error(405, "invalid", "method not allowed here"),
            (_, ["conversations", _, "project", tail @ ..]) if crate::workspace::routes::known(tail) => {
                Reply::error(405, "invalid", "method not allowed here")
            }
            (_, s) if known(s) => Reply::error(405, "invalid", "method not allowed here"),
            _ => Reply::error(404, "not_found", "no such route"),
        }
    }

    /// `POST /terminals` (§4.3): the person's shell in the conversation's project folder, else `cwd`,
    /// else the home folder; 80×24 unless asked.
    fn open_terminal(&self, cmd: CreateTerminal) -> Reply {
        let (cols, rows) = (cmd.cols.unwrap_or(80), cmd.rows.unwrap_or(24));
        if !sized(cols) || !sized(rows) {
            return Reply::error(400, "invalid", "cols and rows are 1 to 1000");
        }
        let project = match &cmd.conversation_id {
            Some(id) => tri!(self.project_dir(id)),
            None => None,
        };
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| "/".into());
        let asked = cmd.cwd.filter(|c| !c.trim().is_empty()).map(std::path::PathBuf::from);
        // Settings › Workspace (1.21.0): the work folder when nothing else is asked, and the person's
        // variables, under any the client sends.
        let prefs = st!(self.preferences());
        let work = Some(std::path::PathBuf::from(&prefs.work_folder)).filter(|w| w.is_absolute() && w.is_dir());
        let cwd = project.clone().or(asked).or(work).unwrap_or(home);
        let mut extra = crate::workspace::shell::preference_env(&prefs.terminal_env).0;
        extra.extend(cmd.env.clone());
        if !cwd.is_absolute() || !cwd.is_dir() {
            return Reply::error(400, "invalid", "cwd is not a folder on this Mac");
        }
        let setting = self.0.config.terminal_level.as_ref().map(|level| level()).unwrap_or_default();
        let shell = self.0.config.shell.clone().unwrap_or_else(crate::workspace::shell::login_shell);
        let (level, fence, host, fenced) = match earendel_sandbox::terminal::Terminal::of_setting(&setting) {
            earendel_sandbox::terminal::Terminal::Open => {
                let host = std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect();
                (TerminalLevel::Open, None, host, Vec::new())
            }
            // Never an unfenced shell at a fenced level: in the project folder's fence, or none.
            _ => {
                let Some(project) = project else {
                    return Reply::error(409, "no_project", "at the «Protected» or «Ask» terminal level a terminal opens only in a conversation's project folder");
                };
                let Some(fences) = &self.0.config.terminal_fence else {
                    return Reply::error(503, "unavailable", "this host cannot fence a terminal");
                };
                match fences.prepare(&project) {
                    Ok(fence) => {
                        let fenced = fence.env();
                        (TerminalLevel::Protected, Some(fence), Vec::new(), fenced)
                    }
                    Err(why) => return Reply::error(503, "unavailable", &format!("the terminal cannot be fenced: {why}")),
                }
            }
        };
        let launch = crate::terminal::Launch {
            env: crate::workspace::shell::environment(&shell, &cwd, host, &fenced, &extra),
            typed: crate::workspace::shell::activation(&cwd, &shell),
            cwd,
            shell,
            conversation_id: cmd.conversation_id,
            level,
            fence,
        };
        match self.0.terminals.open(launch, cols, rows) {
            Ok(info) => Reply::json(201, &info),
            Err((status, code, message)) => Reply::error(status, code, &message),
        }
    }

    fn content(&self, id: &str, download: bool, range: Option<&str>, if_none_match: Option<&str>) -> Reply {
        let store = self.store_of_row("attachments", id);
        let a = st!(store.read(|c| store::get_attachment(c, id)));
        let etag = format!("\"{}\"", a.sha256);
        // A client revalidating the bytes it holds (a file Arc may write again): unchanged, no body.
        if if_none_match.is_some_and(|v| v.split(',').any(|t| t.trim().trim_start_matches("W/") == etag || t.trim() == "*")) {
            let cache = if a.source == AttachmentSource::Arc { "private, no-cache" } else { "private, max-age=31536000, immutable" };
            return Reply { status: 304, headers: vec![("ETag".into(), etag), ("Cache-Control".into(), cache.into())], body: Body::Bytes(Vec::new()) };
        }
        let bytes = st!(store.get_bytes(&a.sha256));
        let disposition = format!(
            "{}; filename=\"{}\"; filename*=UTF-8''{}",
            if download { "attachment" } else { "inline" },
            a.name
                .chars()
                .map(
                    |c| if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' {
                        c
                    } else {
                        '_'
                    }
                )
                .collect::<String>(),
            percent_encode(&a.name)
        );
        let len = bytes.len() as u64;
        let base = |status: u16, body: Vec<u8>| Reply {
            status,
            headers: vec![
                ("Content-Type".into(), a.media_type.clone()),
                ("Content-Disposition".into(), disposition.clone()),
                ("Accept-Ranges".into(), "bytes".into()),
                ("X-Content-Type-Options".into(), "nosniff".into()),
                // A stored page or SVG opened inline runs with no script and no origin: it cannot
                // use the chat's cookie to answer cards.
                ("Content-Security-Policy".into(), "sandbox".into()),
                // A file Arc wrote may be written again under its name (write_file replaces it,
                // keeping its id): revalidated by its content, never cached as immutable.
                if a.source == AttachmentSource::Arc {
                    ("Cache-Control".into(), "private, no-cache".into())
                } else {
                    (
                        "Cache-Control".into(),
                        "private, max-age=31536000, immutable".into(),
                    )
                },
                ("ETag".into(), etag.clone()),
            ],
            body: Body::Bytes(body),
        };
        match attachments::range(range, len) {
            Some((start, end)) => base(206, bytes[start as usize..=end as usize].to_vec())
                .header("Content-Range", format!("bytes {start}-{end}/{len}")),
            None if range.is_some_and(|r| r.trim().starts_with("bytes="))
                && len > 0
                && !range.unwrap_or("").contains(',') =>
            {
                Reply::error(416, "invalid", "the range is outside the file")
                    .header("Content-Range", format!("bytes */{len}"))
            }
            None => base(200, bytes),
        }
    }

    async fn fetch_attachment(&self, cmd: UrlAttachment) -> Reply {
        if !(cmd.url.starts_with("http://") || cmd.url.starts_with("https://")) {
            return Reply::error(400, "invalid", "url must be http or https");
        }
        let store = cmd.conversation_id.as_deref().map_or(self.store(), |c| self.store_of(c));
        if let Some(found) = st!(store.read(|c| Ok(c
            .query_row(
                "SELECT id FROM attachments WHERE client_request_id = ?1",
                [&cmd.client_request_id],
                |r| r.get::<_, String>(0)
            )
            .ok())))
        {
            let a = st!(store.read(|c| store::get_attachment(c, &found)));
            return if a.url.as_deref() == Some(cmd.url.as_str()) {
                Reply::json(200, &a)
            } else {
                Reply::error(
                    409,
                    "id_reused",
                    "client_request_id was used for another url",
                )
            };
        }
        let svc = self.clone();
        let url = cmd.url.clone();
        // As b17's composer: Open WebUI reads the page once, now, with its own loader (`process/url`,
        // `process=false`: nothing is stored there), and the chat keeps the text. Without Open WebUI,
        // or for what it does not give as text (an address that is a file), the host's own reader.
        let fetched = tokio::task::spawn_blocking(move || {
            if let Some(page) = svc.0.config.open_webui.as_deref().and_then(|w| crate::attachments::open_webui_page(w, &url)) {
                return Ok(page);
            }
            match &svc.0.config.fetch_url {
                Some(fetch) => fetch(&url),
                None => Err("fetching pages is not available here".into()),
            }
        })
        .await;
        let (bytes, media, name) = match fetched {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => {
                return Reply::error(
                    400,
                    "invalid",
                    &format!("the page could not be fetched: {e}"),
                )
            }
            Err(e) => return Reply::error(500, "storage", &e.to_string()),
        };
        let (status, a) = st!(attachments::upload(
            self,
            &name,
            &media,
            &bytes,
            AttachmentSource::Url,
            cmd.conversation_id.as_deref(),
            Some(&cmd.url),
            Some(&cmd.client_request_id)
        ));
        Reply::json(status, &a)
    }

    fn export(&self, id: &str, format: &str) -> Reply {
        let snapshot = st!(self.snapshot(id));
        let safe: String = snapshot
            .conversation
            .title
            .chars()
            .filter(|c| c.is_alphanumeric() || " -_".contains(*c))
            .take(60)
            .collect();
        let stem = if safe.trim().is_empty() {
            "chat".to_string()
        } else {
            safe.trim().to_string()
        };
        match format {
            "md" => {
                let body = markdown(&snapshot);
                Reply {
                    status: 200,
                    headers: vec![("Content-Type".into(), "text/markdown; charset=utf-8".into())],
                    body: Body::Bytes(body.into_bytes()),
                }
                .header(
                    "Content-Disposition",
                    format!("attachment; filename=\"{stem}.md\""),
                )
            }
            "json" => Reply::json(200, &snapshot).header(
                "Content-Disposition",
                format!("attachment; filename=\"{stem}.json\""),
            ),
            _ => Reply::error(400, "invalid", "format is json or md"),
        }
    }

    /// The SSE reply of `stream` (a conversation id, or [`APP`]) from `after` (§5).
    pub fn stream(&self, stream: &str, after: Option<i64>) -> Reply {
        let (tx, rx) = mpsc::channel::<Vec<u8>>(64);
        let svc = self.clone();
        let stream = stream.to_string();
        // Subscribed and numbered now: an event committed after this answer is never missed.
        let live = svc.store_of(&stream).subscribe(&stream);
        let seq = svc.store_of(&stream).stream_seq(&stream).unwrap_or(0);
        tokio::spawn(async move { pump(svc, stream, after, seq, live, tx).await });
        Reply {
            status: 200,
            headers: vec![
                (
                    "Content-Type".into(),
                    "text/event-stream; charset=utf-8".into(),
                ),
                ("Cache-Control".into(), "no-store".into()),
                ("X-Accel-Buffering".into(), "no".into()),
            ],
            body: Body::Stream(rx),
        }
    }

    // Folders

    pub fn create_folder(&self, cmd: FolderInput) -> Result<(u16, Folder), StoreError> {
        let name = cmd
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .ok_or_else(|| StoreError::invalid("name is required"))?;
        let id = match &cmd.id {
            Some(id) if !store::valid_id(id) => {
                return Err(StoreError::invalid(
                    "id must be 1-64 characters of A-Z a-z 0-9 _ -",
                ))
            }
            Some(id) => id.clone(),
            None => store::new_id(),
        };
        let parent = cmd.parent_id.clone().flatten();
        self.store().write(|tx| {
            if let Some(existing) = store::folders(&tx.tx)?.into_iter().find(|f| f.id == id) {
                return if existing.name == name && existing.parent_id == parent {
                    Ok((200, existing))
                } else {
                    Err(StoreError::new("id_reused", "a folder with this id exists"))
                };
            }
            if let Some(p) = &parent {
                store::folders(&tx.tx)?
                    .iter()
                    .find(|f| &f.id == p)
                    .ok_or_else(|| StoreError::not_found("parent folder"))?;
            }
            let now = store::now_ms();
            let f = Folder {
                id: id.clone(),
                name: name.clone(),
                parent_id: parent.clone(),
                created_at: now,
                updated_at: now,
                expanded: cmd.expanded.unwrap_or(false),
            };
            store::save_folder(&tx.tx, &f, None)?;
            Ok((201, f))
        })
    }

    pub fn patch_folder(&self, id: &str, cmd: FolderInput) -> Result<Folder, StoreError> {
        self.store().write(|tx| {
            let all = store::folders(&tx.tx)?;
            let mut f = all
                .iter()
                .find(|f| f.id == id)
                .cloned()
                .ok_or_else(|| StoreError::not_found("folder"))?;
            if let Some(n) = cmd.name.filter(|n| !n.trim().is_empty()) {
                f.name = n;
            }
            if let Some(p) = cmd.parent_id {
                if let Some(p) = &p {
                    // No folder inside itself or inside one of its own folders.
                    let mut at = Some(p.clone());
                    while let Some(cur) = at {
                        if cur == id {
                            return Err(StoreError::invalid("a folder cannot go inside itself"));
                        }
                        at = all
                            .iter()
                            .find(|x| x.id == cur)
                            .ok_or_else(|| StoreError::not_found("parent folder"))?
                            .parent_id
                            .clone();
                    }
                }
                f.parent_id = p;
            }
            if let Some(e) = cmd.expanded {
                f.expanded = e;
            }
            f.updated_at = store::now_ms();
            store::save_folder(&tx.tx, &f, None)?;
            Ok(f)
        })
    }

    /// Deletes a folder; its chats move to no folder and its folders to its parent.
    pub fn delete_folder(&self, id: &str) -> Result<(), StoreError> {
        self.store().write(|tx| {
            let all = store::folders(&tx.tx)?;
            let f = all
                .iter()
                .find(|f| f.id == id)
                .ok_or_else(|| StoreError::not_found("folder"))?;
            tx.tx.execute(
                "UPDATE folders SET parent_id = ?2 WHERE parent_id = ?1",
                rusqlite::params![id, f.parent_id],
            )?;
            let moved: Vec<String> = {
                let mut stmt = tx
                    .tx
                    .prepare("SELECT id FROM conversations WHERE folder_id = ?1")?;
                let rows = stmt.query_map([id], |r| r.get(0))?;
                rows.collect::<Result<_, _>>()?
            };
            tx.tx.execute(
                "UPDATE conversations SET folder_id = NULL WHERE folder_id = ?1",
                [id],
            )?;
            tx.tx.execute("DELETE FROM folders WHERE id = ?1", [id])?;
            for c in moved {
                let conv = store::get_conversation(&tx.tx, &c)?;
                tx.emit(Some(&c), EventBody::ConversationUpdated(conv));
            }
            Ok(())
        })
    }
}

impl ChatService {
    /// `POST /voice/speak` (1.14.0): Read Aloud through the host's voice, as `audio/wav`.
    async fn speak(&self, cmd: SpeakRequest) -> Reply {
        let text = cmd.text.trim().to_string();
        if text.is_empty() {
            return Reply::error(400, "invalid", "there is no text to read");
        }
        if text.chars().count() > SPEAK_CHARS {
            return Reply::error(400, "invalid", &format!("read at most {SPEAK_CHARS} characters at a time: a sentence or a paragraph"));
        }
        let speed = cmd.speed.unwrap_or(1.0);
        if !(0.5..=2.0).contains(&speed) {
            return Reply::error(400, "invalid", "speed is 0.5 to 2");
        }
        let Some(speaker) = self.0.config.speaker.clone() else {
            return Reply::error(503, "voice_unavailable", "Read Aloud's voice is not available on this Mac");
        };
        let settings = st!(self.store().read(store::settings));
        let chosen = |v: Option<String>| v.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let voice = chosen(cmd.voice)
            .or_else(|| chosen(settings.voice.voice.clone()))
            .unwrap_or_else(|| (if settings.language == "en" { "af_heart" } else { "if_sara" }).to_string());
        match tokio::task::spawn_blocking(move || speaker.speak(&text, &voice, speed)).await {
            Ok(Ok(audio)) => Reply {
                status: 200,
                headers: vec![("Content-Type".into(), "audio/wav".into()), ("Cache-Control".into(), "no-store".into())],
                body: Body::Bytes(audio),
            },
            Ok(Err((status, words))) => Reply::error(status, if status == 503 { "voice_unavailable" } else { "voice_failed" }, &words),
            Err(e) => Reply::error(500, "voice_failed", &e.to_string()),
        }
    }
}

impl ChatService {
    /// `POST /voice/transcribe` (1.26.0): dictation through the host's voice. The body is the
    /// recording as made (`Content-Type` says what), `?language=` it, en or auto; else the person's
    /// dictation language (`EarendelVoiceLanguage`).
    async fn transcribe(&self, audio: Vec<u8>, media: String, language: Option<String>) -> Reply {
        if audio.is_empty() {
            return Reply::error(400, "invalid", "there is no recording to transcribe");
        }
        if language.as_deref().is_some_and(|l| !["auto", "it", "en"].contains(&l)) {
            return Reply::error(400, "invalid", "language is it, en or auto");
        }
        let Some(listener) = self.0.config.listener.clone() else {
            return Reply::error(503, "voice_unavailable", "Dictation is not available on this Mac");
        };
        let language = match language {
            Some(l) => l,
            None => st!(self.store().read(store::preferences)).voice_language,
        };
        let language = (language != "auto").then_some(language);
        match tokio::task::spawn_blocking(move || listener.transcribe(&audio, &media, language.as_deref())).await {
            Ok(Ok(text)) => Reply::json(200, &Transcription { text: text.trim().to_string() }),
            Ok(Err((status, words))) => Reply::error(status, if status == 503 { "voice_unavailable" } else { "voice_failed" }, &words),
            Err(e) => Reply::error(500, "voice_failed", &e.to_string()),
        }
    }

    /// `POST /voice/log` (1.26.0): one line of a call's numbers in `<support>/voice.log`.
    fn voice_log(&self, body: &[u8]) -> Reply {
        let Some(path) = self.0.config.voice_log.clone() else {
            return Reply::error(503, "voice_unavailable", "this host keeps no voice log");
        };
        let value: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
        let Some(line) = crate::voice_log::line(&value, &crate::voice_log::stamp()) else {
            return Reply::error(400, "invalid", "not a line of the voice log: an object with a known event");
        };
        match crate::voice_log::append(&path, &line) {
            Ok(()) => Reply::empty(204),
            Err(e) => Reply::error(500, "internal", &format!("the voice log could not be written: {e}")),
        }
    }
}

fn known(segments: &[&str]) -> bool {
    matches!(
        segments,
        ["system"]
            | ["import"]
            | ["session"]
            | ["session", "rotate"]
            | ["session", "ticket"]
            | ["models", "download"]
            | ["activity"]
            | ["conversations"]
            | ["conversations", _]
            | [
                "conversations",
                _,
                "messages" | "stop" | "export" | "stream" | "fork"
            ]
            | ["conversations", _, "project", "files"]
            | ["conversations", _, "variable-fields"]
            | ["variable-fields"]
            | ["prompts"]
            | ["skills"]
            | ["knowledge"]
            | ["messages", _]
            | ["messages", _, "edit" | "regenerate" | "continue" | "feedback"]
            | ["voice", "speak" | "transcribe" | "log"]
            | ["workspace", "repositories"]
            | ["stream"]
            | ["attachments"]
            | ["attachments", "url"]
            | ["attachments", _]
            | ["attachments", _, "content"]
            | ["documents", "search"]
            | ["search"]
            | ["folders"]
            | ["folders", _]
            | ["jobs"]
            | ["turns"]
            | ["jobs", _]
            | ["jobs", _, "commands"]
            | ["jobs", _, "review" | "undo" | "redo" | "restart"]
            | ["jobs", _, "commands", _, "output"]
            | ["approvals"]
            | ["approvals", _]
            | ["models"]
            | ["tools"]
            | ["settings"]
            | ["preferences"]
            | ["onboarding"]
            | ["onboarding", "greeting"]
            | ["assignments"] | ["assignments", "stop" | "apply" | "undo"]
            | ["project-notes"] | ["project-notes", "remove"]
            | ["terminals"]
            | ["terminals", _]
            | ["terminals", _, "stream" | "input" | "interrupt" | "resize"]
    )
}

/// A terminal's size: 1 to 1000 columns or rows.
fn sized(n: i64) -> bool {
    (1..=1000).contains(&n)
}

fn jobs_of_client(c: &rusqlite::Connection, client: &str) -> Result<Vec<String>, StoreError> {
    let mut stmt =
        c.prepare("SELECT id FROM messages WHERE json_extract(extra, '$.client_id') = ?1")?;
    let rows = stmt.query_map([client], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn after(req: &Request, q: &Q) -> Option<i64> {
    req.header("Last-Event-ID")
        .and_then(|v| v.trim().parse().ok())
        .or_else(|| q.int("after"))
}

impl ChatService {
    /// What `read` makes of Open WebUI's answers, off the runtime; 503 `open_webui_unavailable`
    /// when this host has no Open WebUI or it does not answer as it should (1.37.0).
    async fn from_open_webui<T: serde::Serialize + Send + 'static>(
        &self,
        read: impl FnOnce(&dyn crate::service::OpenWebUi) -> Result<T, String> + Send + 'static,
    ) -> Reply {
        let Some(webui) = self.0.config.open_webui.clone() else {
            return Reply::error(503, "open_webui_unavailable", "this host has no Open WebUI");
        };
        match tokio::task::spawn_blocking(move || read(webui.as_ref())).await {
            Ok(Ok(found)) => Reply::json(200, &found),
            Ok(Err(why)) => Reply::error(503, "open_webui_unavailable", &format!("Open WebUI did not answer: {why}")),
            Err(e) => Reply::error(500, "storage", &e.to_string()),
        }
    }
}

fn percent_encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The visible branch as Markdown.
fn markdown(s: &Snapshot) -> String {
    let mut branch = Vec::new();
    let mut at = s.conversation.current_message_id.clone();
    while let Some(id) = at {
        let Some(m) = s.messages.iter().find(|m| m.id == id) else {
            break;
        };
        branch.push(m);
        at = m.parent_id.clone();
    }
    branch.reverse();
    let mut out = format!(
        "# {}\n\n",
        if s.conversation.title.is_empty() {
            "Chat"
        } else {
            &s.conversation.title
        }
    );
    for m in branch {
        out.push_str(match m.role {
            Role::User => "## You\n\n",
            Role::Assistant => "## Arc\n\n",
        });
        out.push_str(&message_markdown(s, m));
        for a in &m.attachments {
            out.push_str(&format!("\n\n[{}]", a.name));
        }
        out.push_str("\n\n");
    }
    out
}

/// A message's words in order: its text, and for a job what it delivered (the headline, the summary, how to
/// run it, the files) or why it stopped. The answer of a job is its delivery: exporting only the text left
/// «Preparing the local project.» as all Arc said (walk 2026-12-08, row 2.3).
fn message_markdown(s: &Snapshot, m: &Message) -> String {
    let mut pieces: Vec<String> = Vec::new();
    for part in &m.parts {
        match part {
            Part::Text { text } if !text.trim().is_empty() => pieces.push(text.trim_end().to_string()),
            Part::Job { job_id } => {
                let Some(job) = s.jobs.iter().find(|j| &j.id == job_id) else { continue };
                if let Some(d) = &job.delivery {
                    let mut said = Vec::new();
                    if let Some(h) = d.headline.as_deref().filter(|h| !h.trim().is_empty()) {
                        said.push(h.trim().to_string());
                    }
                    if !d.summary.trim().is_empty() {
                        said.push(d.summary.trim().to_string());
                    }
                    if let Some(run) = d.how_to_run.as_deref().filter(|r| !r.trim().is_empty()) {
                        said.push(run.trim().to_string());
                    }
                    if !d.files.is_empty() {
                        said.push(d.files.iter().map(|f| format!("[{}]", f.name)).collect::<Vec<_>>().join(" "));
                    }
                    pieces.extend(said);
                } else if let Some(e) = job.error.as_deref().filter(|e| !e.trim().is_empty()) {
                    pieces.push(e.trim().to_string());
                }
            }
            _ => {}
        }
    }
    pieces.join("\n\n")
}

fn frame(event: &Event) -> Vec<u8> {
    let data = serde_json::to_string(event).unwrap_or_else(|_| "{}".into());
    match event.seq {
        Some(seq) => {
            format!("id: {seq}\nevent: {}\ndata: {data}\n\n", event.body.name()).into_bytes()
        }
        None => format!("event: {}\ndata: {data}\n\n", event.body.name()).into_bytes(),
    }
}

fn unnumbered(stream: &str, body: EventBody) -> Event {
    Event {
        seq: None,
        conversation_id: (stream != APP).then(|| stream.to_string()),
        at: store::now_ms(),
        body,
    }
}

/// Sends `stream`'s events after `last` from the store; false when the client is gone or the
/// asked seq is no longer kept (then `snapshot_required` was sent).
async fn replay(
    svc: &ChatService,
    stream: &str,
    last: &mut i64,
    tx: &mpsc::Sender<Vec<u8>>,
) -> bool {
    loop {
        match svc.store_of(stream).events_after(stream, *last, 500) {
            Ok(events) if events.is_empty() => return true,
            Ok(events) => {
                for e in events {
                    *last = e.seq.unwrap_or(*last);
                    if tx.send(frame(&e)).await.is_err() {
                        return false;
                    }
                }
            }
            Err(e) => {
                let reason = if e.code == "snapshot_required" {
                    e.message
                } else {
                    format!("the stream could not be read: {}", e.message)
                };
                let _ = tx
                    .send(frame(&unnumbered(
                        stream,
                        EventBody::SnapshotRequired(SnapshotRequired { reason }),
                    )))
                    .await;
                return false;
            }
        }
    }
}

async fn pump(
    svc: ChatService,
    stream: String,
    after: Option<i64>,
    seq: i64,
    mut live: broadcast::Receiver<Arc<Event>>,
    tx: mpsc::Sender<Vec<u8>>,
) {
    if tx
        .send(frame(&unnumbered(
            &stream,
            EventBody::Hello(Hello {
                protocol: PROTOCOL.into(),
                seq,
            }),
        )))
        .await
        .is_err()
    {
        return;
    }
    let mut last = after.unwrap_or(seq);
    if !replay(&svc, &stream, &mut last, &tx).await {
        return;
    }
    // After an event a comment follows soon ([`RELEASE`]); while idle, one every [`KEEP_ALIVE`].
    let mut wait = RELEASE;
    loop {
        tokio::select! {
            got = tokio::time::timeout(wait, live.recv()) => match got {
                Err(_) => {
                    if tx.send(b": keep-alive\n\n".to_vec()).await.is_err() {
                        return;
                    }
                    wait = KEEP_ALIVE;
                }
                Ok(Ok(e)) => {
                    let s = e.seq.unwrap_or(0);
                    if s == last + 1 {
                        last = s;
                        if tx.send(frame(&e)).await.is_err() {
                            return;
                        }
                    } else if s > last + 1 && !replay(&svc, &stream, &mut last, &tx).await {
                        return;
                    }
                    wait = RELEASE;
                }
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => {
                    if !replay(&svc, &stream, &mut last, &tx).await {
                        return;
                    }
                    wait = RELEASE;
                }
                Ok(Err(broadcast::error::RecvError::Closed)) => return,
            },
            _ = tx.closed() => return,
        }
    }
}

#[cfg(test)]
mod markdown_tests {
    use super::*;

    fn snapshot() -> Snapshot {
        serde_json::from_value(serde_json::json!({
            "conversation": {"id": "c1", "title": "Solar", "created_at": 1, "updated_at": 2, "pinned": false, "archived": false,
                "current_message_id": "m2", "personal_memory": true, "params": {}, "variables": {}, "seq": 3},
            "messages": [
                {"id": "m1", "conversation_id": "c1", "parent_id": null, "role": "user", "status": "complete", "created_at": 1, "updated_at": 1,
                 "attachments": [], "parts": [{"type": "text", "text": "Build a solar system."}]},
                {"id": "m2", "conversation_id": "c1", "parent_id": "m1", "role": "assistant", "status": "complete", "created_at": 1, "updated_at": 2,
                 "attachments": [], "parts": [
                    {"type": "thinking", "text": "The person wants planets."},
                    {"type": "text", "text": "Preparing the local project."},
                    {"type": "job", "job_id": "j1"},
                    {"type": "file", "attachment_id": "a1"}]}
            ],
            "jobs": [{"id": "j1", "conversation_id": "c1", "message_id": "m2", "project": "solar", "project_dir": "/tmp/solar", "status": "delivered",
                "started_at": 1, "steps": [], "changes": [],
                "delivery": {"headline": "Done. Open the file `index.html` in your browser.", "summary": "Built the sun and eight planets.",
                    "files": [{"attachment_id": "a1", "name": "project.zip", "media_type": "application/zip", "size": 10}], "commands": [], "checks": []}}],
            "approvals": [],
            "seq": 3
        }))
        .expect("a snapshot")
    }

    #[test]
    fn a_jobs_answer_is_exported_with_what_it_delivered_not_only_its_first_line() {
        let md = markdown(&snapshot());
        assert!(md.contains("## Arc\n\nPreparing the local project.\n\nDone. Open the file `index.html` in your browser.\n\nBuilt the sun and eight planets.\n\n[project.zip]"), "{md}");
        assert!(!md.contains("The person wants planets."), "thinking stays out: {md}");
    }
}
