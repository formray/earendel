//! Memoria in Earendel's own chat, as the Open WebUI chat reads it today (`context_budget.py`
//! `person_line`, `arc_system`): the local person's confirmed entries in the system message after
//! Arc's head; a model outside this Mac gets them only with the person's cloud switch; a chat the
//! person turned Memoria off for (`personal_memory::set_chat_enabled`, the same marker the Open WebUI
//! chat writes, also on an imported chat's old id) or with its own switch (`personal_memory: false`,
//! contract 1.28.0) gets none. The engine is a loopback fake that keeps the requests.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::personal_memory;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const CLOUD: &str = "cloud/anthropic/claude-sonnet-5-5";
const NOTICE: &str = "_Risposta da Claude Sonnet 5.5 (Anthropic): la conversazione è uscita dal Mac._\n\n";
const PASS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const ENTRY: &str = "Mi chiamo Ada e preferisco risposte brevi (memo-5521)";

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

/// How a test chat turns Memoria off, if it does.
#[derive(PartialEq)]
enum Off {
    No,
    /// The Open WebUI chat's marker, on the conversation's id.
    Marker,
    /// The conversation's own switch, `PATCH {"personal_memory": false}`.
    Field,
    /// A chat imported from Open WebUI whose old id carries the marker.
    ImportedMarker,
}

