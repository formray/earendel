//! «#» knowledge, folders and web pages in a turn (contract 1.48.0, 1.50.0, `chat_v1::knowledge` and `chat_v1::context`): a knowledge
//! base is searched in Open WebUI through the bridge's `retrieve` with the person's message as the
//! turn sends it (tail included); a knowledge file is chosen for like an attached file, whole when it
//! fits (its text from Open WebUI's record, no search) or searched the same way. Each goes in the
//! sources template as b17 wrote it, compared with b17's own prompts (oracle-b17 cases 20, 22, 23),
//! and the answer's `[n]` names it as a `knowledge` source. A cloud model gets none and Open WebUI is
//! not asked; without the bridge the turn runs without the knowledge base and its step says so.

use earendel_chat::service::{BridgeCall, BridgeError, OpenWebUi};
use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const B17: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../docs/0.5.0/evidence/composer-2026-12-04/oracle-b17/");
const CLOUD: &str = "cloud/anthropic/claude-sonnet-5-5";
const PASS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
/// «Warehouses», the knowledge base of case 20; `sites.txt` (case 22) and `big.txt` (case 23), files
/// of «Logistics manual».
const WAREHOUSES: &str = "62c1e385-33c8-41ef-ae8c-c4b5c4504adb";
const SITES: &str = "1e292b24-ce7d-49ac-b467-23a677d51421";
const BIG: &str = "61439472-e9d9-467f-a325-7fe8bf934a10";
/// The web page of case 30 and Open WebUI's folder «Sites» of case 31, holding `folder-sites.txt`.
const PAGE: &str = "https://example.com/";
const SITES_FOLDER: &str = "6754935a-1eae-44f1-b5eb-22b075adf944";
const FOLDER_FILE: &str = "1984d55a-0470-4ca4-bc98-567f4487645c";
/// The note b17's filter adds for a «#» knowledge file, as for an attached one (cases 22, 23; not 20).
const ATTACHED: &str = "<earendel>A document is attached to this message: its text is in front of you or searchable with search_document. Answer from it; never ask the person to attach it or paste it again.</earendel>";
/// The note b17 adds when only part of a document is in front of the model (case 23).
const PART: &str = "<earendel>Hai davanti solo una parte di un documento allegato. Inizia la risposta esattamente con questa frase: «Ho letto solo le parti pertinenti del documento.»</earendel>";

fn recorded(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{B17}{name}")).unwrap()).unwrap()
}

/// b17's `<context>…</context>` in the system message it sent the engine for case `n`.
fn b17_context(n: u32) -> String {
    let line = std::fs::read_to_string(format!("{B17}engine-{n}.jsonl")).unwrap();
    let first: Value = serde_json::from_str(line.lines().next().unwrap()).unwrap();
    let system = first["body"]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "system").unwrap()["content"].as_str().unwrap().to_string();
    let start = system.find("<context>").unwrap();
    let end = system.rfind("</context>").unwrap() + "</context>".len();
    system[start..end].to_string()
}

/// Lists `qwen3.5:9b` and [`CLOUD`]; every chat request is kept and answered «Ok.».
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
            kept.lock().unwrap().push(request);
            let lines = format!(
                "{}\n{}\n",
                json!({"message": {"role": "assistant", "content": "Ok."}, "done": false}),
                json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
            );
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", lines.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(lines.as_bytes());
        }
    });
    (port, seen)
}

/// Open WebUI as the rig recorded it: the two knowledge files' records (`file-22.json`,
/// `file-23.json`) and the bridge's `retrieve` answers (`bridge-retrieve-20.json` for «Warehouses»,
/// `bridge-retrieve-23.json` for `big.txt`). `bridged: false`: the bridge is missing. Every read and
/// bridge call is kept.
#[derive(Clone, Default)]
struct Shelf {
    bridged: bool,
    reads: Arc<Mutex<Vec<String>>>,
    calls: Arc<Mutex<Vec<BridgeCall>>>,
    posts: Arc<Mutex<Vec<(String, Value)>>>,
}

