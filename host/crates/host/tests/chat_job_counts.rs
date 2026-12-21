//! A job card's «Changed N files +X −Y» describes one set of files, the one Review or undo shows (0.5's
//! answer line «N file cambiati · +X −Y» counted and summed the journal review's files, v0.5.0-rc.1
//! developer_runtime/live.rs `undo_card`). The project's ARC.md, which the host writes at each delivery, is
//! memory: the journal leaves it out (journal.rs `manifest_of`), and 0.5 kept it at `.earendel/ARC.md`, out
//! of both. rc.17 walk, 2026-12-09: with ARC.md in the card's list and no count for it, every delivered job
//! showed «Changed 41 files» and no total.
//!
//! A whole chat job through the real runner, on a loopback engine (no model): the chat's turn calls
//! `start_project`, the job writes 15 files of three lines, five a turn (more than the 12 diffs a job keeps
//! for display), then finishes; the host writes ARC.md on delivery. A second conversation on the
//! same isolated host checks live replies while another list is in progress.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const FILES: usize = 15;

const QUESTION: &str = "Which part is left to write?";
const FIRST: &str = "I am putting the parts in separate files.";
const ANSWER: &str = "I still need to write the final part.";

fn update_turn(messages: &[Value], answered: usize) -> Value {
    let call = |name: &str, args: Value| json!({"function":{"name":name,"arguments":args}});
    let say = |line: &str| call("send_message_to_user", json!({"message":line}));
    let write = |path: &str| call("write_file", json!({"path":path,"content":"part\n"}));
    let heard = messages.iter().any(|m| m["content"].as_str().is_some_and(|s| s.contains(QUESTION)));
    let wrote_last = messages.iter().any(|m| m["role"] == "tool" && m["content"].as_str().is_some_and(|s| s.contains("final-part.txt")));
    let calls = if answered == 0 {
        vec![say(FIRST)]
    } else if wrote_last || answered > 24 {
        vec![call("finish", json!({"summary":"The list is ready."}))]
    } else if heard {
        vec![say(ANSWER), write("final-part.txt")]
    } else {
        // Pace the scripted generation while the inbox is polled. Only the actual question
        // in a subsequent request triggers the answer, never a timer or a fixed turn number.
        std::thread::sleep(Duration::from_millis(250));
        vec![write(&format!("part-{answered}.txt"))]
    };
    json!({"role":"assistant","thinking":"private planning","content":"","tool_calls":calls})
}

