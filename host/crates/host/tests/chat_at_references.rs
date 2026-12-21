//! A file of the conversation's project picked with the composer's `@` (`references: [{path}]`, or
//! `@path` written in the text as the picker writes it) reaches the answer as the Open WebUI chat
//! gives it today (`at_references`): its text at the end of the person's message, a file that cannot
//! be read named with the reason. A cloud model gets a project file's text only with the project's
//! cloud consent (cloud-models.md §5 rule 3). The engine is a loopback fake that keeps the requests;
//! no model and no provider is asked.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CLOUD: &str = "cloud/anthropic/claude-sonnet-5-5";
const NOTICE: &str = "_Risposta da Claude Sonnet 5.5 (Anthropic): la conversazione è uscita dal Mac._\n\n";
const PASS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// One request the fake engine saw: its body and its cloud pass header, if any.
#[derive(Clone, Debug)]
struct Seen {
    body: Value,
    pass: Option<String>,
}

/// Lists `qwen3.5:9b` and [`CLOUD`] in `/api/tags`. A cloud request is answered as the engine's
/// gate does, the notice first: a `write_file` call when the conversation has no tool result yet,
/// else «Done.». A local request gets «It is sunny.».
fn engine() -> (u16, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut len, mut pass) = (String::new(), 0usize, None);
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if let Some(v) = lower.strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                if lower.starts_with("x-earendel-cloud:") {
                    pass = Some(line["x-earendel-cloud:".len()..].trim().to_string());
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
                whole(&mut stream, json!({"models": [
                    {"name": "qwen3.5:9b", "model": "qwen3.5:9b", "details": {"format": "gguf", "family": "qwen"}},
                    {"name": CLOUD, "model": CLOUD, "details": {"format": "cloud", "family": "anthropic", "label": "Claude Sonnet 5.5"}},
                ]}));
                continue;
            }
            if !first.starts_with("POST /api/chat") {
                whole(&mut stream, json!({}));
                continue;
            }
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            kept.lock().unwrap().push(Seen { body: request.clone(), pass });
            let cloud = request["model"].as_str().is_some_and(|m| m.starts_with("cloud/"));
            let answered = request["messages"].as_array().is_some_and(|m| m.iter().any(|m| m["role"] == "tool"));
            let message = match (cloud, answered) {
                (true, false) => json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "write_file", "arguments": {"path": "note.txt", "content": "hello"}}}]}),
                (true, true) => json!({"role": "assistant", "content": "Done."}),
                (false, _) => json!({"role": "assistant", "content": "It is sunny."}),
            };
            let mut lines = String::new();
            if cloud {
                lines.push_str(&format!("{}\n", json!({"model": request["model"], "message": {"role": "assistant", "content": NOTICE}, "done": false})));
            }
            lines.push_str(&format!("{}\n", json!({"message": message, "done": false})));
            lines.push_str(&format!("{}\n", json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})));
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

