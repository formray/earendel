//! Continue Response through Arc's runner (contract 1.14.0): the model gets the answer so far as the
//! last message and writes on from it; what it adds lands in the same message, in the same text. The
//! engine is a loopback fake that keeps the requests; no model is asked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Answers «It is sunny.» to a question, « And warm.» when the last message is Arc's own, and
/// nothing at all when that message already says it is warm.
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
            if !first.starts_with("POST /api/chat") {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
                continue;
            }
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            kept.lock().unwrap().push(request.clone());
            let last = request["messages"].as_array().and_then(|m| m.last()).cloned().unwrap_or_default();
            let content = match (last["role"].as_str(), last["content"].as_str()) {
                (Some("assistant"), Some(so_far)) if so_far.contains("warm") => "",
                (Some("assistant"), _) => " And warm.",
                _ => "It is sunny.",
            };
            let lines = format!(
                "{}\n{}\n",
                json!({"message": {"role": "assistant", "content": content}, "done": false}),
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

fn texts(m: &Value) -> Vec<String> {
    m["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "text").map(|p| p["text"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_continued_answer_goes_on_from_its_own_text() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-continue-turn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let (port, seen) = engine();
    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "c1", "text": "How is the weather?"})).await;
    assert_eq!(status, 202, "{sent}");
    let id = sent["assistant"]["id"].as_str().unwrap().to_string();
    assert_eq!(texts(&ended(&svc, &conv, &id).await), ["It is sunny."]);

    let (status, v) = call(&svc, "POST", &format!("/messages/{id}/continue"), json!({})).await;
    assert_eq!(status, 202, "{v}");
    let done = ended(&svc, &conv, &id).await;
    assert_eq!((done["status"].as_str(), texts(&done)), (Some("complete"), vec!["It is sunny. And warm.".to_string()]), "{done}");
    let requests = seen.lock().unwrap().clone();
    let messages = requests[1]["messages"].as_array().unwrap();
    let n = messages.len();
    assert_eq!(messages[n - 1], json!({"role": "assistant", "content": "It is sunny."}), "the answer so far is the last message");
    assert_eq!((messages[n - 2]["role"].as_str(), messages[n - 2]["content"].as_str().map(|c| c.contains("How is the weather?"))), (Some("user"), Some(true)));

    // Nothing more to say: the answer stays complete with its text.
    call(&svc, "POST", &format!("/messages/{id}/continue"), json!({})).await;
    let done = ended(&svc, &conv, &id).await;
    assert_eq!((done["status"].as_str(), texts(&done)), (Some("complete"), vec!["It is sunny. And warm.".to_string()]), "{done}");
    let _ = std::fs::remove_dir_all(&dir);
}
