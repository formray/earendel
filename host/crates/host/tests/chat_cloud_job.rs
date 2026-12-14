//! A project job asked by a cloud model in the new chat, with the Open WebUI chat's rules
//! (docs/design/cloud-models.md §5 rule 3, `cloud_projects`, `cloud_projects::turn`, loader.js
//! «Cloud project consent before sending»):
//! - a project the person already lets the cloud read (Projects › «Consenti il cloud»,
//!   `.earendel/cloud.json`) runs on the cloud model with the engine's hold, no card;
//! - any other asks a `cloud_consent` card naming the model, its provider and the folder; before the
//!   answer nothing is held and no job runs;
//! - allowed: the one-job permission is issued and consumed (`turn::issue`, `turn::admit`), the
//!   engine holds the estimate, the job's model calls use the cloud model, the hold is released;
//! - refused, expired or withdrawn: nothing is held, the job runs on the Mac and the answer says so;
//! - allowed but the engine refuses the hold: no job at all, and the answer says the engine's reason
//!   (no local stand-in for a job the person sent to the cloud).
//!
//! The engine is a loopback fake that keeps the chat requests (model, tools offered, cloud pass),
//! the holds and the releases; no model and no provider is asked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CLOUD: &str = "cloud/anthropic/claude-sonnet-5-5";
const PASS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const ADMIN: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

#[derive(Default)]
struct Seen {
    /// Every `/api/chat` request: its model and whether it offered `start_project` (the chat's
    /// own turn) or not (a job's).
    chats: Vec<(String, bool)>,
    holds: Vec<Value>,
    releases: Vec<Value>,
    /// The engine's refusal of the next holds, when set.
    refuse: Option<String>,
    /// «hold», «job» (a job's model call) and «release», in the order the engine saw them.
    order: Vec<&'static str>,
}

fn engine() -> (u16, Arc<Mutex<Seen>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Seen::default()));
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
                let reply = |stream: &mut std::net::TcpStream, status: u16, ctype: &str, text: String| {
                    let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(text.as_bytes());
                };
                if first.starts_with("GET /api/tags") {
                    let tags = json!({"models": [
                        {"name": "qwen3.5:9b", "model": "qwen3.5:9b", "details": {"format": "gguf", "family": "qwen"}},
                        {"name": CLOUD, "model": CLOUD, "details": {"format": "cloud", "family": "anthropic", "label": "Claude Sonnet 5.5"}},
                    ]});
                    return reply(&mut stream, 200, "application/json", tags.to_string());
                }
                if first.starts_with("POST /earendel/cloud/job/release") {
                    let mut s = kept.lock().unwrap();
                    s.releases.push(request);
                    s.order.push("release");
                    drop(s);
                    return reply(&mut stream, 200, "application/json", "{}".into());
                }
                if first.starts_with("POST /earendel/cloud/job") {
                    let mut s = kept.lock().unwrap();
                    s.holds.push(request);
                    s.order.push("hold");
                    let n = s.holds.len();
                    return match s.refuse.clone() {
                        Some(why) => reply(&mut stream, 409, "application/json", json!({"reason": why}).to_string()),
                        None => reply(&mut stream, 200, "application/json", json!({"id": format!("hold-{n}"), "estimate_usd": 0.12}).to_string()),
                    };
                }
                if !first.starts_with("POST /api/chat") {
                    return reply(&mut stream, 200, "application/json", "{}".into());
                }
                let model = request["model"].as_str().unwrap_or_default().to_string();
                let tools: Vec<&str> = request["tools"].as_array().map(|t| t.iter().filter_map(|t| t["function"]["name"].as_str()).collect()).unwrap_or_default();
                let chat_turn = tools.contains(&"start_project");
                let mut s = kept.lock().unwrap();
                s.chats.push((model, chat_turn));
                if !chat_turn {
                    s.order.push("job");
                }
                drop(s);
                let answered = request["messages"].as_array().is_some_and(|m| m.iter().any(|m| m["role"] == "tool"));
                let message = if chat_turn && !answered {
                    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "start_project", "arguments": {"task": "hello", "runtime": "python"}}}]})
                } else {
                    json!({"role": "assistant", "content": "Done."})
                };
                let lines = format!(
                    "{}\n{}\n",
                    json!({"message": message, "done": false}),
                    json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
                );
                reply(&mut stream, 200, "application/x-ndjson", lines)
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

