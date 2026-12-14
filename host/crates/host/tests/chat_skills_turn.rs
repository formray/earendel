//! The person's skills in a turn of the new chat (contract 1.37.0), as b17's Open WebUI applies them
//! today (middleware 2771-2909, native function calling with a session; tools/builtin.py `view_skill`):
//! every active skill is either mentioned on a question of the branch (`Message.skills`: its whole
//! text in `<skill name=…>`, its name before the question's words) or listed in `<available_skills>`
//! for `view_skill`, all appended to the system message. Skills are read from Open WebUI, the one place
//! they are kept; a skill mentioned but no longer active adds nothing. The engine is a loopback fake
//! that keeps the requests; Open WebUI is a fake in this process.

use earendel_chat::service::OpenWebUi;
use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::personal_memory;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Lists `qwen3.5:9b`. A last user message with «[view:ID]» and no tool result yet gets a call of
/// `view_skill` with that id; every other request gets «Ok.».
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
            let asked = last_user.split("[view:").nth(1).and_then(|rest| rest.split(']').next()).map(str::to_string);
            let message = match asked {
                _ if last_user.contains("[now]") && !answered => json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "get_current_timestamp", "arguments": {}}}]}),
                Some(id) if !answered => json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": "view_skill", "arguments": {"id": id}}}]}),
                _ => json!({"role": "assistant", "content": "Ok."}),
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

/// Open WebUI's skills routes as 0.11.4 answers them, over a fixed set; it keeps the paths asked.
struct FakeWebUi {
    skills: Mutex<Vec<Value>>,
    asked: Mutex<Vec<String>>,
}

impl OpenWebUi for FakeWebUi {
    fn get(&self, path: &str) -> Result<Value, String> {
        self.asked.lock().unwrap().push(path.to_string());
        let skills = self.skills.lock().unwrap().clone();
        if path == "/api/v1/skills/" {
            // The list leaves the text out.
            return Ok(Value::Array(skills.iter().map(|s| { let mut s = s.clone(); s.as_object_mut().unwrap().remove("content"); s }).collect()));
        }
        if let Some(id) = path.strip_prefix("/api/v1/skills/id/") {
            return skills.iter().find(|s| s["id"] == id).cloned().ok_or_else(|| "HTTP Error 404: Not Found".to_string());
        }
        Err(format!("HTTP Error 404: Not Found ({path})"))
    }
}

/// Open WebUI listing the skills but failing to give a skill's text.
struct HalfWebUi;

impl OpenWebUi for HalfWebUi {
    fn get(&self, path: &str) -> Result<Value, String> {
        match path {
            "/api/v1/skills/" => Ok(json!([skill("code-review", "Code review", "Reviews a diff", "", true)])),
            _ => Err("HTTP Error 500: Internal Server Error".into()),
        }
    }
}

/// Open WebUI not answering.
struct DownWebUi;

impl OpenWebUi for DownWebUi {
    fn get(&self, _path: &str) -> Result<Value, String> {
        Err("<urlopen error [Errno 61] Connection refused>".into())
    }
}

fn skill(id: &str, name: &str, description: &str, content: &str, active: bool) -> Value {
    json!({"id": id, "user_id": "u-admin", "name": name, "description": description, "meta": {"tags": []}, "is_active": active,
           "access_grants": [], "updated_at": 1, "created_at": 1, "content": content})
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

/// A send: how its answer ended and the requests its turn made.
async fn send(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, conv: &str, body: Value) -> (Value, Vec<Value>) {
    let before = seen.lock().unwrap().len();
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), body).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    (answer, seen.lock().unwrap()[before..].to_vec())
}

async fn new_chat(svc: &ChatService) -> String {
    let (_, conv) = call(svc, "POST", "/conversations", json!({})).await;
    conv["id"].as_str().unwrap().to_string()
}

fn system(request: &Value) -> String {
    request["messages"][0]["content"].as_str().unwrap_or("").to_string()
}

fn users(request: &Value) -> Vec<String> {
    request["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").map(|m| m["content"].as_str().unwrap().to_string()).collect()
}

fn tool_names(request: &Value) -> Vec<String> {
    request["tools"].as_array().map(|t| t.iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()).unwrap_or_default()
}

/// The `view_skill` tool as the oracle recorded b17 offering it.
fn oracle_view_skill() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/engine-1.jsonl");
    let line = std::fs::read_to_string(path).unwrap();
    let body = serde_json::from_str::<Value>(line.lines().next().unwrap()).unwrap()["body"].clone();
    body["tools"].as_array().unwrap().iter().find(|t| t["function"]["name"] == "view_skill").cloned().unwrap()
}

const MANIFEST_BOTH: &str = "\n<available_skills>\n<skill>\n<id>brevity</id>\n<name>Brevity</name>\n<description>Short answers</description>\n</skill>\n<skill>\n<id>code-review</id>\n<name>Code review</name>\n<description>Reviews a diff</description>\n</skill>\n</available_skills>";

const MENTIONED_REVIEW: &str = "\n<skill name=\"Code review\">\nCheck every changed line.\n</skill>\n<available_skills>\n<skill>\n<id>brevity</id>\n<name>Brevity</name>\n<description>Short answers</description>\n</skill>\n</available_skills>";

