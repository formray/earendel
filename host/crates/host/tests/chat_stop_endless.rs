//! Stop in Earendel's own chat ends an answer that never ends (rc.14 walk, 2026-12-09: an Inkling
//! answer reasoned past 4,980 tokens and only an engine restart stopped it). The page's Stop
//! (`POST /conversations/{id}/stop`) must close the turn's connection to the engine, so the engine
//! cuts llama-server's request, and end the message as stopped. The engine is a loopback fake that
//! streams reasoning forever and notes when a write fails because the connection was closed.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Pieces sent to the open answer; set to u64::MAX once a write failed (the caller closed it).
static SENT: AtomicU64 = AtomicU64::new(0);
const CUT: u64 = u64::MAX;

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
                if first.starts_with("GET /api/tags") {
                    let text = json!({"models": [{"name": "qwen3.5:9b", "model": "qwen3.5:9b", "details": {"format": "gguf", "family": "qwen"}}]}).to_string();
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                    return;
                }
                if !first.starts_with("POST /api/chat") {
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
                    return;
                }
                // Reasoning that never ends: one piece every 50 ms until the caller closes.
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n");
                let piece = format!("{}\n", json!({"model": "qwen3.5:9b", "message": {"role": "assistant", "content": "", "thinking": "ancora "}, "done": false}));
                for _ in 0..1200 {
                    if stream.write_all(piece.as_bytes()).and_then(|_| stream.flush()).is_err() {
                        SENT.store(CUT, Ordering::SeqCst);
                        return;
                    }
                    SENT.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(50));
                }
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

async fn status_of(svc: &ChatService, conv: &str, id: &str) -> String {
    let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap();
    m["status"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn stop_closes_an_endless_answers_engine_connection_and_ends_the_message() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-stop-endless-{}", std::process::id()));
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
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "m", "text": "List three planets as JSON."})).await;
    assert_eq!(status, 202, "{sent}");
    let id = sent["assistant"]["id"].as_str().unwrap().to_string();

    // The answer reasons: pieces keep arriving.
    let started = Instant::now();
    while SENT.load(Ordering::SeqCst) < 5 {
        assert!(started.elapsed() < Duration::from_secs(20), "the answer never reached the engine");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(status_of(&svc, &conv, &id).await, "running");

    let (status, stopped) = call(&svc, "POST", &format!("/conversations/{conv}/stop"), Value::Null).await;
    assert_eq!(status, 202, "{stopped}");
    let pressed = Instant::now();
    while SENT.load(Ordering::SeqCst) != CUT && pressed.elapsed() < Duration::from_secs(3) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(SENT.load(Ordering::SeqCst), CUT, "the engine still sends the answer {:?} after Stop", pressed.elapsed());
    let mut state = status_of(&svc, &conv, &id).await;
    while state == "running" && pressed.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(25)).await;
        state = status_of(&svc, &conv, &id).await;
    }
    assert_eq!(state, "stopped", "the message after Stop");
    let _ = std::fs::remove_dir_all(&dir);
}
