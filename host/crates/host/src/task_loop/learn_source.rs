//! `/learn`, `/guide`, `/approva` and `/dimentica` in the chat (`earendel_job::skill_sources`), answered by
//! the host in the chat's reply, never by a model. `/learn` reads the source the person names,
//! queues it for the skill writer (`developer_skill_learning::sources`) and starts the same drain a
//! verified job starts: the draft is written later, only while the person has nothing active.
//!
//! Only the signed-in person, from the chat itself: the request must carry a JSON body, come from
//! no other site (`Sec-Fetch-Site`, `Origin`), and its login must open the chat it names in Open
//! WebUI. Anything else is refused before a file is read or a skill deleted.

use super::http::reply_json;
use super::recall::{declare_message, Declare};
use super::services::Writer;
use super::state::{Host, TraceRef};
use super::view::{auth_from, dumps, header, ids_of, is_dict, Headers};
use super::{Fail, Res};
use earendel_core::developer_skill_learning::{self as dsl, sources};
use earendel_core::py::{get, truthy};
use earendel_job::skill_sources::{self as ss, Command};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

fn content_text(content: &Value) -> Option<String> {
    match content {
        Value::String(s) => Some(s.clone()),
        Value::Array(parts) => {
            let texts: Vec<&str> = parts.iter().filter(|p| get(p, "type").as_str() == Some("text")).filter_map(|p| get(p, "text").as_str()).collect();
            Some(texts.join("\n"))
        }
        _ => None,
    }
}

/// The person's message in a completion request: `user_message.content` (the native client),
/// else the last user message.
pub fn user_text(body: &Value) -> String {
    let direct = get(body, "user_message");
    if is_dict(direct) {
        if let Some(text) = content_text(get(direct, "content")) {
            return text;
        }
    }
    let last = get(body, "messages").as_array().and_then(|m| m.iter().rev().find(|m| get(m, "role").as_str() == Some("user")).cloned());
    last.and_then(|m| content_text(get(&m, "content"))).unwrap_or_default()
}

fn local_origin(origin: &str) -> bool {
    let rest = origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")).unwrap_or("");
    let host = if rest.starts_with('[') { rest.split(']').next().map(|h| format!("{h}]")).unwrap_or_default() } else { rest.split(':').next().unwrap_or("").to_string() };
    ["127.0.0.1", "localhost", "[::1]"].contains(&host.to_ascii_lowercase().as_str())
}

/// Why this request may not run a command, before any login is asked: another site, or a body
/// that is not JSON (a form a page could send without asking).
pub fn refusal(headers: &Headers) -> Option<&'static str> {
    let site = header(headers, "sec-fetch-site").to_ascii_lowercase();
    if site == "cross-site" || site == "same-site" {
        return Some("cross_site");
    }
    let origin = header(headers, "origin");
    if !origin.is_empty() && !local_origin(origin) {
        return Some("cross_site");
    }
    if !header(headers, "content-type").to_ascii_lowercase().starts_with("application/json") {
        return Some("json_required");
    }
    None
}

/// The login opens the chat the request names: it is the person's own chat.
async fn owns_chat(host: &Host, headers: &Headers, chat_id: &str) -> Res<bool> {
    if chat_id.is_empty() {
        return Ok(false);
    }
    let path = format!("/api/v1/chats/{}", super::web::quote(chat_id));
    let ex = host.exchange("GET", &path, &auth_from(headers), None, super::CHAT_TIMEOUT).await?;
    Ok(ex.status == 200)
}

/// The chat Open WebUI would create for a new chat's first message (`is_new_chat` in its
/// main.py: `parent_id` null, no `chat_id`): the person's message and the reply's empty place,
/// so `declare_message` can write the answer. None for any other request.
pub fn new_chat_form(body: &Value, message_id: &str) -> Option<Value> {
    let new = body.get("parent_id").is_some_and(Value::is_null) && !truthy(get(body, "chat_id"));
    if !new { return None; }
    let history = turn_history(body, message_id)?;
    let user = &body["user_message"];
    let models: Vec<_> = history["messages"][user["id"].as_str()?]["childrenIds"].as_array()?.iter()
        .filter_map(|id| Some(history["messages"][id.as_str()?]["model"].clone())).collect();
    Some(json!({"chat": {
        "title": "New Chat", "models": models, "history": history,
        "messages": [{"role": "user", "content": user["content"]}], "tags": []
    }}))
}