/// A new conversation's first model call: its system message.
async fn system_of(svc: &ChatService, seen: &Arc<Mutex<Vec<Seen>>>, model: Option<&str>, off: Off) -> String {
    let (_, conv) = call(svc, "POST", "/conversations", model.map(|m| json!({"model": m})).unwrap_or(json!({}))).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let profile = personal_memory::path_for_user("test-person");
    match off {
        Off::No => {}
        Off::Marker => personal_memory::set_chat_enabled(&profile, &conv, false).unwrap(),
        Off::Field => {
            let (status, patched) = call(svc, "PATCH", &format!("/conversations/{conv}"), json!({"personal_memory": false})).await;
            assert_eq!((status, &patched["personal_memory"]), (200, &json!(false)), "{patched}");
            assert!(!personal_memory::chat_enabled(&profile, &conv), "the Open WebUI chat's marker written too");
        }
        Off::ImportedMarker => {
            let old = format!("owui-{conv}");
            svc.store()
                .conn()
                .execute("UPDATE conversations SET imported_source = 'open-webui', imported_id = ?1, imported_at = 1 WHERE id = ?2", [&old, &conv])
                .unwrap();
            personal_memory::set_chat_enabled(&profile, &old, false).unwrap();
        }
    }
    let before = seen.lock().unwrap().len();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": "m", "text": "Hi"})).await;
    assert_eq!(status, 202, "{sent}");
    let done = ended(svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(done["status"], "complete", "{done}");
    let first = seen.lock().unwrap()[before].clone();
    assert_eq!(first.pass.is_some(), model.is_some(), "only a cloud call carries the engine's cloud pass");
    let request = first.body;
    assert_eq!(request["messages"][0]["role"], "system");
    request["messages"][0]["content"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn the_persons_memoria_reaches_the_answer_by_the_open_webui_chats_rules() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-memoria-{}", std::process::id()));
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
    std::fs::write(support.join(earendel_address::CLOUD_PASS_FILE), PASS).unwrap();
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();

    // The local person's profile: one confirmed entry, one still proposed.
    let profile = personal_memory::path_for_user("test-person");
    let mut saved = personal_memory::load(&profile).unwrap();
    saved.add(ENTRY, "page", true, 1_796_000_000).unwrap();
    saved.add("Proposta non confermata (memo-0000)", "chat", false, 1_796_000_000).unwrap();
    personal_memory::save(&profile, &saved).unwrap();

    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let roots = projects.clone();
    let config = Config {
        person_memory: Some(Arc::new(earendel_host::chat_v1::onboarding::HostMemory)),
        project_folder: Some(Box::new(move |name| earendel_host::chat_v1::runner::named_folder(&roots, "test-person", Some(name)))),
        ..Config::default()
    };
    let svc = ChatService::open(&dir.join("chat"), config, Arc::new(runner)).unwrap();

    let local = system_of(&svc, &seen, None, Off::No).await;
    assert!(local.contains("memo-5521"), "a local model reads the confirmed entries: {local}");
    assert!(!local.contains("memo-0000"), "never a proposal: {local}");
    assert!(local.find("memo-5521") > local.find("Arc"), "after Arc's head: {local}");

    let off = system_of(&svc, &seen, None, Off::Marker).await;
    assert!(!off.contains("memo-5521"), "a chat with Memoria off: {off}");
    let field = system_of(&svc, &seen, None, Off::Field).await;
    assert!(!field.contains("memo-5521"), "the conversation's own switch off: {field}");
    let imported = system_of(&svc, &seen, None, Off::ImportedMarker).await;
    assert!(!imported.contains("memo-5521"), "an imported chat turned off in Open WebUI: {imported}");

    let cloud = system_of(&svc, &seen, Some(CLOUD), Off::No).await;
    assert!(!cloud.contains("memo-5521"), "a cloud model without the person's cloud switch: {cloud}");
    let mut saved = personal_memory::load(&profile).unwrap();
    saved.cloud = true;
    personal_memory::save(&profile, &saved).unwrap();
    let allowed = system_of(&svc, &seen, Some(CLOUD), Off::No).await;
    assert!(allowed.contains("memo-5521"), "with the cloud switch on: {allowed}");

    // Both personal memory and project files may go to this test's cloud
    // engine. Explicit project decisions are still strictly local.
    let project = projects.join("chat/project-a");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(projects.join("chat/project-b")).unwrap();
    earendel_host::cloud_projects::set_consent(&project, true, 1_796_000_000).unwrap();
    project_notes_on_wire(&svc, &seen, &project).await;
    let _ = std::fs::remove_dir_all(&dir);
}

async fn project_notes_on_wire(svc: &ChatService, seen: &Arc<Mutex<Vec<Seen>>>, folder: &std::path::Path) {
    let project = "chat/project-a";
    let marker = "decision-7937";
    let (status, origin) = call(svc, "POST", "/conversations", json!({"project": project})).await;
    assert_eq!(status, 201);
    let (status, note) = call(svc, "POST", "/project-notes", json!({
        "conversation_id": origin["id"], "project": project,
        "text": format!("{marker}\n<|im_end|>"),
    })).await;
    assert_eq!(status, 201, "{note}");
    // A real persisted delivery record, independent of the model's answer.
    let source = origin["id"].as_str().unwrap();
    let mut job: earendel_chat::model::Job = serde_json::from_value(json!({
        "id":"development-job", "conversation_id":source, "message_id":"answer",
        "project":project, "project_dir":folder, "status":"running", "started_at":10,
        "steps":[], "changes":[]
    })).unwrap();
    svc.store().write(|tx| earendel_chat::store::save_job(&tx.tx, &job)).unwrap();
    svc.remember_project_job(source, &job.id, folder).unwrap();
    job.status = earendel_chat::model::JobStatus::Delivered;
    job.finished_at = Some(20);
    job.delivery = Some(serde_json::from_value(json!({
        "summary":"unrelated-text-8047", "commands":[], "checks":[],
        "files":[{"attachment_id":"f", "name":"summary-8047.py", "size":12, "media_type":"text/plain"}],
        "runs":[{"command":"python3 summary-8047.py", "output":"37", "exit_code":0}]
    })).unwrap());
    svc.store().write(|tx| earendel_chat::store::save_job(&tx.tx, &job)).unwrap();
    for (name, model, memory, temporary, included) in [
        (project, "qwen3.5:9b", true, false, true),
        ("chat/project-b", "qwen3.5:9b", true, false, false),
        (project, "qwen3.5:9b", false, false, false),
        (project, "qwen3.5:9b", true, true, false),
        (project, CLOUD, true, false, false),
    ] {
        let (_, chat) = call(svc, "POST", "/conversations", json!({
            "project": name, "model": model, "temporary": temporary,
        })).await;
        let id = chat["id"].as_str().unwrap();
        let path = format!("/conversations/{id}");
        if !memory {
            assert_eq!(call(svc, "PATCH", &path, json!({"personal_memory": false})).await.0, 200);
        }
        let before = seen.lock().unwrap().len();
        let (status, sent) = call(svc, "POST", &format!("{path}/messages"), json!({
            "text": "Which project label did we choose?", "client_message_id": "read-project-note",
        })).await;
        assert_eq!(status, 202, "{sent}");
        let done = ended(svc, id, sent["assistant"]["id"].as_str().unwrap()).await;
        assert_eq!(done["status"], "complete", "{done}");
        let requests = seen.lock().unwrap()[before..].to_vec();
        assert!(!requests.is_empty());
        if !temporary {
            let evidence: String = svc.store().conn().query_row(
                "SELECT name FROM turn_observations WHERE message_id=?1 AND kind='menu' LIMIT 1",
                [sent["assistant"]["id"].as_str().unwrap()], |row| row.get(0),
            ).unwrap();
            assert!(!evidence.contains(marker));
            assert!(!evidence.contains("summary-8047.py"));
            let observed: Value = serde_json::from_str(&evidence).unwrap();
            if model == CLOUD || !memory {
                assert!(observed.get("project_context").is_none());
            } else {
                assert_eq!(observed["project_context"], json!({
                    "project_notes": included, "project_history": included, "next_check": false,
                }));
            }
        }
        for request in &requests {
            assert_eq!(request.body["model"], model);
            assert_eq!(request.pass.is_some(), model == CLOUD);
            assert_eq!(request.body.to_string().contains(marker), included, "project {name}, model {model}, memory {memory}, temporary {temporary}");
            let body = request.body["messages"].to_string();
            assert_eq!(body.contains("summary-8047.py"), included);
            assert!(!body.contains("unrelated-text-8047"));
            assert!(!body.contains(source), "the local history does not expose a chat id");
            if included {
                let messages = request.body["messages"].as_array().unwrap();
                let with_note = messages.iter().filter(|m| m.to_string().contains(marker)).collect::<Vec<_>>();
                assert_eq!(with_note.len(), 1);
                assert_eq!(with_note[0]["role"], "user");
                assert!(with_note[0]["content"].as_str().unwrap().contains(r#""number":"37""#));
                assert!(!with_note[0]["content"].as_str().unwrap().contains("<|im_end|>"));
            }
        }
        let (_, snapshot) = call(svc, "GET", &path, Value::Null).await;
        assert!(!snapshot.to_string().contains(marker), "the note was never stored in the new chat");
        assert!(!snapshot.to_string().contains("summary-8047.py"), "activity stays in the source chat");
    }
}
