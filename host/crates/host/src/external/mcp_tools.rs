//! The MCP tools that reach Arc through the running app ([`super::backend::Host`]): chat (with
//! the model choice), questions about a document, projects (start, continue, correct, status),
//! artifacts, routines, the agents' status and stop.
//!
//! A message goes in the way the app's own chat sends one: the user message and an empty reply
//! are saved in an Open WebUI chat, then `/api/chat/completions` runs it with that chat and reply
//! id, so the host's routing decides the path (chat, document, project job) exactly as for the
//! person, with the same checks. The tool waits for the reply up to `wait_seconds`; a longer
//! piece of work (a project job takes minutes) answers `state: "running"` with the ids, and
//! `project_status` / `chat_status` report it later. Only Earendel's own verdict says a project
//! was accepted; the caller's opinion never counts.

use super::backend::{Body, Host, Reply};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub const MAX_MESSAGE: usize = 20_000;
pub const MAX_DOCUMENT: u64 = 20 * 1024 * 1024;
pub const DEFAULT_WAIT: u64 = 50;
/// MCP clients time out tool calls after about two minutes.
pub const MAX_WAIT: u64 = 110;
/// An artifact returned inline as text (larger ones as a base64 resource up to [`MAX_BLOB`]).
const MAX_TEXT: usize = 1024 * 1024;
const MAX_BLOB: usize = 5 * 1024 * 1024;

/// `light`, `medium`, `heavy` → the role's model (scripts/model_roles.py's defaults).
pub fn model_for(choice: Option<&str>) -> Result<String, String> {
    let choice = choice.map(str::trim).filter(|c| !c.is_empty()).unwrap_or("heavy");
    Ok(match choice.to_ascii_lowercase().as_str() {
        "light" | "arc light" => "qwen3.5:9b".into(),
        "medium" | "arc medium" => "qwen3.8:27b".into(),
        "heavy" | "arc heavy" => crate::mcp::DEFAULT_MODEL.into(),
        tag if !tag.is_empty() && tag.len() <= 80 && tag.chars().all(|c| c.is_ascii_alphanumeric() || ".:_-/".contains(c)) => tag.into(),
        _ => return Err("model must be light, medium, heavy or a model tag".into()),
    })
}

fn schema(required: &[&str], properties: Value) -> Value {
    json!({"type": "object", "additionalProperties": false, "required": required, "properties": properties})
}