impl OpenWebUi for Shelf {
    fn get(&self, path: &str) -> Result<Value, String> {
        self.reads.lock().unwrap().push(path.to_string());
        match path {
            "/api/v1/skills/" => Ok(json!([])),
            p if p == format!("/api/v1/files/{SITES}") => Ok(recorded("file-22.json")),
            p if p == format!("/api/v1/files/{BIG}") => Ok(recorded("file-23.json")),
            _ => Err("HTTP Error 404: Not Found".into()),
        }
    }
    fn model_row(&self, _id: &str) -> Result<Option<Value>, String> {
        Ok(None)
    }
    /// Case 30's fetch at attach (`process-url-30.json`); a second one answers another text.
    fn post(&self, path: &str, body: &Value) -> Result<Value, String> {
        let mut posts = self.posts.lock().unwrap();
        posts.push((path.to_string(), body.clone()));
        match path {
            "/api/v1/retrieval/process/url?process=false" if posts.len() == 1 => Ok(recorded("process-url-30.json")),
            "/api/v1/retrieval/process/url?process=false" => Ok(json!({"status": true, "type": "web", "name": PAGE, "url": PAGE, "content": "The page changed."})),
            _ => Err("HTTP Error 404: Not Found".into()),
        }
    }
    fn bridge(&self, call: &BridgeCall) -> Result<Value, BridgeError> {
        self.calls.lock().unwrap().push(call.clone());
        if !self.bridged {
            return Err(BridgeError::Missing("Action not found: earendel_bridge".into()));
        }
        let items = call.fields["items"].to_string();
        match call.op.as_str() {
            "retrieve" if items.contains(WAREHOUSES) => Ok(recorded("bridge-retrieve-20.json")),
            "retrieve" if items.contains(BIG) => Ok(recorded("bridge-retrieve-23.json")),
            "retrieve" if items.contains(SITES_FOLDER) => Ok(recorded("bridge-retrieve-31.json")),
            other => Err(BridgeError::Failed(format!("unexpected {other}: {items}"))),
        }
    }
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

/// A new chat's question naming `knowledge` with «#»: its answer and the system message the engine got.
async fn ask(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, model: &str, text: &str, knowledge: Value) -> (Value, String) {
    let (_, conv) = call(svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let before = seen.lock().unwrap().len();
    let body = json!({"client_message_id": "q1", "text": text, "model": model, "references": [knowledge]});
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), body).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let requests = seen.lock().unwrap()[before..].to_vec();
    let system = requests.first().map(|r| r["messages"][0]["content"].as_str().unwrap_or_default().to_string()).unwrap_or_default();
    (answer, system)
}

async fn upload(svc: &ChatService, conv: &str, name: &str, bytes: &[u8]) -> String {
    let headers = vec![
        ("Authorization".into(), format!("Bearer {}", svc.token())),
        ("X-Name".into(), name.into()),
        ("Content-Type".into(), "text/plain".into()),
        ("X-Conversation-Id".into(), conv.into()),
    ];
    let reply = svc.handle(Request { method: "POST".into(), target: format!("{}/attachments", api::BASE), headers, body: bytes.to_vec() }).await;
    let Body::Bytes(b) = reply.body else { panic!("an upload answers with its attachment") };
    let file: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(reply.status, 201, "{file}");
    file["id"].as_str().unwrap().to_string()
}

fn sources(answer: &Value) -> Value {
    let parts = answer["parts"].as_array().unwrap();
    parts.iter().find(|p| p["type"] == "sources").map(|p| p["sources"].clone()).unwrap_or(Value::Null)
}

