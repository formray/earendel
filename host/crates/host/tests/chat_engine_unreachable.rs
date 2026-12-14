//! An answer that fails because the engine is not answering says so in its own code,
//! `ValueError: local_model_unreachable`, as a developer job reads the same failures
//! (`developer_job`, `developer_runtime::model_not_ready`): no connection at all, or the engine's 503
//! while it starts or loads a model. A model that fails (another status) keeps `local_model_failed`.
//! The web chat reads the code when the chat is opened later, when the engine's state then says
//! nothing about the moment the answer failed.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

/// A loopback engine that answers every request with `status` and an Ollama-style error.
fn engine_answering(status: u16) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0usize;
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
            let text = json!({"error": "Loading model"}).to_string();
            let reason = if status == 503 { "Service Unavailable" } else { "Internal Server Error" };
            let head = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(text.as_bytes());
        }
    });
    port
}

/// A loopback port nothing listens on.
fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

async fn call(svc: &ChatService, method: &str, path: &str, body: Value) -> (u16, Value) {
    let headers = vec![("Authorization".into(), format!("Bearer {}", svc.token())), ("Content-Type".into(), "application/json".into())];
    let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
    let reply = svc.handle(Request { method: method.into(), target: format!("{}{path}", api::BASE), headers, body }).await;
    match reply.body {
        Body::Bytes(b) => (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null)),
        _ => (reply.status, Value::Null),
    }
}

/// The error an answer ends with, sent to a service whose engine is at `port`.
async fn failure_with_engine_at(dir: &std::path::Path, port: u16) -> Value {
    let projects = dir.join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    let runner = ArcRunner { projects, engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join(format!("chat-{port}")), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "m1", "text": "Hello, how are you?"})).await;
    assert_eq!(status, 202, "{sent}");
    let answer = sent["assistant"]["id"].as_str().unwrap().to_string();
    for _ in 0..400 {
        let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == answer).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn did not end");
}

#[tokio::test]
async fn an_answer_failed_because_the_engine_is_not_answering_says_so_in_its_code() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-engine-unreachable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home) = (dir.join("support"), dir.join("home"));
    for d in [&support, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", dir.join("projects"));
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    // No engine at all: the connection is refused.
    let m = failure_with_engine_at(&dir, closed_port()).await;
    assert_eq!(m["status"], "failed", "{m}");
    assert_eq!(m["error"], "ValueError: local_model_unreachable", "{m}");

    // The engine answers 503 while it starts or loads a model.
    let m = failure_with_engine_at(&dir, engine_answering(503)).await;
    assert_eq!(m["status"], "failed", "{m}");
    assert_eq!(m["error"], "ValueError: local_model_unreachable", "{m}");

    // A model that fails otherwise keeps its own code.
    let m = failure_with_engine_at(&dir, engine_answering(500)).await;
    assert_eq!(m["status"], "failed", "{m}");
    assert_eq!(m["error"], "ValueError: local_model_failed", "{m}");
    let _ = std::fs::remove_dir_all(&dir);
}
