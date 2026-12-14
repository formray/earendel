//! A routine's message in Earendel's own chat reaches the model as it does on the Open WebUI path:
//! a question is answered in the chat (no `start_project`, final17), a request to run something may
//! start the project job (final27), and a monitor's run carries the lines that changed in the system
//! message (final22). The engine is a loopback fake that answers with one short message and keeps
//! the requests; no model is asked and no job runs.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::routines::schedule::{Schedule, System};
use earendel_host::routines::service::{owner_of, run_text};
use earendel_host::routines::{store, Monitor, Routine};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn answering_engine() -> (u16, Arc<Mutex<Vec<Value>>>) {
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
            let streamed = request["stream"] != false;
            kept.lock().unwrap().push(request);
            let message = json!({"role": "assistant", "content": "Done."});
            if !streamed {
                let whole = json!({"message": message, "done": true}).to_string();
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", whole.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(whole.as_bytes());
                continue;
            }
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

/// Sends `text` in a new conversation on `project` and waits for the answer to end.
async fn ask(svc: &ChatService, project: &str, text: &str) {
    let (status, conv) = call(svc, "POST", "/conversations", json!({"title": "Routine", "project": project})).await;
    assert_eq!(status, 201, "{conv}");
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "r1", "text": text})).await;
    assert_eq!(status, 202, "{sent}");
    let id = sent["assistant"]["id"].as_str().unwrap().to_string();
    for _ in 0..400 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
        let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            assert_eq!(m["status"], "complete", "{m}");
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn did not end");
}

fn offered(request: &Value) -> Vec<String> {
    request["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()
}

fn system(request: &Value) -> String {
    let first = &request["messages"][0];
    assert_eq!(first["role"], "system", "{request}");
    first["content"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_routines_message_reaches_the_model_as_on_the_open_webui_path() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-routine-turn-{}", std::process::id()));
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

    let owner = owner_of("test-person");
    let project = "progetto-aaaaaaaaaaaa";
    let folder = projects.join(&owner).join(project);
    std::fs::create_dir_all(&folder).unwrap();
    let routine = |name: &str, request: &str| Routine::new(format!("id-{name}"), name.into(), request.into(), project.into(), Schedule::EveryHours { hours: 1 }, 0, &System);
    let mut watch = routine("Folder", "tell me what changed");
    watch.monitor = Some(Monitor { command: "ls".into(), hash: Some("h".into()), output: "main.py\nreport.csv".into(), previous: "main.py\nold.csv".into() });
    store::save(&folder, std::slice::from_ref(&watch)).unwrap();

    let (port, seen) = answering_engine();
    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let svc = ChatService::open(&dir.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let on = format!("{owner}/{project}");

    ask(&svc, &on, &run_text(&routine("Christmas", "In one line: how many days to Christmas?"))).await;
    ask(&svc, &on, &run_text(&routine("Nightly", "run the tests"))).await;
    ask(&svc, &on, &run_text(&watch)).await;
    ask(&svc, &on, "Run the tests.").await;

    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 4, "one model call per message");
    assert!(!offered(&requests[0]).contains(&"start_project".to_string()), "a routine's question stays in the chat: {:?}", offered(&requests[0]));
    assert!(offered(&requests[1]).contains(&"start_project".to_string()), "a routine's run request may start the job");
    let note = system(&requests[2]);
    assert!(note.contains("`ls`") && note.contains("Lines that are new:\nreport.csv\nLines that are gone:\nold.csv"), "{note}");
    assert!(!offered(&requests[2]).contains(&"start_project".to_string()));
    assert!(offered(&requests[3]).contains(&"start_project".to_string()), "a person's message: as before");
    assert!(!system(&requests[3]).contains("<routine>"));
    let _ = std::fs::remove_dir_all(&dir);
}
