//! What the person asks Arc to remember, in Earendel's own chat, by today's rules (`completion.rs`
//! 559, `personal_memory::keep_explicit`, the `ricorda` tool of `session_search`): «salva in memoria
//! che …» keeps a confirmed entry before the answer, which reads it; «ricorda che …» and the model's
//! `ricorda` tool only propose one, and the answer carries a `memory` card (§3.6): allow confirms it
//! (with the person's edit), deny removes it, no answer leaves it for the Memoria page. The card stays
//! pending after the turn. A chat with Memoria off keeps and proposes nothing and has no tool.
//! The engine is a loopback fake that keeps the requests.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::personal_memory;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Lists `qwen3.5:9b`. A request whose last user message says «[tool]» and has no tool result yet
/// gets a `ricorda` call; every other request gets «Ok.».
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
            let message = if last_user.contains("[tool]") && !answered {
                json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "ricorda", "arguments": {"testo": "Uso Vim (memo-7006)"}}}]})
            } else {
                json!({"role": "assistant", "content": "Ok."})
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

/// What one sent message left: the first model request, the answer, and the conversation's cards.
struct Sent {
    request: Value,
    answer: Value,
    cards: Vec<Value>,
}

impl Sent {
    fn system(&self) -> String {
        self.request["messages"][0]["content"].as_str().unwrap_or("").to_string()
    }
    fn tools(&self) -> Vec<String> {
        self.request["tools"].as_array().into_iter().flatten().filter_map(|t| t["function"]["name"].as_str().map(str::to_string)).collect()
    }
    /// The `memory` cards of this answer.
    fn memory_cards(&self) -> Vec<Value> {
        let ids: Vec<&str> = self.answer["parts"].as_array().into_iter().flatten().filter_map(|p| p["approval_id"].as_str()).collect();
        self.cards.iter().filter(|c| c["kind"] == "memory" && ids.contains(&c["id"].as_str().unwrap_or(""))).cloned().collect()
    }
}

async fn send(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, conv: &str, cmid: &str, text: &str) -> Sent {
    let before = seen.lock().unwrap().len();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": cmid, "text": text})).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let request = seen.lock().unwrap()[before].clone();
    let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    Sent { request, answer, cards: snap["approvals"].as_array().cloned().unwrap_or_default() }
}

async fn new_chat(svc: &ChatService) -> String {
    let (_, conv) = call(svc, "POST", "/conversations", json!({})).await;
    conv["id"].as_str().unwrap().to_string()
}

fn entry<'a>(memory: &'a personal_memory::Memory, mark: &str) -> Option<&'a personal_memory::Entry> {
    memory.entries.iter().find(|e| e.text.contains(mark))
}

