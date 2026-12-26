//! A chat's Controls in the turn (contract 1.31.0), as the Open WebUI chat applies them today: the
//! person's system prompt right after Arc's head (`context_budget.arc_system` puts the head before the
//! Controls prompt in the first system message, with a blank line; the notes follow), and the
//! parameters in the request's `options` beside the turn's own `num_ctx`, `num_predict` the person's
//! when set. Both reach every model call of the turn. A chat without Controls sends what it sent before.
//! The engine is a loopback fake that keeps the requests.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::personal_memory;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Lists `qwen3.5:9b`. A request whose last user message says «[tool]» and has no tool result yet
/// gets a call of a tool no chat has (one more round); every other request gets «Ok.».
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
            let whole = |stream: &mut std::net::TcpStream, v: Value| {
                let text = v.to_string();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(text.as_bytes());
            };
            if first.starts_with("GET /api/tags") {
                whole(&mut stream, json!({"models": [{"name": "qwen3.5:9b", "model": "qwen3.5:9b", "details": {"format": "gguf", "family": "qwen"}}]}));
                continue;
            }
            if !first.starts_with("POST /api/chat") {
                whole(&mut stream, json!({}));
                continue;
            }
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            kept.lock().unwrap().push(request.clone());
            let messages = request["messages"].as_array().cloned().unwrap_or_default();
            let last_user = messages.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
            let answered = messages.iter().any(|m| m["role"] == "tool");
            let message = if last_user.contains("[tool]") && !answered {
                json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "no_such_tool", "arguments": {}}}]})
            } else {
                json!({"role": "assistant", "content": "Ok."})
            };
            let lines = format!(
                "{}\n{}\n",
                json!({"message": message, "done": false}),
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

/// The requests one sent message made.
async fn send(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, conv: &str, cmid: &str, text: &str) -> Vec<Value> {
    let before = seen.lock().unwrap().len();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": cmid, "text": text})).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    seen.lock().unwrap()[before..].to_vec()
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"].as_str().unwrap_or("").to_string()
}

#[tokio::test]
async fn the_controls_reach_every_call_of_the_turn() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-controls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects, memory) = (dir.join("support"), dir.join("home"), dir.join("projects"), dir.join("memory"));
    for d in [&support, &home, &projects, &memory] {
        std::fs::create_dir_all(d).unwrap();
    }
    let (port, seen) = engine();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var(personal_memory::ENV, &memory);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let config = Config { person_memory: Some(Arc::new(earendel_host::chat_v1::onboarding::HostMemory)), ..Config::default() };
    let svc = ChatService::open(&dir.join("chat"), config, Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();

    // No Controls: the request as before them.
    let plain = send(&svc, &seen, &conv, "m1", "Ciao").await;
    assert_eq!(plain.len(), 1);
    let head = system(&plain[0]);
    let options = plain[0]["options"].as_object().unwrap();
    let mut names: Vec<&str> = options.keys().map(String::as_str).collect();
    names.sort();
    // No «max_tokens» set: no bound of ours (founder, 2026-11-29 and bug 060 A5, 2026-12-09); the
    // engine bounds the answer at the model's maximum. The person's mark (2026-12-11) is not a sampling option: the
    // engine reads it and forwards only the sampling keys to the model.
    assert_eq!(names, ["earendel_person", "num_ctx"], "{options:?}");

    let prompt = "Rispondi sempre in rima (ctl-81).";
    let params = json!({"temperature": 0.15, "top_k": 9, "stop": ["FINE"], "seed": 4, "num_predict": 321});
    let (status, patched) = call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"system_prompt": prompt, "params": params})).await;
    assert_eq!(status, 200, "{patched}");

    // The same plain message: Arc's head, a blank line, the person's prompt.
    let set = send(&svc, &seen, &conv, "m2", "Ciao").await;
    let lead = earendel_host::chat_v1::context::OWN_PROMPT_LEAD.into_iter().find(|l| system(&set[0]).contains(l)).expect("the lead line, in the app's language");
    assert_eq!(system(&set[0]), format!("{head}\n\n{lead}\n{prompt}"), "right after the head, introduced as winning over Arc's defaults");
    let options = set[0]["options"].as_object().unwrap();
    assert_eq!(options["num_ctx"], plain[0]["options"]["num_ctx"], "the context is the turn's own");
    assert_eq!(options["num_predict"], json!(321), "the person's bound");
    for (k, v) in [("temperature", json!(0.15)), ("top_k", json!(9)), ("stop", json!(["FINE"])), ("seed", json!(4))] {
        assert_eq!(options[k], v, "{k}: {options:?}");
    }

    // A turn with a note and a second model call: the prompt before the note, the same request twice.
    let rounds = send(&svc, &seen, &conv, "m3", "Ricorda che bevo il caffè amaro (ctl-83) [tool]").await;
    assert_eq!(rounds.len(), 2, "a tool round, then the answer");
    let first = system(&rounds[0]);
    let (at_prompt, at_note) = (first.find(prompt).expect("the prompt"), first.find("ctl-83").expect("the proposal's note"));
    assert!(at_prompt < at_note, "the notes follow the prompt: {first}");
    assert_eq!(system(&rounds[1]), first, "the second call has the same system message");
    assert_eq!(rounds[1]["options"], rounds[0]["options"], "and the same options");
    let ids = rounds.iter().map(|r| r["earendel_job_answer"].as_str().expect("call receipt")).collect::<Vec<_>>();
    assert!(ids.iter().all(|id| !id.is_empty()));
    assert_ne!(ids[0], ids[1], "the two observations refer to different model calls");
    assert_eq!(rounds[1]["options"]["temperature"], json!(0.15));

    // Cleared: back to the request without Controls.
    call(&svc, "PATCH", &format!("/conversations/{conv}"), json!({"system_prompt": null, "params": {}})).await;
    let cleared = send(&svc, &seen, &conv, "m4", "Ciao").await;
    assert_eq!(system(&cleared[0]), head);
    assert_eq!(cleared[0]["options"], plain[0]["options"]);
}
