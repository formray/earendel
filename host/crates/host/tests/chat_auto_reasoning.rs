//! 6a's live loop on 5178 (2026-12-06, real engine, Qwen4-35B-A3B in the Heavy slot): a question sent with
//! Auto, nothing chosen, while the composer read «Auto · Qwen4 35B-A3B Q8 · High» («Uses High in chat»).
//! The answer had no thinking and opened with a wrong time it then corrected («7:07… no aspetta»): the
//! host decided Auto per message (`automatic_level`: a short question, off) and never applied the level
//! the page showed, the model family's `chat_default` in the engine's table (Qwen4: «high», because its
//! template writes the level as the prompt's first line, thinking.rs), nor the person's own default in
//! Settings. 0.5's page sent that default itself (loader.js `fallback`); the new page sends no level.
//!
//! The recorded turn replayed against a loopback engine that answers the table, the working model and
//! the chat call; the chat call it receives is checked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const QUESTION: &str = "Ho un treno alle 7:42 e ci metto 25 minuti a piedi in stazione, piu 10 per fare il biglietto. A che ora devo uscire di casa, con 5 minuti di margine? Spiegami il conto.";
const HEAVY: &str = "qwen3.6:35b-coding";

/// The engine: `/earendel/downloads` (Heavy is the working model), `/earendel/reasoning` (Heavy's row
/// as the engine describes Qwen4: `chat_default` high) and `/api/chat`, whose bodies are kept.
fn engine(muse: bool) -> (u16, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let kept = kept.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut len) = (String::new(), 0usize);
                if reader.read_line(&mut first).is_err() {
                    return;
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
                let reply = |stream: &mut std::net::TcpStream, ctype: &str, text: String| {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(text.as_bytes());
                };
                if first.starts_with("GET /earendel/downloads") {
                    return reply(&mut stream, "application/json", json!({"working": HEAVY}).to_string());
                }
                if first.starts_with("GET /earendel/reasoning") {
                    let row = json!({"family": "qwen4", "control": "effort", "named_levels": true, "chat_default": "high", "job_default": "auto",
                        "levels": [{"id": "spento"}, {"id": "low"}, {"id": "high"}, {"id": "xhigh"}]});
                    let row = if muse {
                        earendel_core::thinking::describe(earendel_core::thinking::FAMILIES.iter()
                            .find(|f| f.id == "muse-glimmer").unwrap())
                    } else { row };
                    return reply(&mut stream, "application/json", json!({"models": {HEAVY: row}}).to_string());
                }
                if !first.starts_with("POST /api/chat") {
                    return reply(&mut stream, "application/json", "{}".into());
                }
                kept.lock().unwrap().push(serde_json::from_slice(&body).unwrap_or(Value::Null));
                let lines = format!(
                    "{}\n{}\n",
                    json!({"message": {"role": "assistant", "content": "Alle 7:02."}, "done": false}),
                    json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
                );
                reply(&mut stream, "application/x-ndjson", lines)
            });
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

async fn ended(svc: &ChatService, conv: &str, id: &str) -> (Value, Value) {
    for _ in 0..2400 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return (m, snap);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn did not end");
}

async fn turn(dir: &std::path::Path, settings: Value, send: Value) -> (Value, Value) {
    local_turn(dir, settings, send, false).await
}

async fn local_turn(dir: &std::path::Path, settings: Value, send: Value, muse: bool) -> (Value, Value) {
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine(muse);
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_LANGUAGE", "it");
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{port}"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();
    let runner = ArcRunner { projects, engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    if !settings.is_null() {
        let (status, body) = call(&svc, "PATCH", "/settings", settings).await;
        assert_eq!(status, 200, "{body}");
    }
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    // As the page sent it: Auto, no model and no level.
    let mut body = json!({"client_message_id": "c1", "text": QUESTION});
    if let Value::Object(extra) = send {
        body.as_object_mut().unwrap().extend(extra);
    }
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), body).await;
    assert_eq!(status, 202, "{sent}");
    let (answer, _) = ended(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let calls = seen.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "one chat call: {calls:?}");
    // What the answer records reads back the same from the store (1.52.0).
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let stored = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == answer["id"]).cloned().unwrap();
    assert_eq!(stored["reasoning"], answer["reasoning"], "{stored}");
    (calls[0].clone(), answer)
}

#[tokio::test]
async fn auto_holds_the_level_the_page_shows() {
    let base = std::env::temp_dir().join(format!("earendel-chat-auto-reasoning-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let base = base.canonicalize().unwrap();

    // Nothing chosen anywhere: the model's own chat default, «high» for Qwen4.
    let (chat, answer) = turn(&base.join("table"), Value::Null, Value::Null).await;
    assert_eq!(chat["model"], HEAVY);
    assert_eq!(chat["think"], json!("high"), "Auto holds the chat default the page shows («Uses High in chat»), not the per-message off");
    let system = &chat["messages"][0];
    assert_eq!(system["role"], "system", "the turn carries Arc's system prompt: {chat}");
    assert!(system["content"].as_str().unwrap().contains("Arc"), "{system}");
    // The answer says what it ran with (1.52.0): nothing chosen, High used.
    assert_eq!(answer["reasoning"], json!({"chosen": null, "used": "high"}), "{answer}");

    // The person's own default in Settings («Uses your default: Low») comes before the model's.
    let (chat, answer) = turn(&base.join("person"), json!({"reasoning_default": "low"}), Value::Null).await;
    assert_eq!(chat["think"], json!("low"), "the person's default, as the page shows it");
    assert_eq!(answer["reasoning"], json!({"chosen": null, "used": "low"}), "{answer}");

    // A level named on the send: chosen and used are that level; «off» turns thinking off.
    let (chat, answer) = turn(&base.join("off"), Value::Null, json!({"reasoning": "off"})).await;
    assert_eq!(chat["think"], json!(false));
    assert_eq!(answer["reasoning"], json!({"chosen": "off", "used": "off"}), "{answer}");

    // Replace the model in the same slot. Preserve what was requested in
    // history while sending and reporting the level that is actually possible.
    let (chat, answer) = local_turn(&base.join("muse-old"), Value::Null, json!({"reasoning":"spento"}), true).await;
    assert_eq!(chat["think"], "low");
    assert_eq!(answer["reasoning"], json!({"chosen":"spento","used":"low"}));
    let (chat, answer) = local_turn(&base.join("muse-person"), json!({"reasoning_default":"spento"}), Value::Null, true).await;
    assert_eq!(chat["think"], "low");
    assert_eq!(answer["reasoning"], json!({"chosen":null,"used":"low"}));
    let (chat, answer) = local_turn(&base.join("muse-auto"), Value::Null, Value::Null, true).await;
    assert_eq!(chat["think"], "medium");
    assert_eq!(answer["reasoning"], json!({"chosen":null,"used":"medium"}));
    let _ = std::fs::remove_dir_all(&base);
}