/// The tools, after the build tools of [`crate::mcp::tools`].
pub fn tools() -> Value {
    let model = json!({"type": "string", "description": "light, medium or heavy (default heavy), or an installed model tag."});
    let wait = json!({"type": "integer", "minimum": 0, "maximum": MAX_WAIT, "description": "Seconds to wait for the reply (default 50). Longer work answers state \"running\"; ask again with chat_status."});
    json!([
        {"name": "chat", "description": "Talk to Arc, Earendel's local assistant on this Mac, offline. Starts a new chat or continues one (chat_id). Arc decides the path as in the app: an answer, a document, or a project it builds and verifies.",
         "inputSchema": schema(&["message"], json!({"message": {"type": "string"}, "chat_id": {"type": "string"}, "model": model, "wait_seconds": wait}))},
        {"name": "chat_status", "description": "The reply to a message sent with chat, project_start, project_continue or project_correct: state running, done or failed, the answer, and live progress.",
         "inputSchema": schema(&["chat_id", "message_id"], json!({"chat_id": {"type": "string"}, "message_id": {"type": "string"}}))},
        {"name": "ask_document", "description": "Ask Arc about a document: a local file (absolute path) or one attached as base64. The document is read on this Mac only.",
         "inputSchema": schema(&["question"], json!({"question": {"type": "string"}, "path": {"type": "string", "description": "Absolute path of a local file."},
                                                     "name": {"type": "string"}, "content_base64": {"type": "string"}, "chat_id": {"type": "string"}, "model": model, "wait_seconds": wait}))},
        {"name": "project_start", "description": "Ask Arc to build a program as a project: it writes, builds, runs, tests and reviews it on this Mac, offline. Returns at once with chat_id; follow it with project_status. Takes 10-60 minutes.",
         "inputSchema": schema(&["request"], json!({"request": {"type": "string", "description": "The full request, as a person would write it."}, "model": model}))},
        {"name": "project_continue", "description": "Continue a project chat: a further request on the same project (a new feature, a change).",
         "inputSchema": schema(&["chat_id", "message"], json!({"chat_id": {"type": "string"}, "message": {"type": "string"}, "model": model}))},
        {"name": "project_correct", "description": "Correct a delivered project: say what is wrong as a person would; Arc fixes it and verifies it again.",
         "inputSchema": schema(&["chat_id", "correction"], json!({"chat_id": {"type": "string"}, "correction": {"type": "string"}, "model": model}))},
        {"name": "project_status", "description": "Progress of a project chat and, when it ends, Arc's verdict: accepted only if Earendel's own checks accepted the program.",
         "inputSchema": schema(&["chat_id"], json!({"chat_id": {"type": "string"}}))},
        {"name": "list_sessions", "description": "The person's chats with Arc, newest first, and which are working.", "inputSchema": schema(&[], json!({}))},
        {"name": "list_artifacts", "description": "Files Arc delivered (documents, programs, exports), with their chat.", "inputSchema": schema(&[], json!({}))},
        {"name": "get_artifact", "description": "The content of one artifact from list_artifacts.", "inputSchema": schema(&["artifact_id"], json!({"artifact_id": {"type": "string"}}))},
        {"name": "list_routines", "description": "The person's routines (scheduled requests) and which one is running.", "inputSchema": schema(&[], json!({}))},
        {"name": "run_routine", "description": "Run a routine now. For an external trigger, reuse its event_id on retry. Event requests require an enabled, idle routine.", "inputSchema": schema(&["routine_id"], json!({"routine_id": {"type": "string"}, "event_id":{"type":"string","pattern":"^[A-Za-z0-9_-]{1,64}$"}}))},
        {"name": "agents_status", "description": "What Arc's agents are doing now: each running job's agents, their goal and state.", "inputSchema": schema(&[], json!({}))},
        {"name": "stop", "description": "Stop work: the running job of a chat (chat_id) or one agent (agent_id).",
         "inputSchema": schema(&[], json!({"chat_id": {"type": "string"}, "agent_id": {"type": "string"}}))}
    ])
}