/// The system messages of a model call, joined.
fn system_of(request: &Value) -> String {
    request["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "system").filter_map(|m| m["content"].as_str()).collect::<Vec<_>>().join("\n")
}

/// The person's last message as the first model call of the turn read it, and that call's system
/// messages.
async fn asked(svc: &ChatService, seen: &Arc<Mutex<Vec<Seen>>>, model: Option<&str>, cmid: &str, text: &str, references: Value) -> (String, String) {
    asked_in(svc, seen, Some("chat/demo-abc123"), model, cmid, text, references).await
}

async fn asked_in(svc: &ChatService, seen: &Arc<Mutex<Vec<Seen>>>, project: Option<&str>, model: Option<&str>, cmid: &str, text: &str, references: Value) -> (String, String) {
    let (_, conv) = call(svc, "POST", "/conversations", json!({"project": project})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    if let Some(model) = model {
        call(svc, "PATCH", &format!("/conversations/{conv}"), json!({"model": model})).await;
    }
    let before = seen.lock().unwrap().len();
    let body = json!({"client_message_id": cmid, "text": text, "references": references});
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), body).await;
    assert_eq!(status, 202, "{sent}");
    let done = ended(svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(done["status"], "complete", "{done}");
    let first = seen.lock().unwrap()[before].clone();
    assert_eq!(first.pass.is_some(), model.is_some(), "only a cloud call carries the engine's cloud pass");
    let request = first.body;
    let messages = request["messages"].as_array().unwrap();
    let last = messages.iter().rev().find(|m| m["role"] == "user").unwrap();
    (last["content"].as_str().unwrap().to_string(), system_of(&request))
}

#[tokio::test]
async fn the_files_picked_with_at_reach_the_answer_and_a_cloud_model_only_with_consent() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-at-references-{}", std::process::id()));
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
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::write(support.join(earendel_address::CLOUD_PASS_FILE), PASS).unwrap();
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    // The conversation's project: a chat's project with two files.
    let project = projects.join("chat/demo-abc123");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/main.rs"), "fn main() { println!(\"main-body-7731\"); }\n").unwrap();
    std::fs::write(project.join("notes data.txt"), "notes-body-4410\n").unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();

    // A local model: the picked file (references), the one written as `@path` and a missing one.
    let (local, system) = asked(&svc, &seen, None, "l1", "Explain @src/main.rs and @gone.txt", json!([{"path": "notes data.txt"}])).await;
    // C6: the project chosen in the composer is named to the model with its files, as the `@` picker
    // lists them, so «which files are in this project?» is answered.
    assert!(system.contains("«demo-abc123»") && system.contains("Its files: notes data.txt, src/main.rs."), "{system}");
    assert!(local.contains("main-body-7731"), "the @path written in the text is read: {local}");
    assert!(local.contains("notes-body-4410"), "the reference picked is read: {local}");
    assert!(local.contains("@gone.txt"), "a file that cannot be read is named: {local}");
    assert!(local.starts_with("Explain @src/main.rs and @gone.txt"), "the person's words stay first: {local}");
    assert_eq!(local.matches("notes-body-4410").count(), 1, "each file once: {local}");

    // A cloud model on a project without cloud consent: named, never its text.
    let (withheld, system) = asked(&svc, &seen, Some(CLOUD), "c1", "Explain @src/main.rs", json!([{"path": "notes data.txt"}])).await;
    assert!(system.contains("«demo-abc123»") && !system.contains("src/main.rs"), "a cloud model without consent: the name only: {system}");
    assert!(!withheld.contains("main-body-7731") && !withheld.contains("notes-body-4410"), "no project text leaves the Mac: {withheld}");
    assert!(withheld.contains("@src/main.rs") && withheld.contains("@notes data.txt"), "both named with the reason: {withheld}");

    // The local project tool can inspect a file without asking for a second
    // copy. Naming it in ordinary prose still does not inline its contents.
    let access = "start_project can read the listed files";
    assert!(!system.contains(access), "{system}");
    let (plain, system) = asked(&svc, &seen, None, "l2", "Repair the parser in src/main.rs", json!([])).await;
    assert!(system.contains(access), "{system}");
    assert!(!plain.contains("main-body-7731") && !plain.contains("notes-body-4410"));
    // Narrow the local chat's first choice only on a repair of an actual
    // source in the selected project. The model may still answer in prose.
    let tools = || {
        let calls = seen.lock().unwrap();
        calls.last().unwrap().body["tools"].as_array().unwrap().iter()
            .map(|t| t["function"]["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(tools(), ["start_project"]);
    for (id, question) in [
        ("l3", "How could I fix src/main.rs?"),
        ("l4", "Please fix missing.rs"),
        ("l5", "Describe the error in src/main.rs. Do not fix it."),
        ("l6", "Explain the note: «fix src/main.rs»."),
    ] {
        let _ = asked(&svc, &seen, None, id, question, json!([])).await;
        assert!(tools().len() > 1, "{question}");
    }
    // With the project's consent the cloud model reads them.
    earendel_host::cloud_projects::set_consent(&project, true, 1_796_000_000).unwrap();
    let (shared, system) = asked(&svc, &seen, Some(CLOUD), "c2", "Explain @src/main.rs", json!([{"path": "notes data.txt"}])).await;
    assert!(system.contains("Its files: notes data.txt, src/main.rs."), "{system}");
    // A conversation with no project and no job: no project is named.
    let (_, system) = asked_in(&svc, &seen, None, None, "n1", "Hello", json!([])).await;
    assert!(!system.contains("works in the project") && !system.contains(access), "{system}");
    assert!(shared.contains("main-body-7731") && shared.contains("notes-body-4410"), "{shared}");
    let _ = std::fs::remove_dir_all(&dir);
}