/// An Open WebUI database to import with one chat, «Example page»: case 30's question carrying the
/// page item b17's composer attached, with its kept text (`request-30.json`), and its answer.
fn page_source_db(dir: &std::path::Path) -> std::path::PathBuf {
    let db = dir.join("source-page-webui.db");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE chat (id TEXT PRIMARY KEY, user_id TEXT, title TEXT, created_at BIGINT, updated_at BIGINT, archived BOOLEAN,
           chat JSON, pinned BOOLEAN, folder_id TEXT);
         CREATE TABLE folder (id TEXT, parent_id TEXT, user_id TEXT, name TEXT, is_expanded BOOLEAN, created_at BIGINT, updated_at BIGINT);
         CREATE TABLE file (id TEXT PRIMARY KEY, filename TEXT, meta JSON, path TEXT);",
    )
    .unwrap();
    let item = recorded("request-30.json")["files"][0].clone();
    let chat = json!({"history": {"currentId": "a1", "messages": {
        "q1": {"id": "q1", "parentId": null, "childrenIds": ["a1"], "role": "user", "content": "What is the example domain for?", "files": [item], "timestamp": 1700000500},
        "a1": {"id": "a1", "parentId": "q1", "childrenIds": [], "role": "assistant", "content": "Ok.", "model": "qwen3.5:9b", "done": true, "timestamp": 1700000501}}}});
    c.execute("INSERT INTO chat VALUES ('P', 'u1', 'Example page', 1700000500, 1700000501, 0, ?1, 0, NULL)", [chat.to_string()]).unwrap();
    db
}

/// An Open WebUI database to import with one folder, «Sites» (case 31's id), and nothing else.
fn folder_source(dir: &std::path::Path) -> std::path::PathBuf {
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
    c.execute("INSERT INTO folder VALUES (?1, NULL, 'u', 'Sites', 0, 1700000100, 1700000100)", [SITES_FOLDER]).unwrap();
    db
}

/// What the bridge's `retrieve` answered for an item, as b17's `sources[].document`.
fn documents(name: &str) -> Value {
    recorded(name)["sources"][0]["document"].clone()
}

