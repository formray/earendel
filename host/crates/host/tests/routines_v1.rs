//! Routines and Earendel's own chat (progress note «routines runner in the host»): a turn running in
//! the new chat keeps the routines waiting, as a turn of the old chat does, and its conversation is
//! a working one (a routine's run in it never ends as «answered» while its job still runs).
//!
//! One process, one scratch support folder and HOME; the engine is a loopback fake that never
//! answers a chat request, so the turn stays running and no model is asked.

use earendel_host::task_loop::testing::{host_with, ok, quiet_services};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::time::Duration;

/// An engine that answers every request but `/api/chat` with `{}`, and holds `/api/chat` open.
fn stalled_engine() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut held = Vec::new();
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
            if first.starts_with("POST /api/chat") {
                held.push(stream);
                continue;
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });
    port
}

#[test]
fn a_turn_running_in_the_new_chat_keeps_the_routines_waiting() {
    let dir = std::env::temp_dir().join(format!("earendel-routines-v1-{}", std::process::id()));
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
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{}", stalled_engine()));
    std::env::remove_var("EARENDEL_TEST_TASK_LOOP_PORT");
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let chat = earendel_host::chat_v1::service().expect("the chat opens in the scratch support folder");
    let (host, _calls) = host_with(&dir, quiet_services(), Box::new(|_| ok(200, b"[]")));
    let idle = earendel_host::routines::http::view(&host);
    assert!(!idle.busy && idle.working_chats.is_empty(), "nothing runs yet");

    // The chat's turns run on the runtime that sent them: one that lives for the whole check.
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let found = runtime.block_on(async {
        let call = |method: &str, path: String, body: Value| earendel_chat::Request {
            method: method.into(),
            target: format!("{}{path}", earendel_chat::BASE),
            headers: vec![("Authorization".into(), format!("Bearer {}", chat.token())), ("Content-Type".into(), "application/json".into())],
            body: if body.is_null() { Vec::new() } else { serde_json::to_vec(&body).unwrap() },
        };
        let made = chat.handle(call("POST", "/conversations".into(), json!({"title": "Routine"}))).await;
        assert_eq!(made.status, 201);
        let earendel_chat::api::Body::Bytes(made) = made.body else { panic!("a conversation") };
        let id = serde_json::from_slice::<Value>(&made).unwrap()["id"].as_str().unwrap().to_string();
        let sent = chat.handle(call("POST", format!("/conversations/{id}/messages"), json!({"client_message_id": "r1", "text": "Run the tests."}))).await;
        assert_eq!(sent.status, 202);

        // The turn waits on the engine: the routines see a busy host and a working conversation.
        let mut seen = false;
        for _ in 0..100 {
            let view = earendel_host::routines::http::view(&host);
            if view.busy && view.working_chats.contains(&id) {
                seen = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // The turn did run and still waits (it did not fail on the fake engine).
        let snapshot = chat.handle(call("GET", format!("/conversations/{id}"), Value::Null)).await;
        let earendel_chat::api::Body::Bytes(snapshot) = snapshot.body else { panic!("a snapshot") };
        let snapshot: Value = serde_json::from_slice(&snapshot).unwrap();
        let answer = snapshot["messages"].as_array().unwrap().iter().find(|m| m["role"] == "assistant").cloned().unwrap_or(Value::Null);
        assert!(["queued", "running"].contains(&answer["status"].as_str().unwrap_or("")), "{answer}");
        let view = earendel_host::routines::http::view(&host);
        (seen, format!("busy {} working {:?}", view.busy, view.working_chats))
    });
    // The turn still waits on the engine: leave it, never wait for it.
    runtime.shutdown_background();
    assert!(found.0, "{}: a running turn of the new chat is not seen", found.1);
    let _ = std::fs::remove_dir_all(&dir);
}
