//! «Thinking · N s» counts from `turn.started`; the folded «Thought for…» must say the same number
//! (Giuseppe, rc.4: «Thinking · 5 s», then «Thought for less than a second»). The engine here is a
//! loopback fake that waits before its first thinking chunk, as a model does while it loads and reads
//! the prompt; the stored `duration_ms` must cover that wait, not only the time from the first token.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The fake engine's wait before the chat turn's first chunk.
const WAIT: Duration = Duration::from_millis(1500);

fn engine() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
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
                let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let reply = |stream: &mut std::net::TcpStream, ctype: &str, text: String| {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(text.as_bytes());
                };
                if !first.starts_with("POST /api/chat") {
                    return reply(&mut stream, "application/json", "{}".into());
                }
                // The chat's turn (it offers tools): the model loads and reads before it thinks.
                if request["tools"].as_array().is_some_and(|t| !t.is_empty()) {
                    std::thread::sleep(WAIT);
                }
                let lines = format!(
                    "{}\n{}\n{}\n",
                    json!({"message": {"role": "assistant", "content": "", "thinking": "Two and two make four."}, "done": false}),
                    json!({"message": {"role": "assistant", "content": "Four."}, "done": false}),
                    json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
                );
                reply(&mut stream, "application/x-ndjson", lines)
            });
        }
    });
    port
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

#[tokio::test]
async fn the_folded_thinking_time_counts_from_the_turns_start_as_the_live_line_does() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-think-time-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let port = engine();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_LANGUAGE", "en");
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{port}"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let sent_at = Instant::now();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "c1", "text": "What is two plus two?"})).await;
    assert_eq!(status, 202, "{sent}");
    let (answer, _) = ended(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let whole = sent_at.elapsed().as_millis() as i64;

    let thinking = answer["parts"].as_array().unwrap().iter().find(|p| p["type"] == "thinking").cloned().unwrap_or_else(|| panic!("a thinking part: {answer}"));
    let ms = thinking["duration_ms"].as_i64().unwrap_or_else(|| panic!("its time: {thinking}"));
    // From the turn's start: the engine's wait is in it (from the first token it was a few ms).
    assert!(ms >= WAIT.as_millis() as i64, "{ms} ms after a {} ms wait", WAIT.as_millis());
    assert!(ms <= whole, "{ms} ms within the turn's {whole} ms");
    let _ = std::fs::remove_dir_all(&dir);
}
