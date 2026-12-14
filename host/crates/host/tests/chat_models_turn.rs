//! The person's Workspace models in a turn of the new chat (contract 1.37.0), as b17's Open WebUI
//! runs one (oracle-b17 MODELS.md, cases base, A, B): the engine gets the base model; the model's
//! prompt, its variables filled in, comes first in the system message, then `\n`, then the base's
//! whole system message; each of its parameters the chat does not set fills the options. Its context
//! and keep-alive are the base's. Its tools are the base's here because this Open WebUI has no bridge;
//! the built-ins the bridge adds are tested in chat_builtins_turn.rs. A Workspace model that cannot be read fails the turn with the reason,
//! never runs as its base without its prompt. The answer keeps the model the person chose.

use earendel_chat::service::OpenWebUi;
use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::personal_memory;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Lists `qwen3.5:9b`. A last user message with «[view:ID]» and no tool result yet gets a call of
/// `view_skill` with that id; every other request gets «Ok.».
fn engine() -> (u16, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut len) = (String::new(), 0usize);
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; len];
            let _ = reader.read_exact(&mut body);
            let whole = |stream: &mut std::net::TcpStream, v: Value| {
                let text = v.to_string();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(text.as_bytes());
            };
            if first.starts_with("GET /api/tags") {
                whole(&mut stream, json!({"models": [{"name": "qwen3.5:9b", "model": "qwen3.5:9b", "details": {"format": "gguf", "family": "qwen"}}]}));
                continue;
            }
            if !first.starts_with("POST /api/chat") {
                whole(&mut stream, json!({}));
                continue;
            }
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            kept.lock().unwrap().push(request.clone());
            let messages = request["messages"].as_array().cloned().unwrap_or_default();
            let last_user = messages.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
            let answered = messages.iter().any(|m| m["role"] == "tool");
            let asked = last_user.split("[view:").nth(1).and_then(|rest| rest.split(']').next()).map(str::to_string);
            let message = match asked {
                _ if last_user.contains("[now]") && !answered => json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "get_current_timestamp", "arguments": {}}}]}),
                Some(id) if !answered => json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "view_skill", "arguments": {"id": id}}}]}),
                _ => json!({"role": "assistant", "content": "Ok."}),
            };
            let lines = format!(
                "{}\n{}\n",
                json!({"message": message, "done": false}),
                json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
            );
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", lines.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(lines.as_bytes());
        }
    });
    (port, seen)
}

async fn call(svc: &ChatService, method: &str, path: &str, body: Value) -> (u16, Value) {
    let headers = vec![("Authorization".into(), format!("Bearer {}", svc.token())), ("Content-Type".into(), "application/json".into())];
    let body = if body.is_null() { Vec::new() } else { serde_json::to_vec(&body).unwrap() };
    let reply = svc.handle(Request { method: method.into(), target: format!("{}{path}", api::BASE), headers, body }).await;
    match reply.body {
        Body::Bytes(b) => (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null)),
        Body::Stream(_) => (reply.status, Value::Null),
    }
}

async fn ended(svc: &ChatService, conv: &str, id: &str) -> Value {
    for _ in 0..400 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn did not end");
}

/// A send: how its answer ended and the requests its turn made.
async fn send(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, conv: &str, body: Value) -> (Value, Vec<Value>) {
    let before = seen.lock().unwrap().len();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), body).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    (answer, seen.lock().unwrap()[before..].to_vec())
}

async fn new_chat(svc: &ChatService) -> String {
    let (_, conv) = call(svc, "POST", "/conversations", json!({})).await;
    conv["id"].as_str().unwrap().to_string()
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"].as_str().unwrap_or("").to_string()
}

fn tool_names(request: &Value) -> Vec<String> {
    request["tools"].as_array().map(|t| t.iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()).unwrap_or_default()
}

/// Open WebUI's single-model route as 0.11.4 answers the host's (admin) session; no skills.
struct FakeWebUi;