/// Open WebUI sends the column index even for a single model. Preserve each placeholder on reload.
pub(super) fn turn_history(body: &Value, message_id: &str) -> Option<Value> {
    let mut user = body["user_message"].clone();
    let user_id = user["id"].as_str()?.to_owned();
    if user_id.is_empty() || message_id.is_empty() { return None; }
    let replies: Vec<Value> = match &body["message_ids"] {
        Value::Array(entries) => entries.clone(),
        Value::Object(entries) => entries.iter().map(|(model, id)| json!({"model_id":model,"message_id":id})).collect(),
        _ => vec![json!({"model_id":body["model"],"message_id":message_id})],
    };
    let mut nodes = serde_json::Map::new();
    let mut children = Vec::new();
    for entry in replies {
        let id = entry["message_id"].as_str()?;
        if id.is_empty() || id == user_id || nodes.contains_key(id) { return None; }
        let mut reply = json!({"id":id,"parentId":user_id,"childrenIds":[],"role":"assistant","content":"",
            "done":false,"model":entry["model_id"],"timestamp":user["timestamp"]});
        if !entry["modelIdx"].is_null() { reply["modelIdx"] = entry["modelIdx"].clone(); }
        nodes.insert(id.into(), reply);
        children.push(json!(id));
    }
    if !nodes.contains_key(message_id) { return None; }
    user["childrenIds"] = json!(children);
    nodes.insert(user_id, user);
    Some(json!({"currentId":message_id,"messages":nodes}))
}

/// The login and a JSON content type: without it Open WebUI answers 422 (final28p, request c7579318).
fn create_chat_headers(headers: &Headers) -> Headers {
    let mut sent = auth_from(headers);
    sent.insert("content-type".into(), json!("application/json"));
    sent
}

/// `POST /api/v1/chats/new` with `form`: the new chat's id, or empty when Open WebUI refused it.
pub(super) async fn create_chat(host: &Host, headers: &Headers, form: &Value) -> Res<String> {
    let ex = host.exchange("POST", "/api/v1/chats/new", &create_chat_headers(headers), Some(&dumps(form)), super::CHAT_TIMEOUT).await?;
    if ex.status != 200 {
        return Ok(String::new());
    }
    let created = super::view::loads_bytes(&ex.payload).unwrap_or(Value::Null);
    Ok(get(&created, "id").as_str().unwrap_or("").to_string())
}

fn failed(reason: &str) -> String {
    crate::language::trf!("Non ci sono riuscito: {}.", reason)
}

/// The host's answer to `command`, and whether a source was queued.
pub fn answer(ctx: &dsl::Ctx, home: &Path, command: Command, request: &str, model: &Value) -> (String, bool) {
    match command {
        Command::Learn(typed) if typed.trim().is_empty() => (earendel_i18n::tr(ss::LEARN_USAGE).to_string(), false),
        Command::Learn(typed) => {
            match dsl::enabled(ctx) {
                Ok(true) => {}
                Ok(false) => return (earendel_i18n::tr(ss::LEARN_OFF).to_string(), false),
                Err(e) => return (failed(&e.msg), false),
            }
            let source = match ss::gather(&ss::expand(&typed, home), sources::SOURCE_DIGEST_CHARS) {
                Ok(source) => source,
                Err(refusal) => return (ss::refused(&refusal, &typed), false),
            };
            match sources::queue_source(ctx, &source.label, &source.digest, request, model) {
                Ok(Some(_)) => (ss::queued(&source), true),
                Ok(None) => (earendel_i18n::tr(ss::LEARN_OFF).to_string(), false),
                Err(e) => (failed(&e.msg), false),
            }
        }
        Command::List => match sources::learned(ctx) {
            Ok(skills) => (ss::listing(&skills), false),
            Err(e) => (failed(&e.msg), false),
        },
        Command::Show(name) => match (sources::show(ctx, name.trim()), sources::awaiting_approval(ctx, name.trim())) {
            (Ok(found), Ok(awaiting)) => (ss::shown(&name, found, awaiting), false),
            (Err(e), _) | (_, Err(e)) => (failed(&e.msg), false),
        },
        Command::Approve(name) => match sources::approve(ctx, name.trim()) {
            Ok(approval) => (ss::approved(&name, approval), false),
            Err(e) => (failed(&e.msg), false),
        },
        Command::Forget(name) => match sources::forget(ctx, name.trim()) {
            Ok(removed) => (ss::forgotten(&name, &removed), false),
            Err(e) => (failed(&e.msg), false),
        },
    }
}