pub fn names() -> Vec<String> {
    tools().as_array().map(|t| t.iter().filter_map(|x| x["name"].as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// What a person may name: a chat, message, artifact, routine or agent id.
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn text_arg(args: &Value, key: &str, max: usize) -> Result<String, String> {
    match args.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() && s.chars().count() <= max => Ok(s.clone()),
        Some(Value::String(_)) | None => Err(format!("{key} must be non-empty text of at most {max} characters")),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn id_arg(args: &Value, key: &str) -> Result<String, String> {
    let id = args.get(key).and_then(Value::as_str).unwrap_or("");
    if id_ok(id) {
        Ok(id.to_string())
    } else {
        Err(format!("{key} must be an id from Earendel"))
    }
}

fn opt_id(args: &Value, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => id_arg(args, key).map(Some),
    }
}

fn wait_arg(args: &Value) -> u64 {
    args.get("wait_seconds").and_then(Value::as_u64).unwrap_or(DEFAULT_WAIT).min(MAX_WAIT)
}

fn host_error(reply: &Reply) -> String {
    let v = reply.json();
    let why = v.get("detail").or_else(|| v.get("reason")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("status {}", reply.status));
    format!("Earendel refused the request: {why}")
}

/// The tools on one host.
pub struct ArcTools {
    pub host: Arc<dyn Host>,
    /// Between polls (tests: no wait).
    pub pause: fn(Duration),
    pub now: fn() -> f64,
    pub new_id: fn() -> String,
}

fn uuid() -> String {
    let h = crate::resident_model::io::uuid4_hex();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn epoch() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// A file a message carries, as the app attaches one (`files[]` of the user message).
#[derive(Debug, Clone)]
struct Attached {
    id: String,
    name: String,
    size: usize,
    mime: String,
}

impl Attached {
    fn json(&self) -> Value {
        json!({"type": "file", "id": self.id, "url": self.id, "name": self.name, "status": "uploaded", "size": self.size,
               "content_type": self.mime, "context": "full", "file": {"id": self.id, "filename": self.name, "meta": {"name": self.name, "content_type": self.mime, "size": self.size}}})
    }
}

fn mime_of(name: &str) -> &'static str {
    match name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("pdf") => "application/pdf",
        Some("txt") | Some("md") | Some("log") => "text/plain",
        Some("csv") => "text/csv",
        Some("json") => "application/json",
        Some("html") | Some("htm") => "text/html",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        _ => "application/octet-stream",
    }
}

/// A local file a caller may hand to Arc: absolute, a regular file (not a link), at most 20 MB,
/// inside the person's home folder once every link is resolved, and outside `~/Library` and any
/// hidden folder (`~/.ssh`, `~/.gnupg`, …).
pub fn readable_document(path: &str) -> Result<(String, Vec<u8>), String> {
    readable_document_in(path, &crate::resident_model::io::home())
}

pub fn readable_document_in(path: &str, home: &Path) -> Result<(String, Vec<u8>), String> {
    let p = Path::new(path);
    if !p.is_absolute() {
        return Err("path must be absolute".into());
    }
    let meta = std::fs::symlink_metadata(p).map_err(|_| "file not found".to_string())?;
    let real = std::fs::canonicalize(p).map_err(|_| "file not found".to_string())?;
    let home = std::fs::canonicalize(home).map_err(|_| "home folder not found".to_string())?;
    let Ok(inside) = real.strip_prefix(&home) else { return Err("only documents in your home folder".into()) };
    let protected = inside.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        || inside.components().next().is_some_and(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("library"));
    if protected {
        return Err("path is in a hidden or protected folder".into());
    }
    if !meta.file_type().is_file() {
        return Err("path must be a regular file".into());
    }
    if meta.len() > MAX_DOCUMENT {
        return Err("document larger than 20 MB".into());
    }
    let bytes = std::fs::read(p).map_err(|e| format!("cannot read the file: {e}"))?;
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "document".into());
    Ok((name, bytes))
}

fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|b| !b.is_ascii_whitespace()) {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return Err("content_base64 is not base64".into()),
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

fn base64_encode(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

impl ArcTools {
    pub fn new(host: Arc<dyn Host>) -> ArcTools {
        ArcTools { host, pause: std::thread::sleep, now: epoch, new_id: uuid }
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        let reply = self.host.send("GET", path, Body::None, Duration::from_secs(20))?;
        if reply.ok() {
            Ok(reply.json())
        } else {
            Err(host_error(&reply))
        }
    }

    fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        let reply = self.host.send("POST", path, Body::Json(body), Duration::from_secs(60))?;
        if reply.ok() {
            Ok(reply.json())
        } else {
            Err(host_error(&reply))
        }
    }

    /// Runs one tool; `Err` is a tool error the client shows (never a protocol error).
    pub fn call(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "chat" => {
                let message = text_arg(args, "message", MAX_MESSAGE)?;
                let model = model_for(args.get("model").and_then(Value::as_str))?;
                self.send_message(opt_id(args, "chat_id")?, &message, &model, Vec::new(), wait_arg(args))
            }
            "chat_status" => self.status(&id_arg(args, "chat_id")?, &id_arg(args, "message_id")?),
            "ask_document" => {
                let question = text_arg(args, "question", MAX_MESSAGE)?;
                let model = model_for(args.get("model").and_then(Value::as_str))?;
                let (name, bytes) = match (args.get("path").and_then(Value::as_str), args.get("content_base64").and_then(Value::as_str)) {
                    (Some(path), None) => readable_document(path)?,
                    (None, Some(b64)) => {
                        let bytes = base64_decode(b64)?;
                        if bytes.len() as u64 > MAX_DOCUMENT {
                            return Err("document larger than 20 MB".into());
                        }
                        let name = args.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).unwrap_or("documento");
                        (name.chars().filter(|c| !c.is_control() && *c != '/').take(120).collect(), bytes)
                    }
                    _ => return Err("give either path or content_base64 (with name)".into()),
                };
                let attached = self.upload(&name, bytes)?;
                self.send_message(opt_id(args, "chat_id")?, &question, &model, vec![attached], wait_arg(args))
            }
            "project_start" => {
                let request = text_arg(args, "request", MAX_MESSAGE)?;
                let model = model_for(args.get("model").and_then(Value::as_str))?;
                let mut sent = self.send_message(None, &request, &model, Vec::new(), 0)?;
                sent["next"] = json!("call project_status with this chat_id every few minutes");
                Ok(sent)
            }
            "project_continue" | "project_correct" => {
                let chat_id = id_arg(args, "chat_id")?;
                let key = if name == "project_continue" { "message" } else { "correction" };
                let text = text_arg(args, key, MAX_MESSAGE)?;
                let model = model_for(args.get("model").and_then(Value::as_str))?;
                let mut sent = self.send_message(Some(chat_id), &text, &model, Vec::new(), 0)?;
                sent["next"] = json!("call project_status with this chat_id every few minutes");
                Ok(sent)
            }
            "project_status" => self.project_status(&id_arg(args, "chat_id")?),
            "list_sessions" => self.get("/earendel/sessions"),
            "list_artifacts" => self.get("/earendel/artifacts"),
            "get_artifact" => self.artifact(&id_arg(args, "artifact_id")?),
            "list_routines" => self.get("/earendel/routines"),
            "run_routine" => {
                let id = id_arg(args, "routine_id")?;
                let mut payload = json!({"id":id});
                if args.get("event_id").is_some() { payload["event_id"] = json!(id_arg(args, "event_id")?); }
                let mut queued = self.post("/earendel/routines/run", payload)?;
                if queued["duplicate"] == true {
                    queued["next"] = json!("event already received");
                    return Ok(queued);
                }
                queued["next"] = json!("the app starts the routine in its chat; follow it with list_sessions");
                Ok(queued)
            }
            "agents_status" => self.get("/earendel/agents"),
            "stop" => match (opt_id(args, "chat_id")?, opt_id(args, "agent_id")?) {
                (Some(chat), None) => self.post(&format!("/api/tasks/chat/{chat}/stop"), json!({})).map(|v| json!({"stopped": true, "chat_id": chat, "host": v})),
                (None, Some(agent)) => self.post(&format!("/earendel/agents/{agent}/stop"), json!({})),
                _ => Err("give either chat_id or agent_id".into()),
            },
            other => Err(format!("unknown tool: {other}")),
        }
    }

    /// Open WebUI's upload (`/api/v1/files/`), so the host reads the document as the app's does.
    fn upload(&self, name: &str, bytes: Vec<u8>) -> Result<Attached, String> {
        let mime = mime_of(name).to_string();
        let size = bytes.len();
        let reply = self.host.send("POST", "/api/v1/files/", Body::File { name: name.into(), mime: mime.clone(), bytes }, Duration::from_secs(120))?;
        if !reply.ok() {
            return Err(host_error(&reply));
        }
        let id = reply.json().get("id").and_then(Value::as_str).map(str::to_string).ok_or("upload without an id")?;
        Ok(Attached { id, name: name.into(), size, mime })
    }

    /// Saves the user message and an empty reply in the chat (a new one without `chat_id`), runs
    /// the completion with that reply id, then waits up to `wait` seconds for the reply.
    fn send_message(&self, chat_id: Option<String>, text: &str, model: &str, files: Vec<Attached>, wait: u64) -> Result<Value, String> {
        let (user_id, reply_id) = ((self.new_id)(), (self.new_id)());
        let now = (self.now)() as i64;
        let files_json: Vec<Value> = files.iter().map(Attached::json).collect();
        let mut user = json!({"id": user_id, "role": "user", "content": text, "parentId": null, "childrenIds": [reply_id],
                              "timestamp": now, "models": [model]});
        if !files_json.is_empty() {
            user["files"] = Value::Array(files_json.clone());
        }
        let assistant = json!({"id": reply_id, "parentId": user_id, "childrenIds": [], "role": "assistant", "content": "",
                               "model": model, "modelIdx": 0, "timestamp": now, "done": false});
        let (chat_id, history) = match chat_id {
            None => {
                let mut messages = Map::new();
                messages.insert(user_id.clone(), user.clone());
                messages.insert(reply_id.clone(), assistant);
                let title: String = text.chars().take(60).collect();
                let chat = json!({"title": title, "models": [model], "messages": [], "tags": [],
                                  "history": {"currentId": reply_id, "messages": Value::Object(messages)}});
                let created = self.post("/api/v1/chats/new", json!({"chat": chat}))?;
                let id = created.get("id").and_then(Value::as_str).filter(|i| id_ok(i)).map(str::to_string).ok_or("chat not created")?;
                (id, vec![json!({"role": "user", "content": text})])
            }
            Some(id) => {
                let saved = self.get(&format!("/api/v1/chats/{id}"))?;
                let mut chat = saved.get("chat").cloned().filter(Value::is_object).ok_or("chat not found")?;
                let parent = chat.pointer("/history/currentId").cloned().unwrap_or(Value::Null);
                user["parentId"] = parent.clone();
                let mut order = branch(&chat, &parent);
                order.push(json!({"role": "user", "content": text}));
                let history = chat.pointer_mut("/history/messages").and_then(Value::as_object_mut).ok_or("chat without history")?;
                if let Some(p) = parent.as_str().and_then(|p| history.get_mut(p)) {
                    if let Some(children) = p.get_mut("childrenIds").and_then(Value::as_array_mut) {
                        children.push(json!(user_id));
                    } else {
                        p["childrenIds"] = json!([user_id]);
                    }
                }
                history.insert(user_id.clone(), user.clone());
                history.insert(reply_id.clone(), assistant);
                chat["history"]["currentId"] = json!(reply_id);
                self.post(&format!("/api/v1/chats/{id}"), json!({"chat": chat}))?;
                (id, order)
            }
        };
        let body = json!({"model": model, "stream": true, "messages": history, "chat_id": chat_id, "id": reply_id,
                          "parent_id": user_id, "user_message": user, "files": files_json, "features": {}, "params": {},
                          "background_tasks": {"title_generation": false, "tags_generation": false, "follow_up_generation": false}});
        let reply = self.host.send("POST", "/api/chat/completions", Body::Json(body), Duration::from_secs(60))?;
        if !reply.ok() {
            return Err(host_error(&reply));
        }
        let mut waited = 0;
        loop {
            let status = self.status(&chat_id, &reply_id)?;
            if status["state"] != json!("running") || waited >= wait {
                return Ok(status);
            }
            (self.pause)(Duration::from_secs(2));
            waited += 2;
        }
    }

    /// The saved reply `message_id` of `chat_id`, and the live progress while it runs.
    fn status(&self, chat_id: &str, message_id: &str) -> Result<Value, String> {
        let saved = self.get(&format!("/api/v1/chats/{chat_id}"))?;
        let message = saved.pointer("/chat/history/messages").and_then(|m| m.get(message_id)).cloned().ok_or("message not found in this chat")?;
        let answer = message.get("content").and_then(Value::as_str).unwrap_or("").to_string();
        let failed = message.get("error").is_some_and(|e| !e.is_null() && e != &json!(false));
        let done = message.get("done").and_then(Value::as_bool).unwrap_or(false);
        let state = if failed { "failed" } else if done { "done" } else { "running" };
        let mut out = json!({"chat_id": chat_id, "message_id": message_id, "state": state, "answer": answer});
        if failed {
            out["error"] = message["error"].clone();
        }
        if state == "running" {
            if let Ok(stack) = self.get(&format!("/earendel/sessions/{chat_id}/stack")) {
                out["progress"] = stack;
            }
        }
        Ok(out)
    }

    fn project_status(&self, chat_id: &str) -> Result<Value, String> {
        let saved = self.get(&format!("/api/v1/chats/{chat_id}"))?;
        let current = saved.pointer("/chat/history/currentId").and_then(Value::as_str).unwrap_or("").to_string();
        let stack = self.get(&format!("/earendel/sessions/{chat_id}/stack")).unwrap_or(json!({"active": false}));
        let mut out = if current.is_empty() { json!({"chat_id": chat_id, "state": "unknown"}) } else { self.status(chat_id, &current)? };
        if stack.get("active").and_then(Value::as_bool) == Some(true) {
            out["state"] = json!("running");
        }
        out["progress"] = stack;
        Ok(out)
    }

    fn artifact(&self, id: &str) -> Result<Value, String> {
        let reply = self.host.send("GET", &format!("/earendel/artifacts/{id}/content"), Body::None, Duration::from_secs(60))?;
        if !reply.ok() {
            return Err(host_error(&reply));
        }
        let kind = if reply.content_type.is_empty() { "application/octet-stream".to_string() } else { reply.content_type.clone() };
        match String::from_utf8(reply.body.clone()) {
            Ok(text) if text.len() <= MAX_TEXT => Ok(json!({"artifact_id": id, "mime": kind, "text": text})),
            _ if reply.body.len() <= MAX_BLOB => Ok(json!({"artifact_id": id, "mime": kind, "base64": base64_encode(&reply.body)})),
            _ => Err("artifact larger than 5 MB: open it in Earendel".into()),
        }
    }
}

