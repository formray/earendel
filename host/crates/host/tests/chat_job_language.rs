//! Giuseppe's rc.4 job (e7e91c21…, started 01:28, delivered 01:42, the app's `language` file «it»
//! from 01:33): the delivery listed «some commands ran in the Mac's open terminal…» in English beside
//! «Cosa Arc non ha eseguito: …» in Italian. The runner took the language once, when the job started
//! (runner.rs `project`: `let english = earendel_i18n::english()`), and turned the job's notes into it at
//! the end; the job itself had written them in the language of that moment.
//!
//! The host follows the app's language at the moment it writes, without a restart: here the app is in
//! English when the job starts and the person turns it to Italian while it runs (the scripted engine
//! writes the file as the job finishes); everything the delivery says is then Italian.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

const REQUEST: &str = "Make a small page that says hello";

/// The chat's call starts a job; the job's loop runs one command, then (as the person switches the app
/// to Italian) finishes; the chat's call after the job answers «Done.».
fn engine(language: PathBuf) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let loop_calls = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let (loop_calls, language) = (loop_calls.clone(), language.clone());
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
                if !first.starts_with("POST /api/chat") {
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
                    return;
                }
                let tools: Vec<&str> = request["tools"].as_array().map(|t| t.iter().filter_map(|t| t["function"]["name"].as_str()).collect()).unwrap_or_default();
                let answered = request["messages"].as_array().is_some_and(|m| m.iter().any(|m| m["role"] == "tool"));
                let call = |name: &str, arguments: Value| json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": arguments}}]});
                let message = if tools.contains(&"start_project") {
                    if answered {
                        json!({"role": "assistant", "content": "Done."})
                    } else {
                        call("start_project", json!({"task": "hello page", "runtime": "node", "graphical": false, "save_to_desktop": false}))
                    }
                } else if tools.contains(&"finish") {
                    match loop_calls.fetch_add(1, Ordering::SeqCst) {
                        0 => call("run_command", json!({"command": "echo hello > hello.txt"})),
                        _ => {
                            // The person turns the app to Italian while the job runs.
                            std::fs::write(&language, "it\n").unwrap();
                            call("finish", json!({"summary": "hello.txt says hello."}))
                        }
                    }
                } else {
                    json!({"role": "assistant", "content": "Done."})
                };
                let streamed = request["stream"] != false;
                let whole = if streamed {
                    format!("{}\n{}\n", json!({"message": message, "done": false}),
                        json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5}))
                } else {
                    json!({"message": message, "done": true}).to_string()
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{whole}", whole.len());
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
    for _ in 0..4800 {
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
async fn a_delivery_speaks_the_apps_language_when_it_is_written() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-job-language-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let language = support.join("language");
    let port = engine(language.clone());
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    // The app's file decides, as in the app: no developer override.
    std::env::remove_var("EARENDEL_LANGUAGE");
    std::fs::write(&language, "en\n").unwrap();
    earendel_i18n::install();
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
    assert_eq!(std::fs::read_to_string(&language).unwrap(), "it\n", "the language changed while the job ran");

    let text: String = answer["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "text").map(|p| p["text"].as_str().unwrap().to_string()).collect();
    assert!(text.starts_with("Preparing the local project."), "before the job the app was in English: {text}");
    let job = &snap["jobs"].as_array().unwrap()[0];
    assert_eq!(job["status"], "delivered", "{job}");
    let summary = job["delivery"]["summary"].as_str().unwrap();
    assert!(summary.contains("terminale aperto del Mac"), "the open-terminal note, in the app's language at delivery: {summary}");
    assert!(!summary.contains("open terminal"), "no English note after the switch to Italian: {summary}");
    // 0.5's first sentence of a delivery (owned.rs: the host's headline, then what was made), in the
    // language at delivery (6a, rc.5: live the card had only the model's «index.html»).
    let headline = job["delivery"]["headline"].as_str().unwrap_or_else(|| panic!("a delivered job has a headline: {job}"));
    assert!(headline.starts_with("Fatto. "), "the host's headline, then what was made: {headline}");
    assert!(headline.len() > "Fatto. ".len() + 10, "what was made follows the headline: {headline}");
    let _ =std::fs::remove_dir_all(&dir);
}