async fn message(svc: &ChatService, conv: &str, id: &str) -> Value {
    let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap()
}

async fn ended(svc: &ChatService, conv: &str, id: &str) -> Value {
    for _ in 0..1200 {
        let m = message(svc, conv, id).await;
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn did not end: {}", message(svc, conv, id).await);
}

/// The conversation's pending cloud_consent card, once the turn asks it.
async fn card(svc: &ChatService, conv: &str, id: &str) -> Value {
    for _ in 0..400 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        if let Some(a) = snap["approvals"].as_array().unwrap().iter().find(|a| a["kind"] == "cloud_consent") {
            return a.clone();
        }
        let m = message(svc, conv, id).await;
        assert!(["running", "queued"].contains(&m["status"].as_str().unwrap()), "the turn ended without a card: {m}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no cloud_consent card");
}

/// A cloud conversation (on `project` when given) and its first send; the assistant message id.
async fn start(svc: &ChatService, project: Option<&str>, cmid: &str) -> (String, String) {
    let (_, conv) = call(svc, "POST", "/conversations", json!({"model": CLOUD, "project": project})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) =
        call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": cmid, "text": "Write a hello world program in Python."})).await;
    assert_eq!(status, 202, "{sent}");
    (conv, sent["assistant"]["id"].as_str().unwrap().to_string())
}

fn texts(m: &Value) -> String {
    m["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "text").map(|p| p["text"].as_str().unwrap().to_string()).collect()
}

fn jobs(m: &Value) -> usize {
    m["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "job").count()
}

/// The models of the job requests (those that do not offer `start_project`).
fn job_models(seen: &Mutex<Seen>) -> Vec<String> {
    seen.lock().unwrap().chats.iter().filter(|(_, chat)| !chat).map(|(m, _)| m.clone()).collect()
}

#[tokio::test]
async fn a_cloud_models_project_job_asks_the_persons_consent_as_the_open_webui_chat_does() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-cloud-job-{}", std::process::id()));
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
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", dir.join("no-open-webui"));
    std::env::set_var("OLLAMA_URL", format!("http://127.0.0.1:{port}"));
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::write(support.join(earendel_address::CLOUD_PASS_FILE), PASS).unwrap();
    std::fs::write(support.join("engine-admin-key"), ADMIN).unwrap();
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();
    let owner = earendel_host::routines::service::owner_of(&earendel_host::task_loop::identity::local_id());

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();

    // 1. A new project: a card first; nothing held and no job before the answer.
    let (conv, answer) = start(&svc, None, "c1").await;
    let asked = card(&svc, &conv, &answer).await;
    let text = asked["text"].as_str().unwrap();
    assert!(text.contains("claude-sonnet-5-5") && text.contains("Anthropic"), "the model and its provider: {text}");
    let folder = projects.join(&owner);
    assert!(text.contains(&folder.to_string_lossy().to_string()), "the folder the job will use: {text}");
    // What «No» does is on the card before the person chooses (coordinator, 2026-12-04): the job runs
    // on this Mac. Stop is how not to run it at all.
    assert!(text.contains("Se rispondi No, il lavoro gira su questo Mac") || text.contains("If you answer No, the job runs on this Mac"), "the refusal's outcome: {text}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(seen.lock().unwrap().holds.is_empty(), "nothing held before the answer");
    assert!(job_models(&seen).is_empty(), "no job before the answer");
    assert_eq!(jobs(&message(&svc, &conv, &answer).await), 0);
    let (status, _) = call(&svc, "POST", &format!("/approvals/{}", asked["id"].as_str().unwrap()), json!({"answer_id": "a1", "allow": true})).await;
    assert_eq!(status, 200);
    let done = ended(&svc, &conv, &answer).await;
    assert_eq!(jobs(&done), 1, "the job ran: {done}");
    {
        let s = seen.lock().unwrap();
        assert_eq!(s.holds.len(), 1, "one hold: {:?}", s.holds);
        assert_eq!(s.holds[0]["model"], json!(CLOUD));
        assert_eq!(s.releases.len(), 1, "released when the job ended: {:?}", s.releases);
        assert_eq!(s.releases[0]["id"], json!("hold-1"));
        let at = |what| s.order.iter().position(|o| *o == what).unwrap();
        let last_job = s.order.iter().rposition(|o| *o == "job").unwrap();
        assert!(at("hold") < at("job") && last_job < at("release"), "held before the job's calls, released after: {:?}", s.order);
    }
    let models = job_models(&seen);
    assert!(!models.is_empty() && models.iter().all(|m| m == CLOUD), "the job's calls use the cloud model: {models:?}");
    assert_eq!(done["model"], json!(CLOUD), "the job ran on the cloud model: {done}");
    assert!(!texts(&done).contains("gira sul Mac") && !texts(&done).contains("runs on this Mac"), "{}", texts(&done));

    // 2. Refused: nothing held, the job runs on the Mac, and the answer says so.
    let before = job_models(&seen).len();
    let (conv, answer) = start(&svc, None, "c2").await;
    let asked = card(&svc, &conv, &answer).await;
    call(&svc, "POST", &format!("/approvals/{}", asked["id"].as_str().unwrap()), json!({"answer_id": "a2", "allow": false})).await;
    let done = ended(&svc, &conv, &answer).await;
    assert_eq!(jobs(&done), 1, "the job ran on the Mac: {done}");
    assert_eq!(seen.lock().unwrap().holds.len(), 1, "nothing held");
    let models = job_models(&seen)[before..].to_vec();
    assert!(models.iter().all(|m| !m.starts_with("cloud/")), "the job's calls stay local: {models:?}");
    // The answer names the model the job ran on, not the conversation's (6a, trunk build 9b9198f22:
    // a job on Qwen4 showed «Arc Light» in its footer and «Loading Light into memory…» in the bar).
    assert_eq!(done["model"].as_str(), models.last().map(String::as_str), "{done}");
    let said = texts(&done);
    assert!(said.contains("gira sul Mac") || said.contains("runs on this Mac"), "{said}");

    // 3. A project the person already lets the cloud read: no card, held, the cloud model.
    let kept = projects.join(&owner).join("progetto-0123456789ab");
    std::fs::create_dir_all(&kept).unwrap();
    earendel_host::cloud_projects::set_consent(&kept, true, 1).unwrap();
    let before = job_models(&seen).len();
    let (conv, answer) = start(&svc, Some(&format!("{owner}/progetto-0123456789ab")), "c3").await;
    let done = ended(&svc, &conv, &answer).await;
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert!(snap["approvals"].as_array().unwrap().is_empty(), "no card: {snap}");
    assert_eq!(jobs(&done), 1, "{done}");
    assert_eq!(seen.lock().unwrap().holds.len(), 2, "held");
    let models = job_models(&seen)[before..].to_vec();
    assert!(!models.is_empty() && models.iter().all(|m| m == CLOUD), "{models:?}");

    // 4. Allowed, but the engine refuses the hold: no job, the engine's reason in the answer.
    seen.lock().unwrap().refuse = Some("Budget cloud di oggi esaurito".into());
    let before = job_models(&seen).len();
    let (conv, answer) = start(&svc, None, "c4").await;
    let asked = card(&svc, &conv, &answer).await;
    call(&svc, "POST", &format!("/approvals/{}", asked["id"].as_str().unwrap()), json!({"answer_id": "a4", "allow": true})).await;
    let done = ended(&svc, &conv, &answer).await;
    assert_eq!(jobs(&done), 0, "no job: {done}");
    assert_eq!(job_models(&seen).len(), before, "no job call at all");
    assert!(texts(&done).contains("Budget cloud di oggi esaurito"), "{}", texts(&done));

    let _ = std::fs::remove_dir_all(&dir);
}