/// The chat's messages from the root to `leaf`, as `{role, content}` (what the completion sees).
fn branch(chat: &Value, leaf: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let mut at = leaf.as_str().map(str::to_string);
    let messages = chat.pointer("/history/messages").cloned().unwrap_or(Value::Null);
    let mut guard = 0;
    while let Some(id) = at {
        guard += 1;
        if guard > 10_000 {
            break;
        }
        let Some(m) = messages.get(&id) else { break };
        out.push(json!({"role": m.get("role").cloned().unwrap_or(json!("user")), "content": m.get("content").cloned().unwrap_or(json!(""))}));
        at = m.get("parentId").and_then(Value::as_str).map(str::to_string);
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::super::backend::fake::{reply, rule, FakeHost, Rule};
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    fn tools_on(host: Arc<FakeHost>) -> ArcTools {
        static N: AtomicUsize = AtomicUsize::new(0);
        fn id() -> String {
            format!("id-{}", N.fetch_add(1, Ordering::SeqCst))
        }
        ArcTools { host, pause: |_| {}, now: || 1000.0, new_id: id }
    }

    /// A chat store: new chats, saves, completions, and a reply that is done after `polls` reads.
    fn chat_host(polls: usize, answer: &'static str) -> Arc<FakeHost> {
        let store: Arc<Mutex<Map<String, Value>>> = Arc::new(Mutex::new(Map::new()));
        let reads = Arc::new(AtomicUsize::new(0));
        let (s1, s2, s3) = (store.clone(), store.clone(), store.clone());
        let rules: Vec<Rule> = vec![
            rule(move |m, p, b| {
                (m == "POST" && p == "/api/v1/chats/new").then(|| {
                    let Body::Json(v) = b else { panic!() };
                    s1.lock().unwrap().insert("c1".into(), v["chat"].clone());
                    reply(200, json!({"id": "c1"}))
                })
            }),
            rule(move |m, p, b| {
                (m == "POST" && p == "/api/v1/chats/c1").then(|| {
                    let Body::Json(v) = b else { panic!() };
                    s2.lock().unwrap().insert("c1".into(), v["chat"].clone());
                    reply(200, json!({"id": "c1"}))
                })
            }),
            rule(move |m, p, _| (m == "POST" && p == "/api/chat/completions").then(|| reply(200, json!({"status": true, "task_id": "t1"})))),
            rule(move |m, p, _| {
                (m == "GET" && p == "/api/v1/chats/c1").then(|| {
                    let mut chat = s3.lock().unwrap().get("c1").cloned().unwrap();
                    if reads.fetch_add(1, Ordering::SeqCst) + 1 >= polls {
                        let current = chat["history"]["currentId"].as_str().unwrap().to_string();
                        chat["history"]["messages"][&current]["done"] = json!(true);
                        chat["history"]["messages"][&current]["content"] = json!(answer);
                    }
                    reply(200, json!({"id": "c1", "chat": chat}))
                })
            }),
            rule(|m, p, _| (m == "GET" && p == "/earendel/sessions/c1/stack").then(|| reply(200, json!({"active": true, "phase": "build"})))),
        ];
        Arc::new(FakeHost::new(rules))
    }

    #[test]
    fn chat_saves_the_message_runs_the_completion_and_returns_the_reply() {
        let host = chat_host(2, "Ciao, sono Arc.");
        let tools = tools_on(host.clone());
        let out = tools.call("chat", &json!({"message": "ciao", "model": "light"})).unwrap();
        assert_eq!(out["state"], json!("done"));
        assert_eq!(out["answer"], json!("Ciao, sono Arc."));
        assert_eq!(out["chat_id"], json!("c1"));
        let seen = host.requests();
        let completion = seen.iter().find(|(_, p, _)| p == "/api/chat/completions").unwrap();
        let Body::Json(body) = &completion.2 else { panic!() };
        assert_eq!(body["model"], json!("qwen3.5:9b"));
        assert_eq!(body["chat_id"], json!("c1"));
        assert_eq!(body["id"], out["message_id"], "the completion fills the saved reply");
        assert_eq!(body["user_message"]["content"], json!("ciao"));
        assert_eq!(body["background_tasks"]["title_generation"], json!(false));
        // A follow-up in the same chat sends the branch and links the new message to the last reply.
        let next = tools.call("chat", &json!({"message": "e poi?", "chat_id": "c1"})).unwrap();
        let seen = host.requests();
        let (_, _, Body::Json(body)) = seen.iter().rev().find(|(_, p, _)| p == "/api/chat/completions").unwrap() else { panic!() };
        let roles: Vec<&str> = body["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        assert_eq!(body["user_message"]["parentId"], out["message_id"]);
        assert_eq!(body["model"], json!(crate::mcp::DEFAULT_MODEL), "Heavy by default");
        assert_eq!(next["chat_id"], json!("c1"));
    }

    #[test]
    fn long_work_answers_running_with_progress_and_projects_return_at_once() {
        let host = chat_host(1000, "");
        let tools = tools_on(host.clone());
        let out = tools.call("chat", &json!({"message": "scrivi un programma", "wait_seconds": 4})).unwrap();
        assert_eq!(out["state"], json!("running"));
        assert_eq!(out["progress"]["phase"], json!("build"));
        let started = tools.call("project_start", &json!({"request": "Un CLI che somma una colonna CSV"})).unwrap();
        assert_eq!(started["state"], json!("running"));
        assert!(started["next"].as_str().unwrap().contains("project_status"));
        let status = tools.call("project_status", &json!({"chat_id": "c1"})).unwrap();
        assert_eq!(status["state"], json!("running"));
        let corrected = tools.call("project_correct", &json!({"chat_id": "c1", "correction": "il totale è sbagliato con i decimali"})).unwrap();
        assert_eq!(corrected["chat_id"], json!("c1"));
    }

    #[test]
    fn documents_are_uploaded_and_attached_like_the_app() {
        let base = chat_host(1, "Il documento parla di orari.");
        let upload: Rule = rule(|m, p, b| {
            (m == "POST" && p == "/api/v1/files/").then(|| {
                let Body::File { name, bytes, mime } = b else { panic!() };
                assert_eq!((name.as_str(), bytes.as_slice(), mime.as_str()), ("nota.txt", &b"ORARIO 9-18"[..], "text/plain"));
                reply(200, json!({"id": "f1"}))
            })
        });
        let host = Arc::new(FakeHost::new(std::iter::once(upload).chain(Arc::try_unwrap(base).ok().unwrap().rules).collect()));
        let tools = tools_on(host.clone());
        let out = tools.call("ask_document", &json!({"question": "che orari?", "name": "nota.txt", "content_base64": base64_encode(b"ORARIO 9-18")})).unwrap();
        assert_eq!(out["answer"], json!("Il documento parla di orari."));
        let seen = host.requests();
        let (_, _, Body::Json(body)) = seen.iter().find(|(_, p, _)| p == "/api/chat/completions").unwrap() else { panic!() };
        assert_eq!(body["user_message"]["files"][0]["id"], json!("f1"));
        assert!(tools.call("ask_document", &json!({"question": "x"})).is_err());
        assert!(tools.call("ask_document", &json!({"question": "x", "path": "relative.txt"})).is_err());
    }

    #[test]
    fn local_documents_refuse_links_hidden_folders_and_relative_paths() {
        let dir = std::env::temp_dir().join(format!("earendel-doc-{}", crate::resident_model::io::uuid4_hex()));
        std::fs::create_dir_all(dir.join(".ssh")).unwrap();
        std::fs::write(dir.join("a.txt"), "testo").unwrap();
        std::fs::write(dir.join(".ssh/id"), "secret").unwrap();
        std::os::unix::fs::symlink(dir.join("a.txt"), dir.join("link.txt")).unwrap();
        std::fs::create_dir_all(dir.join("Library/Keychains")).unwrap();
        std::fs::write(dir.join("Library/Keychains/k"), "secret").unwrap();
        std::os::unix::fs::symlink(dir.join(".ssh"), dir.join("plain")).unwrap();
        let read = |p: &str| readable_document_in(&dir.join(p).to_string_lossy(), &dir);
        assert_eq!(read("a.txt").unwrap().0, "a.txt");
        assert!(read(".ssh/id").is_err());
        assert!(read("link.txt").is_err(), "a link");
        assert!(read("plain/id").is_err(), "a hidden folder reached through a link");
        assert!(read("LIBRARY/Keychains/k").is_err() && read("Library/Keychains/k").is_err());
        assert!(readable_document_in(&dir.to_string_lossy(), &dir).is_err(), "a folder");
        assert!(readable_document_in("/etc/hosts", &dir).is_err(), "outside the home folder");
        assert!(readable_document("a.txt").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn artifacts_routines_agents_and_stop_use_the_host_routes() {
        let rules: Vec<Rule> = vec![
            rule(|m, p, _| (m == "GET" && p == "/earendel/artifacts").then(|| reply(200, json!({"artifacts": [{"id": "a1"}]})))),
            rule(|m, p, _| {
                (m == "GET" && p == "/earendel/artifacts/a1/content").then(|| Reply { status: 200, content_type: "text/csv".into(), body: b"x,y\n1,2\n".to_vec() })
            }),
            rule(|m, p, _| (m == "GET" && p == "/earendel/artifacts/a2/content").then(|| Reply { status: 200, content_type: "image/png".into(), body: vec![0x89, b'P', 0xff] })),
            rule(|m, p, b| (m == "POST" && p == "/earendel/routines/run" && *b == Body::Json(json!({"id":"r1","event_id":"tg_23"})))
                .then(|| reply(200, json!({"routine":{"id":"r1"},"duplicate":true})))),
            rule(|m, p, b| (m == "POST" && p == "/earendel/routines/run" && *b == Body::Json(json!({"id": "r1"}))).then(|| reply(200, json!({"routine": {"id": "r1"}})))),
            rule(|m, p, _| (m == "GET" && p == "/earendel/agents").then(|| reply(200, json!({"agents": []})))),
            rule(|m, p, _| (m == "POST" && p == "/api/tasks/chat/c9/stop").then(|| reply(200, json!({"status": true})))),
            rule(|m, p, _| (m == "POST" && p == "/earendel/agents/a1-2/stop").then(|| reply(409, json!({"reason": "already_ended"})))),
        ];
        let tools = tools_on(Arc::new(FakeHost::new(rules)));
        assert_eq!(tools.call("list_artifacts", &json!({})).unwrap()["artifacts"][0]["id"], json!("a1"));
        assert_eq!(tools.call("get_artifact", &json!({"artifact_id": "a1"})).unwrap()["text"], json!("x,y\n1,2\n"));
        assert_eq!(tools.call("get_artifact", &json!({"artifact_id": "a2"})).unwrap()["base64"], json!(base64_encode(&[0x89, b'P', 0xff])));
        assert!(tools.call("get_artifact", &json!({"artifact_id": "../etc"})).is_err());
        assert_eq!(tools.call("run_routine", &json!({"routine_id":"r1","event_id":"tg_23"})).unwrap()["duplicate"], true);
        assert!(tools.call("run_routine", &json!({"routine_id":"r1","event_id":"bad event"})).is_err());
        assert_eq!(tools.call("run_routine", &json!({"routine_id": "r1"})).unwrap()["routine"]["id"], json!("r1"));
        assert_eq!(tools.call("agents_status", &json!({})).unwrap(), json!({"agents": []}));
        assert_eq!(tools.call("stop", &json!({"chat_id": "c9"})).unwrap()["stopped"], json!(true));
        assert!(tools.call("stop", &json!({"agent_id": "a1-2"})).unwrap_err().contains("already_ended"));
        assert!(tools.call("stop", &json!({})).is_err());
        assert!(tools.call("list_routines", &json!({})).unwrap_err().contains("status 404"));
    }

    #[test]
    fn models_base64_and_schemas() {
        assert_eq!(model_for(Some("Medium")).unwrap(), "qwen3.8:27b");
        assert_eq!(model_for(None).unwrap(), crate::mcp::DEFAULT_MODEL);
        assert!(model_for(Some("rm -rf /")).is_err());
        assert_eq!(base64_decode(&base64_encode(b"Arc!?")).unwrap(), b"Arc!?");
        assert_eq!(base64_encode(b"ab"), "YWI=");
        assert!(base64_decode("***").is_err());
        let names = names();
        for n in ["chat", "ask_document", "project_start", "project_continue", "project_correct", "list_artifacts", "get_artifact", "list_routines", "run_routine", "agents_status", "stop"] {
            assert!(names.contains(&n.to_string()), "{n}");
        }
        for tool in tools().as_array().unwrap() {
            assert_eq!(tool["inputSchema"]["type"], json!("object"), "{}", tool["name"]);
        }
    }
}
