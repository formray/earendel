//! Open WebUI's built-in tools in a Workspace model's turn (contract 1.37.0, `chat_v1::builtins`):
//! the turn offers the ones Open WebUI's bridge names for the model, with their specs (b17, case 12);
//! notes, automations and the calendar run in Open WebUI through the bridge; `search_chats` and
//! `view_chat` over the host's conversations, an imported one too; `ask_user` as the question card,
//! with b17's answers. Without the bridge the turn runs with the base's tools and says so. Arc's
//! own models never ask the bridge.

use earendel_chat::service::{BridgeCall, BridgeError, OpenWebUi};
use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::personal_memory;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const B17: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/");

/// Lists `qwen3.5:9b`. A last user message with «<<call NAME ARGS>>» and no tool result after it
/// gets that call; every other request gets «Ok.».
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
            let last_user = messages.iter().rposition(|m| m["role"] == "user").unwrap_or(0);
            let asked = messages[last_user]["content"].as_str().unwrap_or("").to_string();
            let answered = messages[last_user..].iter().any(|m| m["role"] == "tool");
            let wanted = asked.split("<<call ").nth(1).and_then(|rest| rest.split(">>").next()).map(str::to_string);
            let message = match wanted {
                Some(call) if !answered => {
                    let (name, args) = call.split_once(' ').unwrap();
                    let args: Value = serde_json::from_str(args).unwrap();
                    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": args}}]})
                }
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


fn tool_names(request: &Value) -> Vec<String> {
    request["tools"].as_array().map(|t| t.iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()).unwrap_or_default()
}


/// What the model read back from its tool: the last tool message of the turn's last request.
fn tool_result(calls: &[Value]) -> String {
    let last = calls.last().unwrap();
    let m = last["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "tool").expect("a tool result");
    m["content"].as_str().unwrap().to_string()
}

/// Open WebUI with the bridge: `reviewer` on `qwen3.5:9b`, the built-ins b17 offered it (case 12),
/// and a fixed answer for each bridged call. Every bridge call is kept.
struct Bridged(Arc<Mutex<Vec<BridgeCall>>>);

impl OpenWebUi for Bridged {
    fn get(&self, path: &str) -> Result<Value, String> {
        match path {
            "/api/v1/skills/" => Ok(json!([])),
            _ => Err("HTTP Error 404: Not Found".into()),
        }
    }
    fn model_row(&self, id: &str) -> Result<Option<Value>, String> {
        Ok((id == "reviewer").then(|| json!({"id": "reviewer", "base_model_id": "qwen3.5:9b", "name": "Reviewer", "is_active": true, "meta": {}, "params": {}})))
    }
    fn bridge(&self, call: &BridgeCall) -> Result<Value, BridgeError> {
        self.0.lock().unwrap().push(call.clone());
        match call.op.as_str() {
            "builtin_tools" => Ok(serde_json::from_str(&std::fs::read_to_string(format!("{B17}bridge-builtins-reviewer.json")).unwrap()).unwrap()),
            "call_tool" => Ok(json!({"content": "{\"status\": \"success\", \"id\": \"n-1\", \"title\": \"Groceries\"}"})),
            other => Err(BridgeError::Failed(format!("unknown op: {other}"))),
        }
    }
}

/// Open WebUI without the bridge (setup has not pinned it yet).
struct Unbridged;

impl OpenWebUi for Unbridged {
    fn get(&self, path: &str) -> Result<Value, String> {
        match path {
            "/api/v1/skills/" => Ok(json!([])),
            _ => Err("HTTP Error 404: Not Found".into()),
        }
    }
    fn model_row(&self, id: &str) -> Result<Option<Value>, String> {
        Bridged(Default::default()).model_row(id)
    }
    fn bridge(&self, _call: &BridgeCall) -> Result<Value, BridgeError> {
        Err(BridgeError::Missing("Action not found: earendel_bridge".into()))
    }
}

/// Open WebUI with the bridge and `keeper`, the Workspace model of case 25 (b17): «Logistics manual»
/// attached; and `legacy`, the same calling tools the legacy way. Every bridge call is kept.
struct Knowing(Arc<Mutex<Vec<BridgeCall>>>);

fn recorded(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{B17}{name}")).unwrap()).unwrap()
}

impl OpenWebUi for Knowing {
    fn get(&self, path: &str) -> Result<Value, String> {
        Bridged(Default::default()).get(path)
    }
    fn model_row(&self, id: &str) -> Result<Option<Value>, String> {
        let mut row = recorded("model-reviewer-knowledge.json");
        row["id"] = json!(id);
        match id {
            "keeper" => Ok(Some(row)),
            "legacy" => {
                row["params"]["function_calling"] = json!("legacy");
                Ok(Some(row))
            }
            _ => Ok(None),
        }
    }
    fn bridge(&self, call: &BridgeCall) -> Result<Value, BridgeError> {
        self.0.lock().unwrap().push(call.clone());
        match call.op.as_str() {
            "builtin_tools" => Ok(recorded("bridge-builtins-reviewer-knowledge.json")),
            "call_tool" => Ok(recorded("bridge-call-27.json")),
            other => Err(BridgeError::Failed(format!("unknown op: {other}"))),
        }
    }
}

/// `keeper` of [`Knowing`] in an Open WebUI whose bridge is missing (or of another version).
struct KnowingUnbridged;

impl OpenWebUi for KnowingUnbridged {
    fn get(&self, path: &str) -> Result<Value, String> {
        Bridged(Default::default()).get(path)
    }
    fn model_row(&self, id: &str) -> Result<Option<Value>, String> {
        Knowing(Default::default()).model_row(id)
    }
    fn bridge(&self, _call: &BridgeCall) -> Result<Value, BridgeError> {
        Err(BridgeError::Missing("Action not found: earendel_bridge".into()))
    }
}

/// An Open WebUI database with one chat to import: «Canoe trip», a question and its answer.
fn source(dir: &std::path::Path) -> std::path::PathBuf {
    let db = dir.join("source-webui.db");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE chat (id TEXT PRIMARY KEY, user_id TEXT, title TEXT, created_at BIGINT, updated_at BIGINT, archived BOOLEAN,
           chat JSON, pinned BOOLEAN, folder_id TEXT);
         CREATE TABLE chat_message (id TEXT PRIMARY KEY, chat_id TEXT, role TEXT, parent_id TEXT, content JSON, model_id TEXT,
           files JSON, done BOOLEAN, error JSON, usage JSON, created_at BIGINT);
         CREATE TABLE folder (id TEXT, parent_id TEXT, user_id TEXT, name TEXT, is_expanded BOOLEAN, created_at BIGINT, updated_at BIGINT);
         CREATE TABLE file (id TEXT PRIMARY KEY, filename TEXT, meta JSON, path TEXT);",
    )
    .unwrap();
    let chat = json!({"history": {"currentId": "k2", "messages": {
        "k1": {"id": "k1", "parentId": null, "role": "user", "content": "Where did we leave the canoe?", "timestamp": 1700000100},
        "k2": {"id": "k2", "parentId": "k1", "role": "assistant", "content": "At the old mill by the river.", "model": "qwen3.5:9b", "done": true, "timestamp": 1700000101}
    }}});
    c.execute("INSERT INTO chat VALUES ('K', 'u', 'Canoe trip', 1700000100, 1700000101, 0, ?1, 0, NULL)", [chat.to_string()]).unwrap();
    db
}

#[tokio::test]
async fn a_workspace_models_built_ins_run_where_the_new_chat_places_them() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-builtins-{}", std::process::id()));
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
    let open = |name: &str, webui: Arc<dyn OpenWebUi>| {
        let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
        ChatService::open(&dir.join(name), Config { open_webui: Some(webui), ..Config::default() }, Arc::new(runner)).unwrap()
    };
    let bridged = Arc::new(Mutex::new(Vec::new()));
    let svc = open("chat", Arc::new(Bridged(bridged.clone())));

    // Arc's own model: Open WebUI is not asked, the tools are Arc's.
    let c = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": "a1", "text": "Ciao", "model": "qwen3.5:9b"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(bridged.lock().unwrap().is_empty(), "no bridge call for Arc's model");
    let arc_tools = tool_names(&calls[0]);
    assert!(arc_tools.contains(&"ask_person".to_string()) && !arc_tools.contains(&"write_note".to_string()), "{arc_tools:?}");

    // The Workspace model: Arc's tools, its ask_user in place of ask_person, then b17's built-ins as
    // case 12 sent them; a note written runs in Open WebUI, and the model reads what it answered.
    let chat = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &chat, json!({"client_message_id": "w1", "text": "<<call write_note {\"title\":\"Groceries\",\"content\":\"Bread\"}>>", "model": "reviewer"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let tools = tool_names(&calls[0]);
    assert!(!tools.contains(&"ask_person".to_string()), "{tools:?}");
    let engine12: Value = serde_json::from_str(std::fs::read_to_string(format!("{B17}engine-12.jsonl")).unwrap().lines().next().unwrap()).unwrap();
    let b17: Vec<&Value> = engine12["body"]["tools"].as_array().unwrap().iter()
        .filter(|t| !["get_current_timestamp", "calculate_timestamp", "view_skill"].contains(&t["function"]["name"].as_str().unwrap()))
        .filter(|t| !t["function"]["name"].as_str().unwrap().contains("knowledge"))
        .collect();
    let offered: Vec<&Value> = calls[0]["tools"].as_array().unwrap().iter().filter(|t| b17.iter().any(|b| b["function"]["name"] == t["function"]["name"])).collect();
    assert_eq!(offered, b17, "b17's built-ins for this model, specs and order as case 12");
    assert!(!tools.iter().any(|t| t.contains("knowledge")), "the knowledge comes with «#»: {tools:?}");
    let kept = bridged.lock().unwrap().clone();
    assert_eq!(kept.iter().map(|c| c.op.as_str()).collect::<Vec<_>>(), ["builtin_tools", "call_tool"]);
    let write = &kept[1];
    assert_eq!((write.model.as_str(), write.fields["workspace_model"].as_str()), ("qwen3.5:9b", Some("reviewer")), "the route with the base, the row the model's");
    assert_eq!(write.conversation, chat);
    assert_eq!(write.fields["name"], "write_note");
    assert_eq!(write.fields["arguments"], json!({"title": "Groceries", "content": "Bread"}));
    assert_eq!(tool_result(&calls), "{\"status\": \"success\", \"id\": \"n-1\", \"title\": \"Groceries\"}");

    // search_chats and view_chat over the host's conversations: an imported chat is found, the
    // current one is not; the visible branch comes back oldest first.
    let report = earendel_chat::import::open_webui(&svc, &source(&dir), None, &dir.join("import-copy"), false).unwrap();
    assert!(serde_json::to_string(&report).unwrap().contains('1'), "{report:?}");
    let (answer, calls) = send(&svc, &seen, &chat, json!({"client_message_id": "s1", "text": "<<call search_chats {\"query\":\"canoe\"}>>", "model": "reviewer"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let found: Value = serde_json::from_str(&tool_result(&calls)).unwrap();
    let hits = found.as_array().unwrap();
    assert_eq!(hits.len(), 1, "{found}");
    assert_eq!(hits[0]["title"], "Canoe trip");
    assert!(hits[0]["snippet"].as_str().unwrap().contains("the canoe"), "{found}");
    assert!(tool_result(&calls).starts_with("[{\"id\": "), "Python's json.dumps: {}", tool_result(&calls));
    let imported = hits[0]["id"].as_str().unwrap().to_string();
    // The current chat saying «mill» more often than the search's pool holds does not hide the other.
    for n in 0..4 {
        send(&svc, &seen, &chat, json!({"client_message_id": format!("c{n}"), "text": "mill mill mill", "model": "reviewer"})).await;
    }
    let (_, calls) = send(&svc, &seen, &chat, json!({"client_message_id": "s2", "text": "<<call search_chats {\"query\":\"mill\",\"count\":1}>>", "model": "reviewer"})).await;
    let found: Value = serde_json::from_str(&tool_result(&calls)).unwrap();
    assert_eq!(found.as_array().map(|h| h.iter().map(|h| h["id"].clone()).collect::<Vec<_>>()), Some(vec![json!(imported)]), "{found}");
    assert_ne!(imported, chat);
    let text = format!("<<call view_chat {{\"chat_id\":\"{imported}\"}}>>");
    let (_, calls) = send(&svc, &seen, &chat, json!({"client_message_id": "v1", "text": text, "model": "reviewer"})).await;
    let viewed: Value = serde_json::from_str(&tool_result(&calls)).unwrap();
    assert_eq!(viewed["title"], "Canoe trip");
    assert_eq!(viewed["messages"], json!([{"role": "user", "content": "Where did we leave the canoe?"}, {"role": "assistant", "content": "At the old mill by the river."}]));
    let (_, calls) = send(&svc, &seen, &chat, json!({"client_message_id": "v2", "text": "<<call view_chat {\"chat_id\":\"nope\"}>>", "model": "reviewer"})).await;
    assert_eq!(tool_result(&calls), "{\"error\": \"Chat not found or access denied\"}");

    // ask_user: the question card; the option chosen comes back as b17's dialog gives it.
    let ask = r#"<<call ask_user {"questions":[{"id":"fmt","header":"Format","question":"Which format?","options":[{"label":"CSV","description":"Plain text"},{"label":"Excel","description":"A workbook"}]}]}>>"#;
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{chat}/messages"), json!({"client_message_id": "q1", "text": ask, "model": "reviewer"})).await;
    assert_eq!(status, 202, "{sent}");
    let answer_id = sent["assistant"]["id"].as_str().unwrap().to_string();
    let mut card = Value::Null;
    for _ in 0..400 {
        let (_, snap) = call(&svc, "GET", &format!("/conversations/{chat}"), Value::Null).await;
        if let Some(a) = snap["approvals"].as_array().unwrap().iter().find(|a| a["kind"] == "question" && a["status"] == "pending") {
            card = a.clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(card["options"], json!(["CSV", "Excel"]), "{card}");
    assert!(card["question"].as_str().unwrap().contains("Which format?") && card["question"].as_str().unwrap().contains("Excel: A workbook"), "{card}");
    let before = seen.lock().unwrap().len();
    let (status, _) = call(&svc, "POST", &format!("/approvals/{}", card["id"].as_str().unwrap()), json!({"answer_id": "k1", "choice": 1})).await;
    assert_eq!(status, 200);
    let answer = ended(&svc, &chat, &answer_id).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let calls = seen.lock().unwrap()[before..].to_vec();
    assert_eq!(tool_result(&calls), r#"{"status": "answered", "answers": {"fmt": {"type": "option", "option_index": 1, "label": "Excel", "description": "A workbook"}}}"#);

    // Knowledge attached to the model (case 25): b17's block ends the system message, its knowledge
    // tools are offered as b17 offered them and run in Open WebUI, the model reading its answer
    // (case 27). Calling tools the legacy way: no built-ins and no block, as b17.
    let knowing = Arc::new(Mutex::new(Vec::new()));
    let svc = open("chat-knowledge", Arc::new(Knowing(knowing.clone())));
    let c = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": "k1", "text": "<<call list_knowledge {}>>", "model": "keeper"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let engine25: Value = serde_json::from_str(std::fs::read_to_string(format!("{B17}engine-25.jsonl")).unwrap().lines().next().unwrap()).unwrap();
    let b17_system = engine25["body"]["messages"][0]["content"].as_str().unwrap();
    let block = &b17_system[b17_system.find("\n<attached_knowledge>").unwrap()..];
    let system = calls[0]["messages"][0]["content"].as_str().unwrap();
    assert!(system.ends_with(block), "b17's block, last: {system}");
    let knowledge = ["list_knowledge", "search_knowledge_files", "grep_knowledge_files", "query_knowledge_files", "view_file", "view_knowledge_file"];
    let sent: Vec<&Value> = engine25["body"]["tools"].as_array().unwrap().iter().filter(|t| knowledge.contains(&t["function"]["name"].as_str().unwrap())).collect();
    let offered: Vec<&Value> = calls[0]["tools"].as_array().unwrap().iter().filter(|t| knowledge.contains(&t["function"]["name"].as_str().unwrap())).collect();
    assert_eq!(offered, sent);
    let kept = knowing.lock().unwrap().clone();
    assert_eq!(kept.iter().map(|c| (c.op.as_str(), c.fields.get("name").cloned())).collect::<Vec<_>>(), [("builtin_tools", None), ("call_tool", Some(json!("list_knowledge")))]);
    assert_eq!(kept[1].fields["workspace_model"], "keeper");
    let engine27: Value = serde_json::from_str(std::fs::read_to_string(format!("{B17}engine-27.jsonl")).unwrap().lines().nth(1).unwrap()).unwrap();
    assert_eq!(tool_result(&calls), engine27["body"]["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap(), "case 27's tool message");
    knowing.lock().unwrap().clear();
    let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": "k2", "text": "Ciao", "model": "legacy"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(knowing.lock().unwrap().is_empty(), "no built-ins asked for");
    assert!(!calls[0]["messages"][0]["content"].as_str().unwrap().contains("<attached_knowledge>"));
    assert_eq!(tool_names(&calls[0]), arc_tools, "the base's tools");

    // Without the bridge the knowledge tools are not there, so neither is the block (b17 never sends
    // one without the other); the notice says why.
    let svc = open("chat-knowledge-unbridged", Arc::new(KnowingUnbridged));
    let c = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": "k3", "text": "Ciao", "model": "keeper"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(!calls[0]["messages"][0]["content"].as_str().unwrap().contains("<attached_knowledge>"), "no block without the tools");
    assert_eq!(tool_names(&calls[0]), arc_tools, "the base's tools");
    assert_eq!(answer["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "notice").count(), 1, "{answer}");

    // Open WebUI without its bridge: the turn runs with Arc's tools and says it is without Open
    // WebUI's, once.
    let svc = open("chat-unbridged", Arc::new(Unbridged));
    let c = new_chat(&svc).await;
    let (answer, calls) = send(&svc, &seen, &c, json!({"client_message_id": "u1", "text": "Ciao", "model": "reviewer"})).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert_eq!(tool_names(&calls[0]), arc_tools, "the base's tools");
    let notices: Vec<&Value> = answer["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "notice").collect();
    assert_eq!(notices.len(), 1, "{answer}");
    let missing = earendel_i18n::tr("Manca il ponte tra la nuova chat e Open WebUI.");
    assert!(notices[0]["text"].as_str().unwrap().ends_with(&format!(": {missing}")), "the reason in the person's words: {answer}");
    let _ = std::fs::remove_dir_all(&dir);
}
