//! Stop in Earendel's own chat stops a project job whose model never ends a turn (rc.14 walk,
//! 2026-12-09: an Inkling job reasoned 9,614 tokens before its first tool, and a turn ran past 11
//! minutes). The page's Stop (`POST /conversations/{id}/stop`, the only stop it calls) must close the
//! job's engine connection, so the engine cuts llama-server, and end the job and its message.
//! The engine is a loopback fake: the chat's turn starts a job; the job's calls reason forever.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Pieces sent to the job's open call; u64::MAX once a write failed (the caller closed it).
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
                let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let reply = |stream: &mut std::net::TcpStream, ctype: &str, text: String| {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(text.as_bytes());
                };
                if !first.starts_with("POST /api/chat") {
                    return reply(&mut stream, "application/json", "{}".into());
                }
                let tools: Vec<&str> = request["tools"].as_array().map(|t| t.iter().filter_map(|t| t["function"]["name"].as_str()).collect()).unwrap_or_default();
                if tools.contains(&"start_project") {
                    // The chat's turn: start the job.
                    let message = json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "start_project",
                        "arguments": {"task": "Python CLI that converts Celsius and Fahrenheit, with tests", "runtime": "python", "graphical": false, "save_to_desktop": false}}}]});
                    let lines = format!("{}\n{}\n", json!({"message": message, "done": false}),
                        json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}));
                    return reply(&mut stream, "application/x-ndjson", lines);
                }
                // The job's calls: reasoning that never ends, one piece every 50 ms until the caller closes.
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n");
                let piece = format!("{}\n", json!({"model": request["model"], "message": {"role": "assistant", "content": "", "thinking": "ancora "}, "done": false}));
                for _ in 0..2400 {
                    if stream.write_all(piece.as_bytes()).and_then(|_| stream.flush()).is_err() {
                        SENT.store(CUT, Ordering::SeqCst);
                        return;
                    }
                    let _ = SENT.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| (n != CUT).then_some(n + 1));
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
async fn stop_ends_a_project_job_whose_model_never_ends_a_turn() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-stop-job-{}", std::process::id()));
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
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{port}"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "c1", "text": "Write me a small Python CLI that converts Celsius and Fahrenheit, with its tests."})).await;
    assert_eq!(status, 202, "{sent}");
    let id = sent["assistant"]["id"].as_str().unwrap().to_string();

    // The job's model reasons: pieces keep arriving.
    let started = Instant::now();
    while SENT.load(Ordering::SeqCst) < 10 {
        assert!(started.elapsed() < Duration::from_secs(60), "the job never called the engine");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let (status, stopped) = call(&svc, "POST", &format!("/conversations/{conv}/stop"), Value::Null).await;
    assert_eq!(status, 202, "{stopped}");
    assert_eq!(stopped["stopping"]["job_ids"].as_array().map(Vec::len), Some(1), "the running job is stopping: {stopped}");
    let pressed = Instant::now();
    while SENT.load(Ordering::SeqCst) != CUT && pressed.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(SENT.load(Ordering::SeqCst), CUT, "the job's engine call still streams {:?} after Stop", pressed.elapsed());
    let (answer, snap) = ended(&svc, &conv, &id).await;
    assert_eq!(answer["status"], "stopped", "{answer}");
    let job = &snap["jobs"].as_array().unwrap()[0];
    assert!(job["status"] != "running" && job["status"] != "stopping", "the job ended: {job}");
    let _ = std::fs::remove_dir_all(&dir);
}
