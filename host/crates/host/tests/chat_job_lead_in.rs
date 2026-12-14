//! Giuseppe's own request in 0.6.0-rc.1 (6c's copy, chat a58255b8…, job 4a1b6707…): «ottimo mi
//! realizzi un giochino veloce con three.js? scegli tu cosa». The chat's model (qwen3.6:35b-coding,
//! Automatico: thinking off for this request) wrote, before calling `start_project`, a lead-in that
//! promised a game the job never made («"Orbital Dash"… devi Collectare anelli luminosi avoiding le
//! mine orbitanti…»), in mixed languages; the job, given the person's request, made «Monete dal Cielo».
//! The project folder took its name from the model's `task` argument
//! (three-js-mini-game-pilot-a-ship-orbiting), not from the request the job's brief was made of.
//!
//! The recorded turn replayed: the model's text in the round that starts the job is not the answer
//! (the job decides what it makes); the host says what 0.5's chat said before a job («Preparo il
//! progetto locale.», in the app's language), and the folder is named from the person's request.
//! The engine is a loopback fake that answers the chat's call with the recorded reply and every job
//! call with «Done.»; no model is asked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REQUEST: &str = "ottimo mi realizzi un giochino veloce con three.js? scegli tu cosa";
/// The lead-in the model wrote, as the answer kept it (message 93556cae…).
const RECORDED: &str = "Perfetto, ci penso io: ti faccio un piccolissimo gioco in three.js — **\"Orbital Dash\"**: piloti una navicella attorno a un pianeta, hai gravità, devi Collectare anelli luminosi avoiding le mine orbitanti. Scritte 4 righe di comandi, particella dopo particella. Lo lancio subito.";
/// A `task` that names the folder 6c saw (`three-js-mini-game-pilot-a-ship-orbiting-a94a45`).
const TASK: &str = "Three.js mini game: pilot a ship orbiting a planet, collect rings, avoid mines";

/// The chat's calls (those offering `start_project`) as they came.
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
                if !first.starts_with("POST /api/chat") {
                    return reply(&mut stream, "application/json", "{}".into());
                }
                let tools: Vec<&str> = request["tools"].as_array().map(|t| t.iter().filter_map(|t| t["function"]["name"].as_str()).collect()).unwrap_or_default();
                let chat_turn = tools.contains(&"start_project");
                if chat_turn {
                    kept.lock().unwrap().push(request.clone());
                }
                let answered = request["messages"].as_array().is_some_and(|m| m.iter().any(|m| m["role"] == "tool"));
                let message = if chat_turn && !answered {
                    json!({"role": "assistant", "content": RECORDED, "tool_calls": [{"function": {"name": "start_project",
                        "arguments": {"task": TASK, "runtime": "node", "graphical": true, "save_to_desktop": false}}}]})
                } else {
                    json!({"role": "assistant", "content": "Done."})
                };
                let lines = format!(
                    "{}\n{}\n",
                    json!({"message": message, "done": false}),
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

#[tokio::test]
async fn the_answer_before_a_job_promises_nothing_and_the_folder_is_named_from_the_request() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-lead-in-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine();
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

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "c1", "text": REQUEST})).await;
    assert_eq!(status, 202, "{sent}");
    let (answer, snap) = ended(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(seen.lock().unwrap().len(), 1, "the recorded turn was replayed");

    let parts = answer["parts"].as_array().unwrap();
    assert!(parts.iter().any(|p| p["type"] == "job"), "the job ran: {answer}");
    let text: String = parts.iter().filter(|p| p["type"] == "text").map(|p| p["text"].as_str().unwrap().to_string()).collect();
    assert!(!text.contains("Orbital Dash") && !text.contains("Collectare"), "the job decides what it makes, not the lead-in: {text}");
    assert_eq!(text.trim(), "Preparo il progetto locale.", "what 0.5's chat said before a job, in the app's language");

    let job = &snap["jobs"].as_array().unwrap()[0];
    assert_eq!(job["request"], REQUEST);
    let project = job["project"].as_str().unwrap();
    // Named from the person's request, as the job's brief: its short, defined name (2026-12-10).
    assert_eq!(project, "giochino-veloce", "{job}");
    assert_eq!(earendel_host::developer_sessions::chat_projects::read_name(std::path::Path::new(job["project_dir"].as_str().unwrap())).as_deref(), Some("Giochino Veloce"));
    assert!(!project.contains("orbiting"));
    let _ = std::fs::remove_dir_all(&dir);
}