#[tokio::test]
async fn knowledge_named_with_hash_goes_in_the_turn_as_b17_gave_it() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-knowledge-{}", std::process::id()));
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
    let open = |name: &str, shelf: &Shelf| {
        let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
        ChatService::open(&dir.join(name), Config { open_webui: Some(Arc::new(shelf.clone())), ..Config::default() }, Arc::new(runner)).unwrap()
    };
    let shelf = Shelf { bridged: true, ..Shelf::default() };
    let svc = open("chat", &shelf);

    // Case 20: a knowledge base, searched in Open WebUI with the question as the turn sends it.
    let warehouses = json!({"kind": "collection", "id": WAREHOUSES, "name": "Warehouses"});
    let (answer, system) = ask(&svc, &seen, "qwen3.5:9b", "What does the file say about BETA?", warehouses).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(system.contains(&b17_context(20)), "b17's context of case 20 in:\n{system}");
    assert!(!system.contains(ATTACHED), "no attached-document note for a knowledge base, as b17: {system}");
    let calls = shelf.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "one search: {calls:?}");
    assert_eq!((calls[0].op.as_str(), calls[0].model.as_str()), ("retrieve", "qwen3.5:9b"));
    assert_eq!(calls[0].fields["items"], json!([{"type": "collection", "id": WAREHOUSES, "name": "Warehouses"}]));
    let asked = calls[0].fields["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((asked["role"].as_str(), asked["content"].as_str()), (Some("user"), Some("What does the file say about BETA?\n\n[Earendel: answer in English.]")), "the question with its tail, as b17 searched it");
    assert_eq!(
        sources(&answer),
        json!([{"index": 1, "kind": "knowledge", "knowledge_kind": "collection", "knowledge_id": WAREHOUSES, "title": "Warehouses", "passages": documents("bridge-retrieve-20.json")}])
    );

    // Case 22: a knowledge file that fits goes whole, its text Open WebUI's record, with no search.
    shelf.calls.lock().unwrap().clear();
    let sites = json!({"kind": "file", "id": SITES, "name": "sites.txt"});
    let (answer, system) = ask(&svc, &seen, "qwen3.5:9b", "Which city is the GAMMA site in?", sites).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(system.contains(&b17_context(22)), "b17's context of case 22 in:\n{system}");
    assert!(system.contains(ATTACHED) && !system.contains(PART), "{system}");
    assert!(shelf.calls.lock().unwrap().is_empty(), "no search for a file given whole");
    let content = recorded("file-22.json")["data"]["content"].clone();
    assert_eq!(sources(&answer), json!([{"index": 1, "kind": "knowledge", "knowledge_kind": "file", "knowledge_id": SITES, "title": "sites.txt", "passages": [content]}]));

    // Case 23: a knowledge file past its share is searched like a knowledge base, the question with
    // its tail as b17 embedded it.
    let big = json!({"kind": "file", "id": BIG, "name": "big.txt"});
    let (answer, system) = ask(&svc, &seen, "qwen3.5:9b", "Which forklifts does Section 41 mention?", big).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(system.contains(&b17_context(23)), "b17's context of case 23 in:\n{system}");
    assert!(system.contains(ATTACHED) && system.contains(PART), "{system}");
    let calls = shelf.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "one search: {calls:?}");
    assert_eq!(calls[0].fields["items"], json!([{"type": "file", "id": BIG, "name": "big.txt"}]));
    let embedded: Value = serde_json::from_str(std::fs::read_to_string(format!("{B17}embed-23.jsonl")).unwrap().lines().next().unwrap()).unwrap();
    let asked = calls[0].fields["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(asked["content"], embedded["texts"][0], "the text b17 embedded");
    assert_eq!(sources(&answer)[0]["passages"], documents("bridge-retrieve-23.json"));
    assert_eq!(sources(&answer)[0]["knowledge_kind"], "file");

    // An attached file and a «#» knowledge file in one question: the file first, then the knowledge,
    // each its own number and its own text (not compared with b17: no case mixes them).
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let notes = upload(&svc, &conv, "notes.txt", b"The DELTA site is in Pisa.").await;
    let before = seen.lock().unwrap().len();
    let body = json!({"client_message_id": "m1", "text": "Where are DELTA and GAMMA?", "model": "qwen3.5:9b", "attachments": [notes], "references": [{"kind": "file", "id": SITES, "name": "sites.txt"}]});
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), body).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let system = seen.lock().unwrap()[before]["messages"][0]["content"].as_str().unwrap().to_string();
    let content = recorded("file-22.json")["data"]["content"].as_str().unwrap().to_string();
    assert!(system.contains(&format!("<source id=\"1\" name=\"notes.txt\" resource-type=\"file\" resource-id=\"{notes}\">The DELTA site is in Pisa.</source>")), "{system}");
    assert!(system.contains(&format!("<source id=\"2\" name=\"sites.txt\" resource-type=\"file\" resource-id=\"{SITES}\">{content}</source>")), "{system}");
    let named = sources(&answer);
    assert_eq!((named[0]["kind"].as_str(), named[1]["kind"].as_str(), named[1]["knowledge_id"].as_str()), (Some("file"), Some("knowledge"), Some(SITES)), "{named}");

    // Case 30: a web page named with «#». b17's composer asked Open WebUI for it once, at attach
    // (`process/url`, `process=false`), and the chat kept its text (`request-30.json`); every turn
    // gives that text whole as b17's page item, with the attached-document note, and fetches nothing.
    shelf.calls.lock().unwrap().clear();
    let kept = recorded("request-30.json")["files"][0]["file"]["data"]["content"].as_str().unwrap().to_string();
    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (status, page) = call(&svc, "POST", "/attachments/url", json!({"url": PAGE, "conversation_id": conv, "client_request_id": "page-30"})).await;
    assert_eq!(status, 201, "{page}");
    assert_eq!((page["url"].as_str(), page["size"].as_u64()), (Some(PAGE), Some(kept.len() as u64)), "the text b17 kept: {page}");
    assert_eq!(*shelf.posts.lock().unwrap(), vec![("/api/v1/retrieval/process/url?process=false".to_string(), json!({"url": PAGE, "collection_name": null}))]);
    let page_id = page["id"].as_str().unwrap().to_string();
    let page_source = json!([{"index": 1, "kind": "web", "attachment_id": page_id, "url": PAGE, "title": PAGE, "passages": [kept]}]);
    for (i, question) in ["What is the example domain for?", "Can I rely on it for testing?"].into_iter().enumerate() {
        let before = seen.lock().unwrap().len();
        let attachments = if i == 0 { json!([page_id]) } else { json!([]) };
        let body = json!({"client_message_id": format!("p{i}"), "text": question, "model": "qwen3.5:9b", "attachments": attachments});
        let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), body).await;
        assert_eq!(status, 202, "{sent}");
        let answer = ended(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
        assert_eq!(answer["status"], "complete", "{answer}");
        let system = seen.lock().unwrap()[before]["messages"][0]["content"].as_str().unwrap().to_string();
        assert!(system.contains(&b17_context(30)), "b17's context of case 30 at turn {i}:\n{system}");
        assert!(system.contains(ATTACHED), "{system}");
        assert_eq!(sources(&answer), page_source, "turn {i}");
    }
    assert_eq!(shelf.posts.lock().unwrap().len(), 1, "the page was fetched once, at attach");
    assert!(shelf.calls.lock().unwrap().is_empty(), "no turn asked Open WebUI for the page: {:?}", shelf.calls.lock().unwrap());
    // The same page in a chat imported from b17 (its question carries `request-30.json`'s item): the
    // kept text, the same context.
    let report = earendel_chat::import::open_webui(&svc, &page_source_db(&dir), None, &dir.join("import-page-copy"), false).unwrap();
    assert_eq!(report.chats_imported, 1, "{report:?}");
    let (_, list) = call(&svc, "GET", "/conversations", Value::Null).await;
    let imported = list["conversations"].as_array().unwrap().iter().find(|c| c["title"] == "Example page").expect("the imported chat")["id"].as_str().unwrap().to_string();
    let before = seen.lock().unwrap().len();
    let body = json!({"client_message_id": "i1", "text": "Can I rely on it for testing?", "model": "qwen3.5:9b"});
    let (status, sent) = call(&svc, "POST", &format!("/conversations/{imported}/messages"), body).await;
    assert_eq!(status, 202, "{sent}");
    let answer = ended(&svc, &imported, sent["assistant"]["id"].as_str().unwrap()).await;
    let system = seen.lock().unwrap()[before]["messages"][0]["content"].as_str().unwrap().to_string();
    assert!(system.contains(&b17_context(30)), "b17's context of case 30 in the imported chat:\n{system}");
    assert_eq!(sources(&answer)[0]["kind"], "web", "{answer}");
    // An address named as a reference keeps no text: nothing to read, and Open WebUI is not asked.
    let (_, system) = ask(&svc, &seen, "qwen3.5:9b", "What is the example domain for?", json!({"kind": "url", "id": PAGE, "name": PAGE})).await;
    assert!(!system.contains("<source"), "{system}");
    assert!(shelf.calls.lock().unwrap().is_empty() && shelf.posts.lock().unwrap().len() == 1);

    // Case 31: Open WebUI's folder «Sites» named with «#» by its id, as an imported question keeps
    // it: Open WebUI expands it into its file, searched; the file is the source, with no note.
    shelf.calls.lock().unwrap().clear();
    let folder = json!({"kind": "folder", "id": SITES_FOLDER, "name": "Sites"});
    let (answer, system) = ask(&svc, &seen, "qwen3.5:9b", "Which city is the OMEGA site in?", folder).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(system.contains(&b17_context(31)), "b17's context of case 31 in:\n{system}");
    assert!(!system.contains(ATTACHED), "{system}");
    let calls = shelf.calls.lock().unwrap().clone();
    assert_eq!(calls[0].fields["items"], json!([{"type": "folder", "id": SITES_FOLDER, "name": "Sites"}]));
    let asked = calls[0].fields["messages"].as_array().unwrap().last().unwrap().clone();
    let embedded: Value = serde_json::from_str(std::fs::read_to_string(format!("{B17}embed-31.jsonl")).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!(asked["content"], embedded["texts"][0], "the text b17 embedded");
    assert_eq!(
        sources(&answer),
        json!([{"index": 1, "kind": "knowledge", "knowledge_kind": "file", "knowledge_id": FOLDER_FILE, "title": "folder-sites.txt", "passages": documents("bridge-retrieve-31.json")}])
    );

    // The same folder as the new chat lists it, by its own id after the import: Open WebUI is asked
    // for the folder the import came from.
    let report = earendel_chat::import::open_webui(&svc, &folder_source(&dir), None, &dir.join("import-copy"), false).unwrap();
    assert_eq!(report.folders_imported, 1, "{report:?}");
    let (_, folders) = call(&svc, "GET", "/folders", Value::Null).await;
    let local = folders["folders"].as_array().unwrap().iter().find(|f| f["name"] == "Sites").expect("the imported folder")["id"].as_str().unwrap().to_string();
    assert_ne!(local, SITES_FOLDER);
    shelf.calls.lock().unwrap().clear();
    let (_, system) = ask(&svc, &seen, "qwen3.5:9b", "Which city is the OMEGA site in?", json!({"kind": "folder", "id": local, "name": "Sites"})).await;
    assert_eq!(shelf.calls.lock().unwrap()[0].fields["items"], json!([{"type": "folder", "id": SITES_FOLDER, "name": "Sites"}]));
    assert!(system.contains(&b17_context(31)), "{system}");

    // A cloud model gets no knowledge, and Open WebUI is not asked for it.
    shelf.calls.lock().unwrap().clear();
    shelf.reads.lock().unwrap().clear();
    let warehouses = json!({"kind": "collection", "id": WAREHOUSES, "name": "Warehouses"});
    let (answer, system) = ask(&svc, &seen, CLOUD, "What does the file say about BETA?", warehouses).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(!system.contains("<source"), "{system}");
    assert!(shelf.calls.lock().unwrap().is_empty(), "no bridge call for a cloud model");
    assert!(!shelf.reads.lock().unwrap().iter().any(|p| p.starts_with("/api/v1/files/")), "{:?}", shelf.reads.lock().unwrap());
    let sites = json!({"kind": "file", "id": SITES, "name": "sites.txt"});
    let (_, system) = ask(&svc, &seen, CLOUD, "Which city is the GAMMA site in?", sites).await;
    assert!(!system.contains("<source"), "{system}");
    for item in [json!({"kind": "url", "id": PAGE, "name": PAGE}), json!({"kind": "folder", "id": SITES_FOLDER, "name": "Sites"})] {
        let (_, system) = ask(&svc, &seen, CLOUD, "What is in it?", item).await;
        assert!(!system.contains("<source"), "{system}");
    }
    assert!(shelf.calls.lock().unwrap().is_empty(), "no bridge call for a cloud model");
    assert!(!shelf.reads.lock().unwrap().iter().any(|p| p.starts_with("/api/v1/files/")), "{:?}", shelf.reads.lock().unwrap());

    // Without the bridge: the knowledge base is not read, the turn answers, and its step says why.
    let unbridged = Shelf::default();
    let svc = open("chat-unbridged", &unbridged);
    let warehouses = json!({"kind": "collection", "id": WAREHOUSES, "name": "Warehouses"});
    let (answer, system) = ask(&svc, &seen, "qwen3.5:9b", "What does the file say about BETA?", warehouses).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(!system.contains("<source"), "{system}");
    let steps: Vec<&Value> = answer["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "tool_call" && p["name"] == "search_knowledge").collect();
    assert_eq!(steps.len(), 1, "{answer}");
    assert_eq!(steps[0]["status"], "error", "{answer}");
    assert!(steps[0]["output"].as_str().unwrap_or_default().contains("Warehouses"), "the step names what was not read: {answer}");

    // A knowledge file past its share whose search cannot run: its first pages, as an attached
    // file's, so the note that only part of it is in front of the model stays true.
    let big = json!({"kind": "file", "id": BIG, "name": "big.txt"});
    let (answer, system) = ask(&svc, &seen, "qwen3.5:9b", "Which forklifts does Section 41 mention?", big).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(system.contains(PART), "{system}");
    assert!(system.contains(&format!("<source id=\"1\" name=\"big.txt\" resource-type=\"file\" resource-id=\"{BIG}\">")), "a source behind the note: {system}");
    let text = recorded("file-23.json")["data"]["content"].as_str().unwrap().to_string();
    let passages = sources(&answer)[0]["passages"].clone();
    let first = passages[0].as_str().unwrap_or_default();
    assert!(!first.is_empty() && text.starts_with(first) && first.len() < text.len(), "the file's first pages: {passages}");
}
