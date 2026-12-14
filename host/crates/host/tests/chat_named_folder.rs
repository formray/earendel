//! rc.17 walk (2026-12-09): «Provalo sulla cartella /private/tmp/…/estratti» reached the chat's job as
//! «Provalo sulla cartella a folder of the person's»; Inkling built its own samples and the card said no
//! folder was attached. At the open level (the Mac's own terminal, founder 2026-11-30) the folders the
//! person names stay in the request the model reads; at Protected they are still left out.
//!
//! The engine is a loopback fake (as chat_job_switches): it starts the job from the chat's call and keeps
//! the job's calls; no model is asked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;


/// The job's calls (those offering `finish`) as they came.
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
                let job_turn = tools.contains(&"finish");
                if job_turn {
                    kept.lock().unwrap().push(request.clone());
                }
                let answered = request["messages"].as_array().is_some_and(|m| m.iter().any(|m| m["role"] == "tool"));
                let message = if chat_turn && !answered {
                    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "start_project",
                        "arguments": {"task": REQUEST, "runtime": "python", "graphical": false, "save_to_desktop": false}}}]})
                } else if job_turn && !answered {
                    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "update_plan",
                        "arguments": {"steps": [{"step": "Write the tracker", "status": "doing"}]}}}]})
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


const REQUEST: &str = "Mi serve un programmino da terminale che legge gli estratti conto della banca in CSV e stampa \
quanto ho speso per categoria, mese per mese. Provalo sulla cartella /Users/giuseppe/Documenti/Estratti conto/2026 \
e anche su /Volumes/M2 990 PRO/Archivio banca";

/// The first thing the job asked the model, as one text.
async fn job_opening(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, client: &str) -> String {
    seen.lock().unwrap().clear();
    let (_, conv) = call(svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": client, "text": REQUEST})).await;
    assert_eq!(status, 202, "{sent}");
    let (message, snap) = ended(svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let calls = seen.lock().unwrap().clone();
    let first = calls.first().unwrap_or_else(|| panic!("the job never asked the model: {message} {}", snap["jobs"]));
    first["messages"].as_array().unwrap().iter().filter_map(|m| m["content"].as_str()).collect::<Vec<_>>().join("\n")
}

#[tokio::test]
async fn the_folder_the_person_names_reaches_the_job_at_the_open_level() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-folder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine();
    std::env::remove_var("EARENDEL_TERMINAL");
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

    // Open (the default): both folders reach the model whole, spaces included.
    let opening = job_opening(&svc, &seen, "open").await;
    for folder in ["/Users/giuseppe/Documenti/Estratti conto/2026", "/Volumes/M2 990 PRO/Archivio banca"] {
        assert!(opening.contains(&format!("Provalo sulla cartella /Users/giuseppe")) && opening.contains(folder), "{folder} missing:\n{opening}");
    }
    assert!(!opening.contains("a folder of the person's"), "{opening}");

    // Protected: the person's home folder is left out, as before.
    std::fs::write(support.join("arc-settings.json"), r#"{"terminal_level": "protected"}"#).unwrap();
    let opening = job_opening(&svc, &seen, "protected").await;
    assert!(!opening.contains("/Users/giuseppe"), "{opening}");
    assert!(opening.contains("Provalo sulla cartella a folder of the person's"), "{opening}");
    let _ = std::fs::remove_dir_all(&dir);
}