fn engine(updates: Arc<AtomicBool>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let updates = updates.load(Ordering::Acquire);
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
                let messages = request["messages"].as_array().cloned().unwrap_or_default();
                let answered = messages.iter().filter(|m| m["role"] == "tool").count();
                let message = if tools.contains(&"start_project") {
                    if answered == 0 {
                        json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "start_project",
                            "arguments": {"task": "make a list of parts", "runtime": "node", "graphical": false, "save_to_desktop": false}}}]})
                    } else {
                        json!({"role": "assistant", "content": "Done."})
                    }
                } else if updates && tools.contains(&"write_file") && tools.contains(&"send_message_to_user") {
                    update_turn(&messages, answered)
                } else if tools.contains(&"write_file") {
                    // Five files a turn (a model's parallel calls), then finish.
                    let turn = answered / 5;
                    if turn * 5 < FILES {
                        let calls: Vec<Value> = (turn * 5..(turn * 5 + 5).min(FILES))
                            .map(|i| json!({"function": {"name": "write_file", "arguments": {"path": format!("part{i:02}.txt"), "content": "a\nb\nc\n"}}}))
                            .collect();
                        json!({"role": "assistant", "content": "", "tool_calls": calls})
                    } else {
                        json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "finish", "arguments": {"summary": "Wrote the parts."}}}]})
                    }
                } else {
                    json!({"role": "assistant", "content": "ok"})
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

#[tokio::test]
async fn a_job_cards_files_and_lines_are_review_or_undos_set_without_arc_md() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-job-counts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects) = (dir.join("support"), dir.join("home"), dir.join("projects"));
    for d in [&support, &home, &projects] {
        std::fs::create_dir_all(d).unwrap();
    }
    let updates = Arc::new(AtomicBool::new(false));
    let port = engine(updates.clone());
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
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "c1", "text": "Make a list of parts."})).await;
    assert_eq!(status, 202, "{sent}");

    let mut job = Value::Null;
    for _ in 0..2400 {
        let (_, jobs) = call(&svc, "GET", &format!("/jobs?conversation={conv}"), Value::Null).await;
        job = jobs["jobs"][0].clone();
        if job["status"].is_string() && job["status"] != "running" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(job["status"], "delivered", "{job}");
    let (_, got) = call(&svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    assert_eq!(got["conversation"]["title"], "List of Parts", "replace the opening command with the subject");
    let folder = std::path::Path::new(job["project_dir"].as_str().unwrap());
    assert!(folder.join("ARC.md").is_file(), "the host wrote the project's memory: the case this test is about");
    // The folder the job made is named by the request for the sidebar; like ARC.md, not one of its files.
    let named = earendel_host::developer_sessions::chat_projects::read_name(folder);
    assert_eq!(named.as_deref(), Some("List of Parts"), "a short, defined name: {folder:?}");
    let request = earendel_host::developer_sessions::chat_projects::read_request(folder);
    assert!(request.as_deref().is_some_and(|r| r.starts_with("Make a list of parts")), "{request:?}");
    assert!(folder.file_name().unwrap().to_str().unwrap().starts_with("list-of-parts-"), "the folder takes the name: {folder:?}");

    let review = earendel_job::journal::review(folder).unwrap();
    let mut reviewed: Vec<String> = review["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().to_string()).collect();
    reviewed.sort();
    let truth: Vec<String> = (0..FILES).map(|i| format!("part{i:02}.txt")).collect();
    assert_eq!(reviewed, truth, "Review or undo shows the job's files, not ARC.md");

    let changes = job["changes"].as_array().unwrap();
    let mut listed: Vec<String> = changes.iter().map(|c| c["path"].as_str().unwrap().to_string()).collect();
    listed.sort();
    assert_eq!(listed, reviewed, "the card's files are Review or undo's: «Changed {FILES} files»");
    assert!(changes.iter().all(|c| c["plus"].is_u64() && c["minus"].is_u64()), "every listed file has its count, so the card shows a total: {changes:?}");
    let plus: u64 = changes.iter().map(|c| c["plus"].as_u64().unwrap()).sum();
    let minus: u64 = changes.iter().map(|c| c["minus"].as_u64().unwrap()).sum();
    assert_eq!((plus, minus), (3 * FILES as u64, 0), "the total is the whole change's lines");
    updates.store(true, Ordering::Release);
    tokio::time::timeout(Duration::from_secs(60), live_replies(&svc)).await.expect("live reply and delivery");
    let _ = std::fs::remove_dir_all(&dir);
}

// One test process owns the support folder and loopback engine environment.
async fn live_replies(svc: &ChatService) {
    let (_, conv) = call(svc, "POST", "/conversations", json!({})).await;
    let id = conv["id"].as_str().unwrap();
    let mut stream = svc.store_of(id).subscribe(id);
    let path = format!("/conversations/{id}/messages");
    let (status, sent) = call(svc, "POST", &path, json!({"client_message_id":"start","text":"Make another parts list."})).await;
    assert_eq!(status, 202, "{sent}");
    let mut anchor = sent["assistant"]["id"].clone();
    let mut seen = Vec::new();
    let mut job_id = Value::Null;
    loop {
        let event = stream.recv().await.unwrap();
        match event.body.name() {
            "job.started" => job_id = serde_json::to_value(&event.body).unwrap()["data"]["id"].clone(),
            "job.update" => {
                let frame = serde_json::to_value(&event.body).unwrap();
                let data = &frame["data"];
                assert_eq!(data["job_id"], job_id);
                let update = &data["update"];
                assert_eq!(update["after_message_id"], anchor);
                assert_eq!(update["text"], [FIRST, ANSWER][seen.len()]);
                assert!(update["at"].as_i64().unwrap() > 0);
                assert!(!frame.to_string().contains("private planning"));
                seen.push(update.clone());
                if seen.len() == 1 {
                    let snap = svc.snapshot(id).unwrap();
                    assert_eq!(snap.jobs[0].id, data["job_id"].as_str().unwrap());
                    assert_eq!(snap.jobs[0].status, earendel_chat::model::JobStatus::Running);
                    let (status, asked) = call(svc, "POST", &path, json!({"client_message_id":"ask","text":QUESTION})).await;
                    assert_eq!(status, 202, "{asked}");
                    assert_eq!(asked["assistant"]["id"], anchor);
                    anchor = asked["user"]["id"].clone();
                }
            }
            "job.finished" => assert_eq!(seen.len(), 2, "both updates arrived before delivery"),
            "turn.finished" => break,
            _ => {}
        }
    }
    let (_, snap) = call(svc, "GET", &format!("/conversations/{id}"), Value::Null).await;
    assert_eq!(snap["jobs"].as_array().unwrap().len(), 1);
    let job = &snap["jobs"][0];
    assert_eq!(job["status"], "delivered", "{job}");
    assert_eq!(seen.len(), 2, "one spontaneous update, one direct reply");
    assert_eq!(job["updates"], json!(seen));
    let folder = std::path::Path::new(job["project_dir"].as_str().unwrap());
    assert_eq!(std::fs::read_to_string(folder.join("final-part.txt")).unwrap(), "part\n");
}