/// The skill drain (`learning_drain` in runtime_env.rs): idle-gated, under ADMISSION, cancelled
/// by the next request's `yield_learning`. Started after a `/learn` source is queued.
fn start_drain(host: &Arc<Host>) {
    use crate::developer_runtime::learn::native;
    use earendel_core::developer_skill_learning::{IDLE_POLL_S, IDLE_WAIT_S};
    let watched = host.clone();
    let idle = Box::new(move || watched.idle());
    let port = earendel_job::job_runner::Endpoint::parse(&crate::chat_agent::ollama_url()).map(|e| e.port).unwrap_or_else(|_| earendel_address::port());
    let setup = native::Setup { scripts: host.scripts.clone(), port, idle, lease: Some(host.admission.clone()), wait_s: IDLE_WAIT_S, poll_s: IDLE_POLL_S };
    let _ = native::start_drain(setup);
}

/// Answer the request when its message is one of the three commands; `false` otherwise.
pub async fn handle(host: &Arc<Host>, writer: &Writer, headers: &Headers, raw: &[u8], trace: &TraceRef) -> Res<bool> {
    let (message_id, mut chat_id, body) = ids_of(raw);
    let Some(body) = body else { return Ok(false) };
    let request = user_text(&body);
    let Some(command) = ss::command(&request) else { return Ok(false) };
    let mut refused = refusal(headers);
    // The first message of a new chat has no chat yet: the host makes it (F-031…F-038).
    if refused.is_none() && chat_id.is_empty() {
        if let Some(form) = new_chat_form(&body, &message_id) {
            chat_id = create_chat(host, headers, &form).await?;
        }
    }
    if refused.is_none() && !owns_chat(host, headers, &chat_id).await? {
        refused = Some("authentication_required");
    }
    if let Some(reason) = refused {
        trace.finish("failed");
        writer.write(&reply_json(403, &String::from_utf8(dumps(&json!({"reason": reason}))).unwrap_or_default())).await?;
        return Ok(true);
    }
    let ctx = dsl::Ctx::from_env(&host.scripts, &crate::developer_runtime::learn::native::today());
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    let model = get(&body, "model").clone();
    // Reading a folder of PDFs takes seconds: off the request thread.
    let (text, queued) = tokio::task::spawn_blocking(move || answer(&ctx, &home, command, &request, &model))
        .await
        .map_err(|e| Fail::new("RuntimeError", e.to_string()))?;
    let published = declare_message(host, &chat_id, &message_id, headers, &text, Declare::default()).await?;
    if queued {
        start_drain(host);
    }
    trace.finish(if published { "succeeded" } else { "failed" });
    if !published {
        // No saved reply to write into: the answer goes back as the request's error text.
        let detail = String::from_utf8(dumps(&json!({"detail": text}))).unwrap_or_default();
        writer.write(&reply_json(400, &detail)).await?;
        return Ok(true);
    }
    let status = String::from_utf8(dumps(&json!({"status": true, "chat_id": chat_id, "task_ids": []}))).unwrap_or_default();
    writer.write(&reply_json(200, &status)).await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("learn-source-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ctx(dir: &Path) -> dsl::Ctx {
        let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../scripts");
        dsl::Ctx {
            learned_dir: Some(dir.join("learned").to_string_lossy().into_owned()),
            home: dir.join("home"),
            usage_default: dir.join("usage.json"),
            settings: None,
            module_dir: scripts.clone(),
            skills_dir: scripts.join("developer-skills"),
            today: "2026-10-30".into(),
            ..dsl::Ctx::default()
        }
    }

    #[test]
    fn the_message_is_read_from_the_native_client_or_the_last_user_turn() {
        assert_eq!(user_text(&json!({"user_message": {"content": "/guide"}, "messages": [{"role": "user", "content": "x"}]})), "/guide");
        let parts = json!({"messages": [{"role": "user", "content": "prima"}, {"role": "assistant", "content": "a"},
            {"role": "user", "content": [{"type": "text", "text": "/learn ~/m"}, {"type": "image_url", "image_url": {}}]}]});
        assert_eq!(user_text(&parts), "/learn ~/m");
        assert_eq!(user_text(&json!({})), "");
    }

    #[test]
    fn learn_queues_list_shows_and_forget_deletes() {
        let dir = tmp("answer");
        let c = ctx(&dir);
        let home = dir.join("home");
        std::fs::create_dir_all(home.join("Documenti/manuale")).unwrap();
        std::fs::write(home.join("Documenti/manuale/registri.md"), "# Registri\nCTRL a 0x10 abilita il sensore.").unwrap();
        let (text, queued) = answer(&c, &home, Command::Learn("~/Documenti/manuale".into()), "/learn ~/Documenti/manuale", &json!("medium"));
        assert!(queued, "{text}");
        assert!(text.starts_with("Ho letto 1 file da «manuale»."), "{text}");
        assert!(dir.join("learned/pending/source-manuale.json").is_file());
        let (text, queued) = answer(&c, &home, Command::Learn("~/Documenti/altro".into()), "/learn ~/Documenti/altro", &json!("medium"));
        assert_eq!((text.as_str(), queued), ("Non trovo «~/Documenti/altro» su questo Mac.", false));
        assert_eq!(answer(&c, &home, Command::Learn(" ".into()), "/learn", &json!("m")).0, ss::LEARN_USAGE);
        assert!(answer(&c, &home, Command::List, "/guide", &json!("m")).0.starts_with("Nessuna guida imparata."));
        assert!(answer(&c, &home, Command::Forget("sensor-registers".into()), "/dimentica sensor-registers", &json!("m")).0.starts_with("Non c'è"));
        let mut off = ctx(&dir);
        off.switch = "0".into();
        assert_eq!(answer(&off, &home, Command::Learn("~/Documenti/manuale".into()), "/learn ~/Documenti/manuale", &json!("m")), (ss::LEARN_OFF.to_string(), false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// final28p, request c7579318: `POST /api/v1/chats/new` answered 422 without a JSON content type.
    #[test]
    fn the_new_chat_is_posted_as_json_with_the_login_only() {
        let h = |pairs: &[(&str, &str)]| -> Headers { pairs.iter().map(|(k, v)| (k.to_string(), json!(v))).collect() };
        let sent = create_chat_headers(&h(&[("authorization", "Bearer t"), ("cookie", "token=t"), ("origin", "http://127.0.0.1:47321"),
                                            ("content-type", "text/plain")]));
        assert_eq!(sent, h(&[("authorization", "Bearer t"), ("cookie", "token=t"), ("content-type", "application/json")]));
    }

    #[test]
    fn only_a_json_request_from_this_mac_may_run_a_command() {
        let h = |pairs: &[(&str, &str)]| -> Headers { pairs.iter().map(|(k, v)| (k.to_string(), json!(v))).collect() };
        let json_type = ("content-type", "application/json");
        assert_eq!(refusal(&h(&[json_type])), None, "the native app");
        assert_eq!(refusal(&h(&[json_type, ("origin", "http://127.0.0.1:47321"), ("sec-fetch-site", "same-origin")])), None, "the chat's own page");
        assert_eq!(refusal(&h(&[json_type, ("origin", "https://evil.example"), ("sec-fetch-site", "cross-site")])), Some("cross_site"));
        assert_eq!(refusal(&h(&[json_type, ("origin", "https://evil.example")])), Some("cross_site"), "an old browser without Sec-Fetch-Site");
        assert_eq!(refusal(&h(&[json_type, ("sec-fetch-site", "same-site")])), Some("cross_site"), "another port's page");
        assert_eq!(refusal(&h(&[("content-type", "text/plain")])), Some("json_required"), "a form a page can send");
        assert_eq!(refusal(&h(&[])), Some("json_required"));
    }

    #[test]
    fn early_history_keeps_each_selected_models_column_on_reload() {
        let body = json!({"model":"m","parent_id":null,"user_message":{"role":"user","id":"u","content":"hello"},
            "message_ids":[{"model_id":"m","message_id":"a","modelIdx":0},{"model_id":"m","message_id":"b","modelIdx":1}]});
        let chat = &new_chat_form(&body, "a").unwrap()["chat"];
        assert_eq!(chat["history"]["messages"]["u"]["childrenIds"], json!(["a","b"]));
        assert_eq!(chat["history"]["messages"]["b"]["modelIdx"], 1);
        assert_eq!(chat["models"], json!(["m","m"]));
    }

    /// Live F-031…F-038: a «/» command as the first message of a new session failed in the same
    /// second. A new chat has no id yet (Open WebUI creates it while it handles the completion, which
    /// the command never reaches), so the host creates it: the person's message and the reply's place.
    #[test]
    fn a_command_opening_a_new_chat_gets_its_chat() {
        let user = json!({"id": "u1", "parentId": null, "childrenIds": [], "role": "user", "content": "/guide", "timestamp": 5});
        let body = json!({"model": "qwen3.5:9b", "parent_id": null, "id": "a1", "user_message": user.clone(),
                          "messages": [{"role": "user", "content": "/guide"}]});
        let form = new_chat_form(&body, "a1").expect("a new chat");
        let chat = &form["chat"];
        assert_eq!(chat["history"]["currentId"], json!("a1"));
        assert_eq!(chat["history"]["messages"]["u1"]["childrenIds"], json!(["a1"]));
        assert_eq!(chat["history"]["messages"]["u1"]["content"], json!("/guide"));
        let reply = &chat["history"]["messages"]["a1"];
        assert_eq!((reply["role"].clone(), reply["parentId"].clone(), reply["model"].clone()), (json!("assistant"), json!("u1"), json!("qwen3.5:9b")));
        assert_eq!(chat["messages"], json!([{"role": "user", "content": "/guide"}]));
        assert_eq!(chat["models"], json!(["qwen3.5:9b"]));
        // An existing chat, a reply without its id, or a follow-up turn is not a new chat.
        let mut existing = body.clone();
        existing["chat_id"] = json!("c1");
        assert!(new_chat_form(&existing, "a1").is_none());
        assert!(new_chat_form(&body, "").is_none());
        let mut later = body.clone();
        later["parent_id"] = json!("u0");
        assert!(new_chat_form(&later, "a1").is_none());
    }

    #[test]
    fn the_commands_are_answered_before_routing() {
        use crate::task_loop::{completion::complete_traced, testing, view};

        let dir = testing::scratch("learn-command-routing");
        let (host, _) = testing::host_with(&dir, testing::quiet_services(), Box::new(|call| {
            assert!(!call.headers.contains_key("x-earendel-project-grant"));
            match (call.method.as_str(), call.path.as_str()) {
                ("GET", "/api/v1/chats/chat") => testing::ok(200, &dumps(&json!({
                    "chat": {"history": {"messages": {"reply": {"role":"assistant", "content":""}}}}
                }))),
                ("POST", "/api/v1/chats/chat") => {
                    let saved: Value = serde_json::from_slice(call.body.as_ref().unwrap()).unwrap();
                    assert_eq!(saved["chat"]["history"]["messages"]["reply"]["content"], earendel_i18n::tr(ss::LEARN_USAGE));
                    testing::ok(200, b"true")
                }
                ("POST", "/api/v1/chats/chat/messages/reply/event") => testing::ok(200, b"true"),
                ("GET", "/api/v1/auths/") => testing::ok(200, br#"{"id":"native-command-owner"}"#),
                _ => panic!("unexpected call during local command: {} {}", call.method, call.path),
            }
        }));
        let model = "cloud/chatgpt/test";
        let account = crate::cloud_gate::account_key("native-command-owner");
        let owner = dir.join(&account);
        std::fs::create_dir(&owner).unwrap();
        testing::run(&host, async {
            for project in [false, true] {
                for text in ["/learn", "/guide", "/approva", "/dimentica"] {
                    let body = json!({"chat_id":"chat","id":"reply","user_message":{"role":"user","content":text}});
                    let mut headers = view::header_map("POST / HTTP/1.1\r\nContent-Type: application/json\r\n");
                    headers.insert("authorization".into(), json!("Bearer test"));
                    let grant = (project && text == "/learn").then(|| {
                        crate::cloud_projects::turn::issue(&account, "reply", &owner.join("project"), model,
                            crate::cloud_projects::turn::Scope::New, false, text).unwrap()
                    });
                    if project {
                        headers.insert("x-earendel-project-grant".into(), json!(grant.as_deref().unwrap_or("unused-grant")));
                    }
                    // Exercise the refusal path for commands that could modify the skill collection.
                    if text != "/learn" {
                        headers.insert("sec-fetch-site".into(), json!("cross-site"));
                    }
                    let out = Writer::buffer();
                    complete_traced(&host, &out, "/api/chat/completions", &headers, dumps(&body), &host.new_trace(Some(&body))).await.unwrap();
                    let bytes = out.written().await;
                    let response = String::from_utf8_lossy(&bytes);
                    if text == "/learn" {
                        assert!(response.starts_with("HTTP/1.1 200") && response.contains("task_ids"), "{response}");
                        if let Some(token) = grant {
                            assert!(crate::cloud_projects::turn::target(&account, "reply", model, &token, text).is_err());
                        }
                    } else {
                        assert!(response.starts_with("HTTP/1.1 403") && response.contains("cross_site"), "{response}");
                    }
                }
            }
        });
        std::fs::remove_dir_all(dir).unwrap();
    }
}