impl OpenWebUi for FakeWebUi {
    fn get(&self, path: &str) -> Result<Value, String> {
        let model = |id: &str, active: bool| json!({"id": id, "user_id": "u-admin", "base_model_id": "qwen3.5:9b", "name": "Reviewer",
            "params": {"system": "You review code for {{USER_NAME}} in {{chat.variables.language | text:default=Rust}}.", "temperature": 0.3, "top_k": 20, "num_ctx": 999, "keep_alive": 5, "think": true},
            "meta": {"description": "Reviews code", "skillIds": ["brevity"]}, "access_grants": [], "is_active": active, "updated_at": 1, "created_at": 1, "write_access": true});
        match path {
            "/api/v1/skills/" => Ok(json!([])),
            "/api/v1/models/model?id=reviewer" => Ok(model("reviewer", true)),
            "/api/v1/models/model?id=asleep" => Ok(model("asleep", false)),
            "/api/v1/models/model?id=elsewhere" => Ok(json!({"id": "elsewhere", "base_model_id": "llama3:8b", "params": {}, "meta": {}, "is_active": true})),
            _ => Err("HTTP Error 404: Not Found".into()),
        }
    }
}

/// The host's own reading: Open WebUI's server down or starting, its database there (`model_row`
/// from the `model` table), a model with Max Tokens and a stop word as the editor saves them.
struct DatabaseOnly;

impl OpenWebUi for DatabaseOnly {
    fn get(&self, _path: &str) -> Result<Value, String> {
        Err("<urlopen error [Errno 61] Connection refused>".into())
    }
    fn model_row(&self, id: &str) -> Result<Option<Value>, String> {
        Ok((id == "reviewer").then(|| json!({"id": "reviewer", "base_model_id": "qwen3.5:9b", "name": "Reviewer", "is_active": true, "meta": {},
            "params": {"system": "You review code for {{USER_NAME}} in {{chat.variables.language | text:default=Rust}}.", "temperature": 0.3, "max_tokens": 77, "stop": ["END"]}})))
    }
}

struct DownWebUi;

impl OpenWebUi for DownWebUi {
    fn get(&self, _path: &str) -> Result<Value, String> {
        Err("<urlopen error [Errno 61] Connection refused>".into())
    }
}

