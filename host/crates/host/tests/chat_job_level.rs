//! A project job of Earendel's own chat runs at its model's job default from the engine's table
//! (founder 2026-12-05: «medium» where the model has it; Inkling 2 Mini). rc.14 walk, 2026-12-09:
//! the job's journal said «acceso» with no effort, so Inkling reasoned at its template's default.
//! The engine is a loopback fake: its table gives every model `job_default: "medium"`; the chat's
//! turn starts a job; the job's own call to the engine is checked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn engine() -> (u16, Arc<Mutex<Vec<Value>>>) {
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
                let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let reply = |stream: &mut std::net::TcpStream, ctype: &str, text: String| {
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(text.as_bytes());
                };
                if first.starts_with("GET /earendel/reasoning ") {
                    let row = json!({"family": "inkling2", "control": "effort", "named_levels": true, "chat_default": "medium", "job_default": "medium"});
                    let models: serde_json::Map<String, Value> = ["qwen3.5:9b", "qwen3.8:27b", "qwen3.6:35b-coding"].iter().map(|m| (m.to_string(), row.clone())).collect();
                    return reply(&mut stream, "application/json", json!({"models": models}).to_string());
                }
                if !first.starts_with("POST /api/chat") {
                    return reply(&mut stream, "application/json", "{}".into());
                }
                let tools: Vec<&str> = request["tools"].as_array().map(|t| t.iter().filter_map(|t| t["function"]["name"].as_str()).collect()).unwrap_or_default();
                let message = if tools.contains(&"start_project") {
                    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "start_project",
                        "arguments": {"task": "Python CLI that converts Celsius and Fahrenheit", "runtime": "python", "graphical": false, "save_to_desktop": false}}}]})
                } else {
                    if tools.contains(&"write_file") {
                        kept.lock().unwrap().push(request.clone());
                    }
                    json!({"role": "assistant", "content": "Done."})
                };
                let lines = format!("{}\n{}\n", json!({"message": message, "done": false}),
                    json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}));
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

/// A job of the chat, sent with `send`'s extra fields; the job's first call to the engine.
async fn job_call(dir: &std::path::Path, send: Value) -> Value {
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{port}"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::env::remove_var("EARENDEL_JOB_THINK_LEVEL");
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let mut body = json!({"client_message_id": "c1", "text": "Write me a small Python CLI that converts Celsius and Fahrenheit."});
    if let Value::Object(extra) = send {
        body.as_object_mut().unwrap().extend(extra);
    }
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), body).await;
    assert_eq!(status, 202, "{sent}");
    let started = Instant::now();
    while seen.lock().unwrap().is_empty() {
        assert!(started.elapsed() < Duration::from_secs(60), "the job never called the engine");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let first = seen.lock().unwrap()[0].clone();
    let _ = call(&svc, "POST", &format!("/conversations/{conv}/stop"), Value::Null).await;
    let _ = ended(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    first
}

/// One test, the cases in turn: they set the process's environment.
#[tokio::test]
async fn a_chat_job_runs_at_the_persons_level_else_its_models_job_default() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-job-level-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    // Automatico: the engine's table (job_default «medium»).
    let auto = job_call(&dir.join("auto"), Value::Null).await;
    assert_eq!(auto["think"], json!("medium"), "Automatico: the table's job default; think = {}", auto["think"]);
    // The person's level in the chat reaches the job, as in 0.5.
    let low = job_call(&dir.join("low"), json!({"reasoning": "low"})).await;
    assert_eq!(low["think"], json!("low"), "the person's «low»; think = {}", low["think"]);
    let off = job_call(&dir.join("off"), json!({"reasoning": "off"})).await;
    assert_eq!(off["think"], json!(false), "the person's «off»; think = {}", off["think"]);
    let _ = std::fs::remove_dir_all(&dir);
}