#[tokio::test]
async fn the_persons_skills_reach_the_turn_as_they_do_today() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-skills-{}", std::process::id()));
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
    let open = |name: &str, webui: Option<Arc<dyn OpenWebUi>>| {
        let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
        ChatService::open(&dir.join(name), Config { open_webui: webui, ..Config::default() }, Arc::new(runner)).unwrap()
    };

    // Without Open WebUI the turn is the one it was: nothing about skills.
    let plain = open("chat-plain", None);
    let a = new_chat(&plain).await;
    let (_, calls) = send(&plain, &seen, &a, json!({"client_message_id": "a1", "text": "Ciao"})).await;
    let bare_system = system(&calls[0]);
    assert!(!bare_system.contains("skill"), "{bare_system}");
    assert!(!tool_names(&calls[0]).contains(&"view_skill".to_string()));

    // Open WebUI's «time» tools stay, as b17 offers them, and the date line points at them.
    let recorded = {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/engine-1.jsonl");
        let body = serde_json::from_str::<Value>(std::fs::read_to_string(path).unwrap().lines().next().unwrap()).unwrap()["body"].clone();
        body["tools"].as_array().unwrap().iter().filter(|t| t["function"]["name"].as_str().unwrap().contains("timestamp")).cloned().collect::<Vec<_>>()
    };
    let offered: Vec<Value> = calls[0]["tools"].as_array().unwrap().iter().filter(|t| t["function"]["name"].as_str().unwrap().contains("timestamp")).cloned().collect();
    assert_eq!(offered, recorded);
    assert!(bare_system.contains(". Per l'ora esatta chiama get_current_timestamp.") || bare_system.contains(". For the exact time call get_current_timestamp."), "{bare_system}");
    let n = new_chat(&plain).await;
    let (answer, calls) = send(&plain, &seen, &n, json!({"client_message_id": "n1", "text": "[now]"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let said: Value = serde_json::from_str(calls[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap()["content"].as_str().unwrap()).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    assert!((said["current_timestamp"].as_i64().unwrap() - now).abs() < 60, "{said}");
    assert!(said["current_iso"].as_str().unwrap().ends_with("+00:00") && said["user_timezone"].is_string(), "{said}");

    // Listed newest first, as Open WebUI lists them; one switched off.
    let webui = Arc::new(FakeWebUi {
        skills: Mutex::new(vec![
            skill("old", "Old", "Not used any more", "Never read.", false),
            skill("code-review", "Code review", "Reviews a diff", "Check every changed line.", true),
            skill("brevity", "Brevity", "Short answers", "Answer in one line.", true),
        ]),
        asked: Mutex::new(Vec::new()),
    });
    let svc = open("chat", Some(webui.clone()));

    // A plain turn: every active skill in the manifest, sorted by id, and view_skill offered.
    let b = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &b, json!({"client_message_id": "b1", "text": "Ciao"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert_eq!(system(&calls[0]), format!("{bare_system}{MANIFEST_BOTH}"), "the system is today's, the manifest at its end");
    let view_skill = calls[0]["tools"].as_array().unwrap().iter().find(|t| t["function"]["name"] == "view_skill").cloned();
    assert_eq!(view_skill, Some(oracle_view_skill()), "view_skill as b17 offers it");
    assert_eq!(users(&calls[0]), vec!["Ciao"]);
    assert_eq!(webui.asked.lock().unwrap().as_slice(), ["/api/v1/skills/"], "one read, no text fetched");

    // A «$» mention: its text in the system before the manifest, its name before the words.
    let c = new_chat(&svc).await;
    webui.asked.lock().unwrap().clear();
    let (_, calls) = send(&svc, &seen, &c, json!({"client_message_id": "c1", "text": "controlla questo", "skills": ["code-review"]})).await;
    assert_eq!(system(&calls[0]), format!("{bare_system}{MENTIONED_REVIEW}"));
    assert_eq!(users(&calls[0]), vec!["Code review controlla questo"]);
    assert_eq!(webui.asked.lock().unwrap().as_slice(), ["/api/v1/skills/", "/api/v1/skills/id/code-review"]);

    // The mention keeps counting at later turns of the branch, as today's tag is read from every
    // message; its text, unchanged in Open WebUI (`updated_at`), is not read again.
    webui.asked.lock().unwrap().clear();
    let (_, calls) = send(&svc, &seen, &c, json!({"client_message_id": "c2", "text": "e ora?"})).await;
    assert_eq!(system(&calls[0]), format!("{bare_system}{MENTIONED_REVIEW}"));
    assert_eq!(users(&calls[0]), vec!["Code review controlla questo", "e ora?"]);
    assert_eq!(webui.asked.lock().unwrap().as_slice(), ["/api/v1/skills/"], "one read per turn");
    // Two questions back, still.
    let (_, calls) = send(&svc, &seen, &c, json!({"client_message_id": "c3", "text": "e poi?"})).await;
    assert_eq!(system(&calls[0]), format!("{bare_system}{MENTIONED_REVIEW}"));
    assert_eq!(users(&calls[0]), vec!["Code review controlla questo", "e ora?", "e poi?"]);
    // Edited in Open WebUI: the next turn reads the new text.
    {
        let mut skills = webui.skills.lock().unwrap();
        let review = skills.iter_mut().find(|s| s["id"] == "code-review").unwrap();
        review["content"] = json!("Check every changed line twice.");
        review["updated_at"] = json!(2);
    }
    let (_, calls) = send(&svc, &seen, &c, json!({"client_message_id": "c3b", "text": "di nuovo"})).await;
    assert_eq!(system(&calls[0]), format!("{bare_system}{}", MENTIONED_REVIEW.replace("line.", "line twice.")));

    // The mentioning question edited without it: on the new branch the skill is only listed again.
    let (_, snap) = call(&svc, "GET", &format!("/conversations/{c}"), Value::Null).await;
    let c1 = snap["messages"].as_array().unwrap().iter().find(|m| m["client_message_id"] == "c1" && m["role"] == "user").unwrap()["id"].as_str().unwrap().to_string();
    let before = seen.lock().unwrap().len();
    let (status, sent) = call(&svc, "POST", &format!("/messages/{c1}/edit"), json!({"client_message_id": "c4", "text": "controlla questo"})).await;
    assert_eq!(status, 202, "{sent}");
    ended(&svc, &c, sent["assistant"]["id"].as_str().unwrap()).await;
    let calls = seen.lock().unwrap()[before..].to_vec();
    assert_eq!(system(&calls[0]), format!("{bare_system}{MANIFEST_BOTH}"));
    assert_eq!(users(&calls[0]), vec!["controlla questo"]);

    // A mention of a skill switched off, or gone: nothing of it, as today.
    let d = new_chat(&svc).await;
    let (_, calls) = send(&svc, &seen, &d, json!({"client_message_id": "d1", "text": "Ciao", "skills": ["old", "gone"]})).await;
    assert_eq!(system(&calls[0]), format!("{bare_system}{MANIFEST_BOTH}"));
    assert_eq!(users(&calls[0]), vec!["Ciao"]);

    // view_skill answers as b17's does: the skill's name and text, or why not (the id as asked).
    let e = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &e, json!({"client_message_id": "e1", "text": "[view:Brevity]"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let result = calls[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap()["content"].clone();
    assert_eq!(result, json!("{\"name\": \"Brevity\", \"content\": \"Answer in one line.\"}"));
    let tool = answer["parts"].as_array().unwrap().iter().find(|p| p["type"] == "tool_call").cloned().unwrap();
    assert_eq!((tool["name"].clone(), tool["status"].clone()), (json!("view_skill"), json!("ok")), "{tool}");
    for (asked, said) in [("old", "{\"error\": \"Skill 'old' not found\"}"), ("Città", "{\"error\": \"Skill 'Citt\\u00e0' not found\"}")] {
        let f = new_chat(&svc).await;
        let (_, calls) = send(&svc, &seen, &f, json!({"client_message_id": "f1", "text": format!("[view:{asked}]")})).await;
        let result = calls[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap()["content"].clone();
        assert_eq!(result, json!(said));
    }

    // No skill at all: nothing added, no view_skill.
    let empty = open("chat-empty", Some(Arc::new(FakeWebUi { skills: Mutex::new(vec![]), asked: Mutex::new(Vec::new()) })));
    let g = new_chat(&empty).await;
    let (_, calls) = send(&empty, &seen, &g, json!({"client_message_id": "g1", "text": "Ciao"})).await;
    assert_eq!(system(&calls[0]), bare_system);
    assert!(!tool_names(&calls[0]).contains(&"view_skill".to_string()));

    // Open WebUI not answering: a turn that names no skill goes on without them; one that names a
    // skill fails saying why, before the model is asked.
    let down = open("chat-down", Some(Arc::new(DownWebUi)));
    let h = new_chat(&down).await;
    let (answer, calls) = send(&down, &seen, &h, json!({"client_message_id": "h1", "text": "Ciao"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert_eq!(system(&calls[0]), bare_system);
    let i = new_chat(&down).await;
    let (answer, calls) = send(&down, &seen, &i, json!({"client_message_id": "i1", "text": "controlla", "skills": ["code-review"]})).await;
    assert_eq!(answer["status"], "failed", "{answer}");
    assert!(answer["error"].as_str().unwrap().contains("Connection refused"), "{answer}");
    assert!(calls.is_empty(), "nothing sent to the model");

    // A named skill whose text Open WebUI fails to give (not gone: 404 is gone): the same.
    let half = open("chat-half", Some(Arc::new(HalfWebUi)));
    let j = new_chat(&half).await;
    let (answer, calls) = send(&half, &seen, &j, json!({"client_message_id": "j1", "text": "controlla", "skills": ["code-review"]})).await;
    assert_eq!(answer["status"], "failed", "{answer}");
    assert!(answer["error"].as_str().unwrap().contains("HTTP Error 500"), "{answer}");
    assert!(calls.is_empty(), "nothing sent to the model");
}