#[tokio::test]
async fn a_workspace_model_runs_on_its_base_with_its_prompt_and_parameters() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-models-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects, memory) = (dir.join("support"), dir.join("home"), dir.join("projects"), dir.join("memory"));
    for d in [&support, &home, &projects, &memory] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var(personal_memory::ENV, &memory);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();
    let open = |name: &str, webui: Arc<dyn OpenWebUi>| {
        let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
        ChatService::open(&dir.join(name), Config { open_webui: Some(webui), ..Config::default() }, Arc::new(runner)).unwrap()
    };
    let svc = open("chat", Arc::new(FakeWebUi));
    let (status, _) = call(&svc, "PATCH", "/settings", json!({"person": {"name": "Ada"}})).await;
    assert_eq!(status, 200);

    // The base, then the Workspace model on it, in chats alike.
    let base_chat = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &base_chat, json!({"client_message_id": "b1", "text": "Review this: x = 1", "model": "qwen3.5:9b"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let base = calls[0].clone();
    let chat = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &chat, json!({"client_message_id": "r1", "text": "Review this: x = 1", "model": "reviewer"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert_eq!(answer["model"], "reviewer", "the answer keeps the model chosen");
    let custom = &calls[0];
    assert_eq!(custom["model"], "qwen3.5:9b", "the engine runs the base");
    assert_eq!(system(custom), format!("You review code for Ada in Rust.\n{}", system(&base)), "the prompt first, its variables filled in");
    assert_eq!(custom["options"]["temperature"], json!(0.3));
    assert_eq!(custom["options"]["top_k"], json!(20));
    for kept in ["num_ctx", "num_predict"] {
        assert_eq!(custom["options"][kept], base["options"][kept], "{kept}: the base's");
    }
    assert_eq!(custom["keep_alive"], base["keep_alive"]);
    assert_eq!(custom["think"], base["think"], "a level is the chat's, not the model's");
    assert_eq!(tool_names(custom), tool_names(&base), "the base's tools: no bridge here");

    // The chat's own Controls win name by name; its prompt stays where the base's goes.
    let (status, body) = call(&svc, "PATCH", &format!("/conversations/{chat}"), json!({"system_prompt": "Chat prompt.", "params": {"temperature": 0.9}, "variables": {"language": "Go"}})).await;
    assert_eq!(status, 200, "{body}");
    let (_, calls) = send(&svc, &seen, &chat, json!({"client_message_id": "r2", "text": "Again", "model": "reviewer"})).await;
    let s = system(&calls[0]);
    assert!(s.starts_with("You review code for Ada in Go.\n"), "{s}");
    assert!(earendel_host::chat_v1::context::OWN_PROMPT_LEAD.iter().any(|l| s.contains(&format!("\n\n{l}\nChat prompt."))), "{s}");
    assert_eq!(calls[0]["options"]["temperature"], json!(0.9));
    assert_eq!(calls[0]["options"]["top_k"], json!(20));
    // The person's own message: the engine keeps its level as the one they chose (2026-12-11).
    assert_eq!(calls[0]["options"][earendel_job::ollama::PERSON_MARK], json!(true));

    // Switched off, gone from Open WebUI, on a base the host does not serve, or Open WebUI down: the
    // turn fails saying why, and the engine is not asked.
    for (id, webui, words) in [
        ("asleep", Arc::new(FakeWebUi) as Arc<dyn OpenWebUi>, "asleep"),
        ("elsewhere", Arc::new(FakeWebUi) as Arc<dyn OpenWebUi>, "llama3:8b"),
        ("reviewer", Arc::new(DownWebUi) as Arc<dyn OpenWebUi>, "Connection refused"),
    ] {
        let svc = open(&format!("chat-{id}-{words}").replace(' ', "-").replace(':', "-"), webui);
        let c = new_chat(&svc).await;
        let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": "x1", "text": "Ciao", "model": id})).await;
        assert_eq!(answer["status"], "failed", "{id}: {answer}");
        assert!(answer.to_string().contains(words), "{id}: {answer}");
        assert!(calls.is_empty(), "{id}: no engine call");
    }
    // Not a Workspace model (an old import's name): the default answers, as before.
    let c = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": "g1", "text": "Ciao", "model": "ghost"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert_eq!(calls[0]["model"], "qwen3.5:9b");

    // A chat that does not fit the base's context (qwen3.5:9b, 32K) is refused as the base refuses
    // it, before the engine is asked: never sent at another model's context to be cut there. Today's
    // b17 counted a Workspace model at 262144 (Earendel's filter keys on the id) and left the refusal
    // to the engine (MODELS.md).
    let long = "parola ".repeat(6_000);
    let mut refusals = Vec::new();
    for (n, id) in ["qwen3.5:9b", "reviewer"].into_iter().enumerate() {
        let c = new_chat(&svc).await;
        let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": format!("long{n}"), "text": long, "model": id})).await;
        assert_eq!(answer["status"], "failed", "{id}: {answer}");
        assert!(calls.is_empty(), "{id}: no engine call");
        refusals.push(answer["error"].clone());
    }
    let too_long = json!(earendel_i18n::tr(earendel_chat_tools::context::TOO_LONG));
    assert_eq!(refusals, [too_long.clone(), too_long], "the base's refusal for both");

    // Open WebUI's server down, its database readable: the turn runs as it would with it up. Its
    // Max Tokens bounds the answer and its stop word ends it, as Open WebUI's Ollama route maps them.
    let svc = open("chat-database-only", Arc::new(DatabaseOnly));
    let (status, _) = call(&svc, "PATCH", "/settings", json!({"person": {"name": "Ada"}})).await;
    assert_eq!(status, 200);
    let c = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": "d1", "text": "Review this: x = 1", "model": "reviewer"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert_eq!(calls[0]["model"], "qwen3.5:9b");
    assert_eq!(system(&calls[0]), format!("You review code for Ada in Rust.\n{}", system(&base)));
    assert_eq!(calls[0]["options"]["num_predict"], json!(77));
    assert_eq!(calls[0]["options"]["stop"], json!(["END"]));
    let c = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": "d2", "text": "Ciao", "model": "ghost"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert_eq!(calls[0]["model"], "qwen3.5:9b");
    let _ = std::fs::remove_dir_all(&dir);
}
