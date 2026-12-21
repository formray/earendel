//! A cloud model's turn in the new chat keeps the Open WebUI path's rules (docs/design/cloud-models.md
//! §5, `chat_v1::cloud`): a `cloud/` id answers only when the engine lists it now; the request goes
//! only to the app's own engine, with its cloud pass; the system sentence names the model and its
//! provider instead of «offline on this Mac»; the engine's notice shows once in the answer even when
//! the turn takes several model calls. A cloud id the engine does not list answers with the default
//! local model, as any unknown name. The engines are loopback fakes that keep the requests and their
//! cloud pass header; no model and no provider is asked.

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
                (false, false) if request["messages"].to_string().contains("Make a local note") => {
                    json!({"role":"assistant", "content":"", "tool_calls":[{"function":{"name":"write_file","arguments":{"path":"local.txt","content":"private-example\n"}}}]})
                }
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

async fn send(svc: &ChatService, model: Option<&str>, cmid: &str, text: &str) -> Value {
    let (_, conv) = call(svc, "POST", "/conversations", model.map(|m| json!({"model": m})).unwrap_or(json!({}))).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": cmid, "text": text})).await;
    assert_eq!(status, 202, "{sent}");
    ended(svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
}

fn texts(m: &Value) -> String {
    m["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "text").map(|p| p["text"].as_str().unwrap().to_string()).collect()
}

fn offered(request: &Value) -> Vec<String> {
    request["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_listed_cloud_model_answers_through_the_apps_engine_with_the_same_rules_as_open_webui() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-cloud-turn-{}", std::process::id()));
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
    // The app's engine is this fake: its port and its cloud pass, as the engine records them.
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::write(support.join(earendel_address::CLOUD_PASS_FILE), PASS).unwrap();
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();

    // A local turn first: what a local model is offered, and that it never carries the pass.
    let local = send(&svc, None, "l1", "How is the weather?").await;
    assert_eq!(local["status"], json!("complete"), "{local}");
    let local_request = seen.lock().unwrap().last().cloned().unwrap();
    assert_eq!(local_request.pass, None, "a local model's request carries no cloud pass");

    // The cloud turn: one write_file round, then the answer.
    let done = send(&svc, Some(CLOUD), "c1", "How is the weather?").await;
    assert_eq!((done["status"].as_str(), done["model"].as_str()), (Some("complete"), Some(CLOUD)), "{done}");
    let requests: Vec<Seen> = seen.lock().unwrap().iter().filter(|s| s.body["model"] == CLOUD).cloned().collect();
    assert_eq!(requests.len(), 2, "two model calls: {requests:?}");
    let tool = requests[1].body["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap();
    let receipt: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
    assert_eq!(receipt["ok"], true);
    assert_eq!(receipt["file"]["size"], 5);
    assert!(receipt.get("readback").is_none(), "local readback stays off the cloud wire");
    assert!(!tool.to_string().contains("hello"));
    for r in &requests {
        assert_eq!(r.pass.as_deref(), Some(PASS), "the engine's cloud pass goes with every cloud call");
        let system = r.body["messages"][0]["content"].as_str().unwrap_or_default();
        assert!(system.starts_with("You are Arc, using Claude Sonnet 5.5 by Anthropic in this chat."), "{system}");
        assert!(!system.contains("offline on this Mac"), "{system}");
    }
    // The tools are the local turn's, less what the Open WebUI path keeps from a cloud model.
    let kept: Vec<String> = offered(&local_request.body).into_iter().filter(|t| earendel_host::chat_v1::cloud::keeps(t)).collect();
    assert_eq!(offered(&requests[0].body), kept);
    assert!(kept.contains(&"write_file".to_string()));
    // Past sessions is on by default (1.53.0): the local turn has its search, a cloud turn never has
    // it nor `ricorda` (`local_only` in `GET /tools`). The connectors a cloud turn may have
    // (`cloud::keeps`); here none is connected.
    assert!(offered(&local_request.body).contains(&"cerca_sessioni".to_string()), "{:?}", offered(&local_request.body));
    for local_only in ["cerca_sessioni", "ricorda"] {
        assert!(!offered(&requests[0].body).contains(&local_only.to_string()), "{local_only} offered to a cloud model");
    }
    let answer = texts(&done);
    assert_eq!(answer.matches("la conversazione è uscita dal Mac").count(), 1, "the notice shows once: {answer:?}");
    assert!(answer.starts_with(NOTICE) && answer.ends_with("Done."), "{answer:?}");

    // A later cloud turn in the same conversation cannot replay a local receipt.
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap();
    let path = format!("/conversations/{conv}/messages");
    let (_, local) = call(&svc, "POST", &path, json!({"client_message_id":"note", "text":"Make a local note"})).await;
    let stored = ended(&svc, conv, local["assistant"]["id"].as_str().unwrap()).await;
    assert!(!stored.to_string().contains("exact_utf8"));
    let before = seen.lock().unwrap().len();
    assert!(seen.lock().unwrap()[before - 1].body.to_string().contains("exact_utf8"));
    let (_, switched) = call(&svc, "POST", &path, json!({"client_message_id":"switch", "text":"Hello", "model":CLOUD})).await;
    let reply = ended(&svc, conv, switched["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(reply["model"], CLOUD);
    let later = seen.lock().unwrap()[before..].to_vec();
    assert!(!later.is_empty());
    for r in later {
        assert_eq!(r.body["model"], CLOUD);
        assert!(!r.body.to_string().contains("exact_utf8"));
        assert!(!r.body.to_string().contains("private-example"));
    }

    // A conversation's chosen local model answers its turns (§3: «the chosen model id»).
    let chosen = send(&svc, Some("qwen3.8:27b"), "l2", "Hi").await;
    assert_eq!((chosen["status"].as_str(), chosen["model"].as_str()), (Some("complete"), Some("qwen3.8:27b")), "{chosen}");
    assert_eq!(seen.lock().unwrap().last().unwrap().body["model"], json!("qwen3.8:27b"));
    // A name no chat model has (an Open WebUI import's old model, a client the host lends no check):
    // the default answers and the answer names it, as the app's chat_model() does (6a).
    let old = send(&svc, Some("gone-model:7b"), "l3", "Hi").await;
    assert_eq!((old["status"].as_str(), old["model"].as_str()), (Some("complete"), Some("qwen3.5:9b")), "{old}");
    assert_eq!(seen.lock().unwrap().last().unwrap().body["model"], json!("qwen3.5:9b"));

    // A cloud id the engine does not list now (cloud off, no key, no price): the default local
    // model answers and the answer names it; nothing goes out with the cloud name or the pass.
    let before = seen.lock().unwrap().len();
    let off = send(&svc, Some("cloud/xai/grok-9"), "c2", "Hi").await;
    assert_eq!((off["status"].as_str(), off["model"].as_str()), (Some("complete"), Some("qwen3.5:9b")), "{off}");
    let after: Vec<Seen> = seen.lock().unwrap()[before..].to_vec();
    assert!(after.iter().all(|s| s.body["model"] == "qwen3.5:9b" && s.pass.is_none()), "{after:?}");

    // A runner pointed at another port than the app's engine never sends the pass there: the turn
    // fails before any request.
    let (other, other_seen) = engine();
    let elsewhere = ArcRunner { projects: projects.clone(), engine_port: Some(other), web: None };
    let svc2 = ChatService::open(&dir.join("chat2"), Config::default(), Arc::new(elsewhere)).unwrap();
    let refused = send(&svc2, Some(CLOUD), "c3", "Hi").await;
    assert_eq!(refused["status"], json!("failed"), "{refused}");
    assert!(other_seen.lock().unwrap().iter().all(|s| s.body["model"] != CLOUD), "nothing reached another port");

    // A routine's monitor note (coordinator, 2026-12-04): a cloud model reads the check's command
    // and lines only with the project's cloud consent; a local model always reads them.
    use earendel_host::routines::{schedule::{Schedule, System}, service, store, Monitor, Routine};
    let project = "progetto-0123456789ab";
    let folder = projects.join(service::owner_of("test-person")).join(project);
    std::fs::create_dir_all(&folder).unwrap();
    let mut watch = Routine::new("r1".into(), "Folder".into(), "tell me what changed".into(), project.into(), Schedule::EveryHours { hours: 1 }, 0, &System);
    watch.monitor = Some(Monitor { command: "ls -la private".into(), hash: Some("h".into()), output: "plan-secret.txt".into(), previous: "old.txt".into() });
    store::save(&folder, std::slice::from_ref(&watch)).unwrap();
    let text = service::run_text(&watch);
    let system_of = |model: &str| {
        let s = seen.lock().unwrap();
        s.iter().rev().find(|r| r.body["model"] == model).map(|r| r.body["messages"][0]["content"].as_str().unwrap_or_default().to_string()).unwrap()
    };
    send(&svc, Some("qwen3.5:9b"), "r-local", &text).await;
    let local = system_of("qwen3.5:9b");
    assert!(local.contains("<routine>") && local.contains("ls -la private") && local.contains("plan-secret.txt"), "{local}");
    send(&svc, Some(CLOUD), "r-cloud", &text).await;
    let cloud = system_of(CLOUD);
    assert!(cloud.contains("<routine>") && cloud.contains("cloud consent"), "the note stays: {cloud}");
    assert!(!cloud.contains("ls -la private") && !cloud.contains("plan-secret.txt") && !cloud.contains("old.txt"), "{cloud}");
    earendel_host::cloud_projects::set_consent(&folder, true, 0).unwrap();
    send(&svc, Some(CLOUD), "r-consent", &text).await;
    let consented = system_of(CLOUD);
    assert!(consented.contains("ls -la private") && consented.contains("plan-secret.txt"), "{consented}");
    let _ = std::fs::remove_dir_all(&dir);
}
