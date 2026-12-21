//! A chat on Auto answers with the engine's working level, as 0.5.0's chat did (setup pinned Open
//! WebUI's DEFAULT_MODELS to `GET /earendel/downloads` «working»). 6a, trunk build 9b9198f22: Auto sent
//! Light's name (qwen3.5:9b); the 64 GB Mac's engine keeps one model and takes a person's call for a
//! level as their pick, so Qwen4 left for Gemma 4 E4B (11 s) and came back for the job.
//!
//! The engine is a loopback fake that says its working level and keeps the chat requests; no model is asked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn engine(working: &'static str) -> (u16, Arc<Mutex<Vec<Value>>>) {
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
            let reply = |stream: &mut std::net::TcpStream, ctype: &str, text: String| {
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(text.as_bytes());
            };
            if first.starts_with("GET /api/tags") {
                let tags = json!({"models": [{"name": "qwen3.5:9b", "model": "qwen3.5:9b"}, {"name": "qwen3.6:35b-coding", "model": "qwen3.6:35b-coding"}], "memory_mode": "one"});
                reply(&mut stream, "application/json", tags.to_string());
                continue;
            }
            if first.starts_with("GET /earendel/downloads") {
                reply(&mut stream, "application/json", json!({"working": working, "models": []}).to_string());
                continue;
            }
            if !first.starts_with("POST /api/chat") {
                reply(&mut stream, "application/json", "{}".into());
                continue;
            }
            kept.lock().unwrap().push(serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null));
            let lines = format!(
                "{}\n{}\n",
                json!({"message": {"role": "assistant", "content": "Canberra."}, "done": false}),
                json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "prompt_cached_count": 390, "eval_count": 5})
            );
            reply(&mut stream, "application/x-ndjson", lines);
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

#[tokio::test]
async fn a_chat_on_auto_answers_with_the_engines_working_level() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-auto-model-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine("qwen3.6:35b-coding");
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{port}"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();

    // Auto: no model on the conversation nor on the send.
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "a1", "text": "What is the capital of Australia?"})).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert_eq!(answer["usage"]["prompt_tokens"], 10);
    assert_eq!(answer["usage"]["cached_tokens"], 390);
    assert_eq!(answer["usage"]["completion_tokens"], 5);
    assert!(answer["usage"]["first_token_ms"].as_u64().is_some(), "{answer}");
    let models: Vec<String> = seen.lock().unwrap().iter().filter_map(|r| r["model"].as_str().map(str::to_string)).collect();
    assert!(!models.is_empty() && models.iter().all(|m| m == "qwen3.6:35b-coding"), "the working level answers, never Light's name: {models:?}");
    assert_eq!(answer["model"], "qwen3.6:35b-coding", "the answer names it");

    // Auto starts without a model. The live job card needs the resolved model
    // before a final snapshot, otherwise its one-shot restart checkbox is absent.
    {
        let db = rusqlite::Connection::open_with_flags(dir.join("chat/chat.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut events = db.prepare("SELECT frame FROM events WHERE stream=?1 ORDER BY seq").unwrap();
        let frames: Vec<Value> = events.query_map([&conv], |r| r.get::<_, String>(0)).unwrap()
            .map(|r| serde_json::from_str(&r.unwrap()).unwrap()).collect();
        let live = frames.iter().take_while(|e| e["type"] != "part.added").any(|e| {
            e["type"] == "message.updated" && e["data"]["id"] == answer["id"]
                && e["data"]["status"] == "running" && e["data"]["model"] == answer["model"]
        });
        assert!(live, "Auto must report its choice before the first part");
    }

    // A level the person picks is theirs, Light included.
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "a2", "text": "And of Canada?", "model": "qwen3.5:9b"})).await;
    let answer = ended(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["model"], "qwen3.5:9b", "{answer}");
    assert_eq!(seen.lock().unwrap().last().unwrap()["model"], "qwen3.5:9b");

    let _ = std::fs::remove_dir_all(&dir);
}