#[tokio::test]
async fn what_the_person_asks_to_remember_is_kept_or_proposed_with_a_card() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-memoria-save-{}", std::process::id()));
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
    let profile = personal_memory::path_for_user("test-person");

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let config = Config { person_memory: Some(Arc::new(earendel_host::chat_v1::onboarding::HostMemory)), ..Config::default() };
    let svc = ChatService::open(&dir.join("chat"), config, Arc::new(runner)).unwrap();
    let conv = new_chat(&svc).await;

    // «salva in memoria che …»: confirmed before the answer, which reads it. No card. On a new Mac
    // (no profile yet) the first save makes the profile.
    let saved = send(&svc, &seen, &conv, "m1", "Salva in memoria che uso Zed come editor (memo-7001)").await;
    let kept = personal_memory::load(&profile).unwrap();
    assert!(entry(&kept, "memo-7001").is_some_and(|e| e.confirmed), "{:?}", kept.entries);
    assert!(saved.system().contains("memo-7001"), "this answer reads it: {}", saved.system());
    assert!(saved.memory_cards().is_empty(), "nothing to confirm");
    assert!(saved.tools().contains(&"ricorda".to_string()), "the tool is offered with Memoria on: {:?}", saved.tools());

    // «ricorda che …»: only proposed; the model is told so; a card, still pending after the turn.
    let proposed = send(&svc, &seen, &conv, "m2", "Ricorda che preferisco il tè (memo-7002)").await;
    let kept = personal_memory::load(&profile).unwrap();
    let pending = entry(&kept, "memo-7002").expect("proposed");
    assert!(!pending.confirmed);
    assert!(!proposed.system().contains("- preferisco il tè"), "a proposal is not in the profile's lines");
    assert!(proposed.system().contains("<memoria>") && proposed.system().contains("memo-7002"), "the proposal's note: {}", proposed.system());
    let cards = proposed.memory_cards();
    assert_eq!(cards.len(), 1, "{:?}", proposed.cards);
    assert_eq!((cards[0]["status"].as_str(), cards[0]["text"].as_str()), (Some("pending"), Some(pending.text.as_str())), "pending after the turn");

    // The same proposal again (a regenerate says it again): one entry, one card.
    let (status, again) = call(&svc, "POST", &format!("/messages/{}/regenerate", proposed.answer["id"].as_str().unwrap()), json!({"client_message_id": "r2"})).await;
    assert_eq!(status, 202, "{again}");
    let regenerated = ended(&svc, &conv, again["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(regenerated["status"], "complete");
    let kept = personal_memory::load(&profile).unwrap();
    assert_eq!(kept.entries.iter().filter(|e| e.text.contains("memo-7002")).count(), 1);
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let pending_cards = snap["approvals"].as_array().unwrap().iter().filter(|c| c["kind"] == "memory" && c["status"] == "pending").count();
    assert_eq!(pending_cards, 1, "{snap}");

    // Allow with the person's words: the entry is confirmed with them.
    let card = cards[0]["id"].as_str().unwrap();
    let (status, answered) =
        call(&svc, "POST", &format!("/approvals/{card}"), json!({"answer_id": "a1", "allow": true, "text": "Preferisco il tè verde (memo-7002)"})).await;
    assert_eq!((status, answered["status"].as_str()), (200, Some("answered")), "{answered}");
    let kept = personal_memory::load(&profile).unwrap();
    let confirmed = entry(&kept, "memo-7002").unwrap();
    assert_eq!((confirmed.text.as_str(), confirmed.confirmed), ("Preferisco il tè verde (memo-7002)", true));

    // Deny: the proposal is removed.
    let refused = send(&svc, &seen, &conv, "m3", "Ricorda che odio le riunioni (memo-7003)").await;
    let card = refused.memory_cards()[0]["id"].as_str().unwrap().to_string();
    call(&svc, "POST", &format!("/approvals/{card}"), json!({"answer_id": "a2", "allow": false})).await;
    assert!(entry(&personal_memory::load(&profile).unwrap(), "memo-7003").is_none(), "denied: removed");

    // The model's own `ricorda` tool: a proposal and a card. In another chat: within five minutes of
    // what the person said in this one, today's tool adds nothing (`personal_memory::TURN_S`).
    let other = new_chat(&svc).await;
    let tool = send(&svc, &seen, &other, "m1", "Tienilo presente [tool]").await;
    assert!(entry(&personal_memory::load(&profile).unwrap(), "memo-7006").is_some_and(|e| !e.confirmed));
    assert_eq!(tool.memory_cards().len(), 1, "{:?}", tool.cards);

    // Ten proposals waiting: «ricorda che» proposes nothing, the model is told why, no card.
    let mut full = personal_memory::load(&profile).unwrap();
    for n in 0..10 {
        let _ = full.add(&format!("Proposta {n} (memo-80{n:02})"), "proposal", false, 1);
    }
    personal_memory::save(&profile, &full).unwrap();
    let refused = send(&svc, &seen, &conv, "m5", "Ricorda che vado in bici (memo-7007)").await;
    assert!(entry(&personal_memory::load(&profile).unwrap(), "memo-7007").is_none());
    assert!(refused.system().contains("<memoria>"), "the refusal's note: {}", refused.system());
    assert!(refused.memory_cards().is_empty());

    // Memoria off for a chat: nothing kept or proposed, no tool.
    let off = new_chat(&svc).await;
    call(&svc, "PATCH", &format!("/conversations/{off}"), json!({"personal_memory": false})).await;
    let quiet = send(&svc, &seen, &off, "m1", "Salva in memoria che uso Emacs (memo-7005)").await;
    assert!(entry(&personal_memory::load(&profile).unwrap(), "memo-7005").is_none());
    assert!(!quiet.tools().contains(&"ricorda".to_string()), "{:?}", quiet.tools());
    assert!(quiet.memory_cards().is_empty());

    // A temporary chat writes nothing to the profile (1.39.0): «salva in memoria», «ricorda» and the
    // tool keep and propose nothing, no card, and the model is told so. It still reads the profile.
    let (_, temporary) = call(&svc, "POST", "/conversations", json!({"temporary": true})).await;
    let temporary = temporary["id"].as_str().unwrap().to_string();
    let before = std::fs::read(&profile).unwrap();
    let saved = send(&svc, &seen, &temporary, "m1", "Salva in memoria che uso Helix (memo-7008)").await;
    assert!(saved.system().contains("memo-7001"), "it reads the profile: {}", saved.system());
    assert!(saved.system().contains("<memoria>") && saved.system().contains("temporan"), "the model is told: {}", saved.system());
    assert!(!saved.tools().contains(&"ricorda".to_string()), "{:?}", saved.tools());
    let proposed = send(&svc, &seen, &temporary, "m2", "Ricorda che bevo caffè (memo-7009)").await;
    assert!(proposed.system().contains("<memoria>") && proposed.system().contains("temporan"), "{}", proposed.system());
    let tool = send(&svc, &seen, &temporary, "m3", "Tienilo presente [tool]").await;
    for sent in [&saved, &proposed, &tool] {
        assert!(sent.memory_cards().is_empty(), "{:?}", sent.cards);
    }
    assert_eq!(std::fs::read(&profile).unwrap(), before, "the profile is unchanged");
    // Saving it (1.41.0) writes nothing it refused and leaves its messages as they were.
    let (_, kept_before) = call(&svc, "GET", &format!("/conversations/{temporary}"), Value::Null).await;
    let (status, saved) = call(&svc, "POST", &format!("/conversations/{temporary}/save"), json!({})).await;
    assert_eq!(status, 201, "{saved}");
    let (_, kept_after) = call(&svc, "GET", &format!("/conversations/{}", saved["id"].as_str().unwrap()), Value::Null).await;
    let texts = |snap: &Value| -> Vec<(Value, Value, Value)> {
        snap["messages"].as_array().unwrap().iter().map(|m| (m["id"].clone(), m["parts"].clone(), m["status"].clone())).collect()
    };
    assert_eq!(texts(&kept_after), texts(&kept_before));
    assert_eq!(std::fs::read(&profile).unwrap(), before, "the profile is unchanged after saving");
    let _ = std::fs::remove_dir_all(&dir);
}
