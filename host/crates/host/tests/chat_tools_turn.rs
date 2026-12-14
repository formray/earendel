//! Arc's turn in the new chat offers the ported tools over the conversation's attachments and
//! gives their results back to the model (contract §7): a fake engine asks for `query_table` and
//! `search_document` the way a model does, and the test reads what the next request carried.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// An engine that answers each `/api/chat` with the next scripted message, and keeps the requests.
/// The engine's list when Arc's three levels read pictures (their projectors on disk).
fn seeing_levels() -> Value {
    json!({"models": [{"name": "qwen3.5:9b", "earendel_vision": true}, {"name": "qwen3.8:27b", "earendel_vision": true}, {"name": "qwen3.6:35b-coding", "earendel_vision": true}]})
}

fn fake_engine(replies: Vec<Value>) -> (u16, Arc<Mutex<Vec<Value>>>) {
    fake_engine_listing(replies, json!({}))
}

/// [`fake_engine`] whose `GET /api/tags` answers `tags`.
fn fake_engine_listing(replies: Vec<Value>, tags: Value) -> (u16, Arc<Mutex<Vec<Value>>>) {
    fake_engine_with(replies, Arc::new(Mutex::new(tags)))
}

/// [`fake_engine_listing`] whose list a test changes between turns (a projector that arrives).
fn fake_engine_with(replies: Vec<Value>, listed: Arc<Mutex<Value>>) -> (u16, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0;
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            if !first.starts_with("POST /api/chat") {
                let tags = listed.lock().unwrap().clone();
                let answer = if first.starts_with("GET /api/tags") {
                    tags.to_string()
                } else if first.starts_with("GET /earendel/downloads") && tags["fake_ollama"] == true {
                    // Ollama itself: not Earendel's engine, so no such page.
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 18\r\nConnection: close\r\n\r\n404 page not found");
                    continue;
                } else if first.starts_with("GET /earendel/downloads") && tags != json!({}) {
                    json!({"models": [{"name": "qwen3.5:9b", "title": "Gemma 4 E4B", "projector_bytes": 559_874_848}, {"name": "qwen3.8:27b", "title": "Inkling 2 Mini", "projector_bytes": 345_910_944}, {"name": "qwen3.6:35b-coding", "title": "Qwen4 35B-A3B", "projector_bytes": 614_194_208}]}).to_string()
                } else {
                    "{}".to_string()
                };
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes());
                continue;
            }
            let request: Value = serde_json::from_slice(&body).unwrap();
            let streamed = request["stream"] != false;
            kept.lock().unwrap().push(request);
            let message = replies.next().unwrap_or(json!({"role": "assistant", "content": "done"}));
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

async fn call(svc: &ChatService, method: &str, path: &str, body: Vec<u8>, mut headers: Vec<(String, String)>) -> (u16, Value) {
    headers.push(("Authorization".into(), format!("Bearer {}", svc.token())));
    let reply = svc.handle(Request { method: method.into(), target: format!("{}{path}", api::BASE), headers, body }).await;
    match reply.body {
        Body::Bytes(b) => (reply.status, serde_json::from_slice(&b).unwrap_or(Value::Null)),
        Body::Stream(_) => (reply.status, Value::Null),
    }
}

async fn settled(svc: &ChatService, conv: &str, id: &str) -> Value {
    for _ in 0..600 {
        let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), vec![], vec![]).await;
        let m = snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).cloned().unwrap();
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the turn did not end");
}

/// One table cache for every test of this binary: the variable is the process's, and the tests run
/// at once (a test that removed its own cache made another's table unprepared).
fn tables_cache() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-tools-tables-{}", std::process::id()));
        std::env::set_var("EARENDEL_TABLES_CACHE", dir);
    });
}

fn tool_call(name: &str, arguments: Value) -> Value {
    json!({"role": "assistant", "content": "", "tool_calls": [{"function": {"name": name, "arguments": arguments}}]})
}

fn offered(request: &Value) -> Vec<String> {
    request["tools"].as_array().unwrap().iter().map(|t| t["function"]["name"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn attached_tables_are_queried_and_searched_and_the_model_reads_the_results() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-tools-turn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    tables_cache();
    let (port, seen) = fake_engine(vec![
        tool_call("query_table", json!({"sql": "SELECT Cliente, sum(Importo) FROM t GROUP BY 1 ORDER BY 1"})),
        json!({"role": "assistant", "content": "Alfa 1200.55, Beta 79.50."}),
        tool_call("search_document", json!({"text": "Alfa"})),
        json!({"role": "assistant", "content": "Alfa appears twice."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (status, conv) = call(&svc, "POST", "/conversations", br#"{"model":"m"}"#.to_vec(), vec![]).await;
    assert_eq!(status, 201, "{conv}");
    let conv = conv["id"].as_str().unwrap().to_string();
    let csv = "Cliente;Importo\nAlfa;1.200,50\nBeta;79,50\nAlfa;0,05\n".as_bytes().to_vec();
    let headers = vec![("X-Name".to_string(), "fatture.csv".to_string()), ("Content-Type".to_string(), "text/csv".to_string()), ("X-Conversation-Id".to_string(), conv.clone())];
    let (status, file) = call(&svc, "POST", "/attachments", csv, headers).await;
    assert_eq!(status, 201, "{file}");

    let send = |cmid: &'static str, text: &'static str, attachments: Value| {
        let svc = svc.clone();
        let conv = conv.clone();
        async move {
            let body = json!({"client_message_id": cmid, "text": text, "attachments": attachments});
            let (status, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
            assert_eq!(status, 202, "{sent}");
            settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
        }
    };

    let answer = send("q1", "How much did each customer pay?", json!([file["id"]])).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let parts = answer["parts"].as_array().unwrap();
    let call_part = parts.iter().find(|p| p["type"] == "tool_call").expect("a tool_call part");
    assert_eq!((call_part["name"].as_str(), call_part["status"].as_str()), (Some("query_table"), Some("ok")), "{call_part}");
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    // The sessions server's two tools with Memoria on, as the Open WebUI chat's offers them (`ricorda`
    // 1.30.0, `cerca_sessioni` 1.53.0, «Sessioni passate» on by default); the time built-ins on every
    // turn, as today (1.37.0); web search, on by default as in 0.5 (2026-12-11).
    assert_eq!(offered(&requests[0]), ["start_project", "write_file", "ask_person", "get_current_timestamp", "calculate_timestamp", "search_document", "query_table", "cerca_sessioni", "ricorda", "search_web", "fetch_url"]);
    let tool = requests[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap().clone();
    let result: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
    assert_eq!(result["rows"], json!([["Alfa", "1200.55"], ["Beta", "79.50"]]), "the engine's exact sums reach the model: {result}");
    assert_eq!(result["file"], "fatture.csv");
    assert!(parts.iter().any(|p| p["type"] == "text" && p["text"].as_str().unwrap_or("").contains("1200.55")));

    // A later turn still reads the file attached earlier in the conversation.
    let answer = send("q2", "How many times does Alfa appear?", json!([])).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let requests = seen.lock().unwrap().clone();
    let tool = requests[3]["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "tool").unwrap().clone();
    let result: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
    assert_eq!(result["occurrences"], 2, "{result}");
    assert_eq!(result["files"][0]["name"], "fatture.csv");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn without_attachments_the_file_readers_are_not_offered() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-tools-none-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (port, seen) = fake_engine(vec![json!({"role": "assistant", "content": "Lisbon."})]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap();
    let body = json!({"client_message_id": "a", "text": "Capital of Portugal?"});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert_eq!(offered(&seen.lock().unwrap()[0]), ["start_project", "write_file", "ask_person", "get_current_timestamp", "calculate_timestamp", "cerca_sessioni", "ricorda", "search_web", "fetch_url"]);
    let _ = std::fs::remove_dir_all(&root);
}

async fn content(svc: &ChatService, id: &str) -> Vec<u8> {
    let reply = svc
        .handle(Request { method: "GET".into(), target: format!("{}/attachments/{id}/content", api::BASE), headers: vec![("Authorization".into(), format!("Bearer {}", svc.token()))], body: vec![] })
        .await;
    match reply.body {
        Body::Bytes(b) => b,
        Body::Stream(_) => panic!("bytes expected"),
    }
}

#[tokio::test]
async fn a_file_asked_for_is_written_to_the_answer_and_the_same_name_later_replaces_it() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-tools-write-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let invoice = "# Invoice\n\n| Item | Amount |\n|---|---:|\n| Consulting | 240 |\n";
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path": "invoice.docx", "content": invoice})),
        json!({"role": "assistant", "content": "Here it is."}),
        tool_call("write_file", json!({"path": "invoice.docx", "content": "# Invoice\n\n**Total due: EUR 292.80**\n"})),
        json!({"role": "assistant", "content": "Updated."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let ask = |cmid: &'static str, text: &'static str| {
        let (svc, conv) = (svc.clone(), conv.clone());
        async move {
            let body = json!({"client_message_id": cmid, "text": text});
            let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
            settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
        }
    };
    let file_of = |answer: &Value| answer["parts"].as_array().unwrap().iter().find(|p| p["type"] == "file").map(|p| p["attachment_id"].as_str().unwrap().to_string());

    let first = ask("w1", "Make me the invoice as a Word file.").await;
    assert_eq!(first["status"], "complete", "{first}");
    let id = file_of(&first).expect("the answer carries the file");
    let docx = content(&svc, &id).await;
    let text = format!("{:?}", earendel_documents::extract_in_thread(earendel_documents::Kind::of("a.docx").unwrap(), &docx, &earendel_documents::LIMITS));
    assert!(text.contains("Consulting") && text.contains("240"), "a real Word file: {text}");
    let tool = seen.lock().unwrap()[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap().clone();
    let receipt: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
    assert_eq!(receipt["file"]["id"], id.as_str());
    assert_eq!(receipt["link"], format!("/earendel/chat/v1/attachments/{id}/content"));

    let second = ask("w2", "Make the total bold.").await;
    assert_eq!(file_of(&second).as_deref(), Some(id.as_str()), "one file, the latest");
    let text = format!("{:?}", earendel_documents::extract_in_thread(earendel_documents::Kind::of("a.docx").unwrap(), &content(&svc, &id).await, &earendel_documents::LIMITS));
    assert!(text.contains("292.80"), "{text}");
    let tool = seen.lock().unwrap()[3]["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "tool").unwrap().clone();
    assert!(tool["content"].as_str().unwrap().contains("\"replaced\":true"), "{tool}");
    let _ = std::fs::remove_dir_all(&root);
}

async fn upload(svc: &ChatService, conv: &str, name: &str, media: &str, bytes: Vec<u8>) -> String {
    let headers = vec![("X-Name".to_string(), name.to_string()), ("Content-Type".to_string(), media.to_string()), ("X-Conversation-Id".to_string(), conv.to_string())];
    let (status, file) = call(svc, "POST", "/attachments", bytes, headers).await;
    assert_eq!(status, 201, "{file}");
    file["id"].as_str().unwrap().to_string()
}

/// What context_budget.py did for Open WebUI, now in the turn: the head, a small document whole and a
/// large table as its card with its rows left out, each a `<source>` of the system message's template
/// (1.42.0, 1.43.0, as b17's chat sent them), the notes, and the person's turn: the list of its files,
/// its words, its language and the table reminder.
#[tokio::test]
async fn the_model_reads_the_head_the_document_the_table_card_and_the_reminders() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-context-turn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    tables_cache();
    let (port, seen) = fake_engine(vec![json!({"role": "assistant", "content": "Marta Rossi."})]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"qwen3.5:9b"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let note = upload(&svc, &conv, "verbale.txt", "text/plain", "Il verbale della riunione è firmato da Marta Rossi.".into()).await;
    let rows: String = (0..3000).map(|i| format!("{i};Cliente {i};{i},50\n")).collect();
    let table = upload(&svc, &conv, "crediti.csv", "text/csv", format!("Numero;Cliente;Importo\n{rows}").into_bytes()).await;
    let question = "Chi firma il verbale e quanto c'è da incassare in totale?";
    let body = json!({"client_message_id": "c1", "text": question, "attachments": [note, table]});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");

    let request = seen.lock().unwrap()[0].clone();
    let messages = request["messages"].as_array().unwrap();
    let system = messages[0]["content"].as_str().unwrap();
    assert!(system.starts_with("You are Arc, the assistant of Earendel"), "{system}");
    assert!(system.contains("Oggi è ") || system.contains("Today is "), "today's date: {system}");
    assert!(system.contains("described by its card") && system.contains("never ask the person to attach it"), "{system}\n---\n{}", messages.last().unwrap()["content"]);
    let notes = &system[..system.find("### Task:").unwrap_or(system.len())];
    assert!(!notes.contains("crediti") && !notes.contains("verbale.txt"), "the notes never name a file: {notes}");
    let card = &system[system.find("<source id=\"2\" name=\"crediti.csv\" resource-type=\"text\">").expect("the table's card, as source 2")..];
    let card = &card[..card.find("</source>").unwrap()];
    assert!(card.contains("Cliente") && card.contains("3000"), "the table's card: {card}");
    assert!(!system.contains("Cliente 2999"), "its rows are queried, never read");
    let source = format!("<source id=\"1\" name=\"verbale.txt\" resource-type=\"file\" resource-id=\"{note}\">Il verbale della riunione è firmato da Marta Rossi.</source>");
    assert!(system.contains(&source), "the small document whole, as source 1: {system}");
    let user = messages.last().unwrap()["content"].as_str().unwrap();
    let list = format!("<attached_files>\n<file type=\"file\" id=\"{note}\" url=\"{note}\" name=\"verbale.txt\"/>\n<file type=\"file\" id=\"{table}\" url=\"{table}\" name=\"crediti.csv\"/>\n</attached_files>\n\n");
    assert!(user.starts_with(&format!("{list}{question}")), "the list of its files, then the words: {user}");
    assert!(!user.contains("firmato da Marta Rossi") && !user.contains("Cliente"), "the document and the card are in the template, not in the question: {user}");
    let reminder = earendel_i18n::tr(earendel_chat_tools::context::TABLE_REMINDER);
    assert!(user.ends_with(reminder), "the table reminder closes the turn: {user}");
    assert!(user.contains("[Earendel: rispondi in italiano.]"), "{user}");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_request_longer_than_the_models_window_is_refused_and_never_cut() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-context-long-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (port, seen) = fake_engine(vec![]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"qwen3.5:9b"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let text: String = (0..2000).map(|i| format!("Riga {i}: dato distinto.\n")).collect();
    let body = json!({"client_message_id": "l1", "text": text});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "failed", "{answer}");
    let error = answer["error"].to_string();
    assert!(error.contains("conservata") || error.contains("The conversation is kept"), "{answer}");
    assert!(seen.lock().unwrap().is_empty(), "the engine is never asked");
    let _ = std::fs::remove_dir_all(&root);
}

/// Founder, 2026-12-11 (rule b, replacing the reading first): the chat's own model reads the photo itself, in the
/// one request that answers. The photo goes on the person's message as `images`, no step shows, and nothing is asked
/// before the answer.
#[tokio::test]
async fn a_photo_goes_straight_to_the_chats_own_model_in_the_one_request_that_answers() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-vision-turn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (port, seen) = fake_engine_listing(vec![json!({"role": "assistant", "content": "It says NO PARKING."})], seeing_levels());
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let id = upload(&svc, &conv, "sign.png", "image/png", b"\x89PNG\r\n\x1a\nfirst".to_vec()).await;
    let body = json!({"client_message_id": "p1", "text": "What does the sign say?", "attachments": [id]});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(!answer["parts"].as_array().unwrap().iter().any(|p| p["type"] == "tool_call"), "no reading step: {answer}");
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 1, "one request: the answer reads the photo");
    let user = requests[0]["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "user").unwrap().clone();
    assert_eq!(user["images"], json!([earendel_chat_tools::vision::base64(b"\x89PNG\r\n\x1a\nfirst")]), "{user}");
    assert!(!user["content"].as_str().unwrap().contains(earendel_i18n::tr(earendel_chat_tools::vision::MARKER)), "no reading: {user}");
    assert!(requests[0]["model"].as_str().is_some_and(|m| m != "qwen3-vl:8b"));
    let _ = std::fs::remove_dir_all(&root);
}

/// A level without its projector (its download not finished, or a model chosen without one): Arc Light reads the
/// photo with its own projector, on the Mac, and the step names the model that read it. The answering model
/// gets the reading, never the photo.
#[tokio::test]
async fn a_photo_for_a_level_without_its_projector_is_read_by_light_and_the_step_names_it() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-vision-light-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let tags = json!({"models": [{"name": "qwen3.5:9b", "earendel_vision": true}, {"name": "qwen3.8:27b"}, {"name": "qwen3.6:35b-coding"}]});
    let (port, seen) = fake_engine_listing(vec![json!({"role": "assistant", "content": "A road sign: NO PARKING."}), json!({"role": "assistant", "content": "It says NO PARKING."})], tags);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"qwen3.6:35b-coding"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let id = upload(&svc, &conv, "sign.png", "image/png", b"\x89PNG\r\n\x1a\nlight".to_vec()).await;
    let body = json!({"client_message_id": "l1", "text": "What does the sign say?", "attachments": [id]});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let step = answer["parts"].as_array().unwrap().iter().find(|p| p["type"] == "tool_call").expect("the reading shows as a step").clone();
    assert_eq!((step["name"].as_str(), step["status"].as_str()), (Some("view_file"), Some("ok")), "{step}");
    assert!(step["output"].as_str().unwrap().contains("Gemma 4 E4B"), "the step names the model that read the photo: {step}");
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert_eq!(requests[0]["model"], "qwen3.5:9b", "Arc Light reads it");
    assert_eq!(requests[0]["messages"][0]["images"], json!([earendel_chat_tools::vision::base64(b"\x89PNG\r\n\x1a\nlight")]));
    assert!(requests[0].get("keep_alive").is_none() && requests[0]["options"].get("num_ctx").is_none(), "the loaded level is served as it is: {}", requests[0]);
    assert_eq!(requests[1]["model"], "qwen3.6:35b-coding");
    assert!(!requests[1].to_string().contains("\"images\""), "the answering model gets the reading, never the photo");
    let user = requests[1]["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
    assert!(user.contains("A road sign: NO PARKING."), "{user}");
    let _ = std::fs::remove_dir_all(&root);
}

/// An install from before 2026-12-11 whose projectors have not arrived yet, Arc Light's included (offline, say):
/// nobody is asked about the photo (the engine's «not yet» would pass for the reading and be kept for later turns).
/// The chat says that reading photos needs the model's picture module, with its size, and that it downloads by
/// itself once there is a network (founder, 2026-12-11: no other model stands in).
#[tokio::test]
async fn a_photo_for_a_level_without_its_projector_yet_is_not_read_and_says_why() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-vision-noproj-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let tags = json!({"models": [{"name": "qwen3.5:9b"}, {"name": "qwen3.8:27b"}, {"name": "qwen3.6:35b-coding"}]});
    let (port, seen) = fake_engine_listing(vec![json!({"role": "assistant", "content": "I cannot see it yet."})], tags);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"qwen3.6:35b-coding"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let id = upload(&svc, &conv, "sign.png", "image/png", b"\x89PNG\r\n\x1a\nthird".to_vec()).await;
    let body = json!({"client_message_id": "np1", "text": "What does the sign say?", "attachments": [id]});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let step = answer["parts"].as_array().unwrap().iter().find(|p| p["type"] == "tool_call").expect("the reading shows as a step").clone();
    assert_eq!(step["status"], "error", "{step}");
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 1, "only the answer, no reading: {requests:?}");
    assert!(!requests[0].to_string().contains("\"images\""), "{}", requests[0]);
    let user = requests[0]["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
    let said = earendel_chat_tools::vision::missing_module("Qwen4 35B-A3B", Some(614_194_208));
    assert!(user.contains(&said), "{user}");
    assert!(step["output"].as_str().unwrap().contains(&said), "the person reads it too: {step}");
    assert!(said.contains("Qwen4 35B-A3B (614 MB)"), "{said}");
    let _ = std::fs::remove_dir_all(&root);
}

/// A person who chose the Ollama engine (model-engine.json): Ollama lists no `earendel_vision`, so no model reads the
/// photo, and no module will arrive by itself either. The chat says photos are not read with the Ollama engine
/// (founder, 2026-12-11), never the «downloads once there is a network» promise.
#[tokio::test]
async fn with_the_ollama_engine_a_photo_is_not_read_and_the_chat_says_so() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-vision-ollama-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let tags = json!({"models": [{"name": "qwen3.5:9b"}, {"name": "qwen3.6:35b-coding"}], "fake_ollama": true});
    let (port, seen) = fake_engine_listing(vec![json!({"role": "assistant", "content": "I cannot see it."})], tags);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"qwen3.6:35b-coding"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let id = upload(&svc, &conv, "sign.png", "image/png", b"\x89PNG\r\n\x1a\nollama".to_vec()).await;
    let body = json!({"client_message_id": "ol1", "text": "What does the sign say?", "attachments": [id]});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let step = answer["parts"].as_array().unwrap().iter().find(|p| p["type"] == "tool_call").expect("the reading shows as a step").clone();
    assert_eq!(step["status"], "error", "{step}");
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 1, "only the answer: {requests:?}");
    let user = requests[0]["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
    let said = earendel_i18n::tr(earendel_chat_tools::vision::OLLAMA_ENGINE);
    assert!(user.contains(said) && step["output"].as_str().unwrap().contains(said), "{user} / {step}");
    assert!(!user.contains("rete") && !user.contains("network"), "no promise of a download: {user}");
    let _ = std::fs::remove_dir_all(&root);
}

async fn indexed(svc: &ChatService, id: &str) {
    // The host starts the indexer (chat_v1::open); here the document is indexed at once.
    earendel_chat::documents::index(svc, id).unwrap();
    for _ in 0..400 {
        let (_, a) = call(svc, "GET", &format!("/attachments/{id}"), vec![], vec![]).await;
        if a["text_status"] == "ready" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the document was not indexed");
}

/// On Light a file's share is about 13.8 KB: an ordinary indexed document is read by the passages
/// the question finds, the answer is told it read only part, and a question whose words find nothing
/// gets the document's first pages. The file's name never decides the question's language.
#[tokio::test]
async fn a_large_indexed_document_is_read_by_the_passages_the_question_finds() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-passages-turn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (port, seen) = fake_engine(vec![]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"qwen3.5:9b"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let filler = |n: usize| (0..n).map(|i| format!("Paragrafo {i}. Il mare era calmo e la torre bianca sulla scogliera.\n")).collect::<String>();
    let text = format!("Relazione annuale del faro.\n{}Il codice del deposito è GRANITO-42.\n{}", filler(300), filler(300));
    assert!(text.len() > 40_000);
    let id = upload(&svc, &conv, "notes on the report of the board.txt", "text/plain", text.into_bytes()).await;
    indexed(&svc, &id).await;
    let ask = |cmid: &'static str, words: &'static str, attachments: Value| {
        let (svc, conv) = (svc.clone(), conv.clone());
        async move {
            let body = json!({"client_message_id": cmid, "text": words, "attachments": attachments});
            let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
            settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
        }
    };
    let answer = ask("d1", "Qual è il codice del deposito, e chi lo usa?", json!([id])).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let request = seen.lock().unwrap()[0].clone();
    let system = request["messages"][0]["content"].as_str().unwrap().to_string();
    let user = request["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
    let context = &system[system.find("<context>").expect("the template")..];
    assert!(context.contains("GRANITO-42"), "the passage the question finds: {}", &context[..context.len().min(600)]);
    assert!(context.len() < 20_000, "passages, not the whole document: {} bytes", context.len());
    assert!(!user.contains("GRANITO-42") && user.len() < 1_000, "the question keeps the person's words: {} bytes", user.len());
    assert!(system.contains(earendel_i18n::tr(earendel_chat_tools::context::PARTIAL_LINE)), "{system}");
    assert!(user.contains("[Earendel: rispondi in italiano.]"), "the person's words decide, never the file's name: {}", &user[user.len().saturating_sub(300)..]);

    let _ = ask("d2", "Xyzzy?", json!([])).await;
    let request = seen.lock().unwrap()[1].clone();
    let system = request["messages"][0]["content"].as_str().unwrap().to_string();
    let context = &system[system.find("<context>").expect("the template")..];
    assert!(context.contains("Relazione annuale del faro."), "no passage found: its first pages, as its source: {}", &context[..context.len().min(400)]);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn web_search_is_offered_only_when_the_send_turns_it_on_and_the_model_reads_the_search() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-tools-web-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let (port, seen) = fake_engine(vec![
        json!({"role": "assistant", "content": "No web here."}),
        tool_call("search_web", json!({"query": "rust book"})),
        json!({"role": "assistant", "content": "Found it."}),
    ]);
    // No web on this host: the call still reaches the model, with the reason.
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"m"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();

    let send = |id: &str, text: &str, web: bool| json!({"client_message_id": id, "text": text, "tools": {"web_search": web}}).to_string().into_bytes();
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), send("a", "hello", false), vec![]).await;
    settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), send("b", "what is the rust book?", true), vec![]).await;
    let m = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;

    let seen = seen.lock().unwrap();
    assert!(!offered(&seen[0]).iter().any(|n| n == "search_web" || n == "fetch_url"), "off: not offered");
    assert!(offered(&seen[1]).contains(&"search_web".to_string()) && offered(&seen[1]).contains(&"fetch_url".to_string()));
    let tool = seen[2]["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "tool").unwrap();
    assert!(tool["content"].as_str().unwrap().contains("web_off"), "{tool}");
    let part = m["parts"].as_array().unwrap().iter().find(|p| p["type"] == "tool_call").unwrap();
    assert_eq!((part["name"].as_str(), part["status"].as_str()), (Some("search_web"), Some("error")));
}

#[tokio::test]
async fn arc_asks_the_person_with_a_card_and_reads_the_option_chosen() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-tools-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let (port, seen) = fake_engine(vec![
        tool_call("ask_person", json!({"question": "Which format?", "options": ["CSV", "Excel"]})),
        json!({"role": "assistant", "content": "Excel it is."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"m"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), br#"{"client_message_id":"a","text":"export the list"}"#.to_vec(), vec![]).await;

    let mut card = Value::Null;
    for _ in 0..200 {
        let (_, list) = call(&svc, "GET", &format!("/approvals?conversation={conv}"), vec![], vec![]).await;
        if let Some(a) = list["approvals"].as_array().and_then(|a| a.first()) {
            card = a.clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!((card["kind"].as_str(), card["question"].as_str()), (Some("question"), Some("Which format?")), "{card}");
    assert_eq!(card["options"], json!(["CSV", "Excel"]));
    let id = card["id"].as_str().unwrap();
    let (status, _) = call(&svc, "POST", &format!("/approvals/{id}"), br#"{"answer_id":"k","choice":1}"#.to_vec(), vec![]).await;
    assert_eq!(status, 200);
    let m = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(m["status"], "complete");
    let seen = seen.lock().unwrap();
    assert!(offered(&seen[0]).contains(&"ask_person".to_string()));
    let tool = seen[1]["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "tool").unwrap();
    assert_eq!(serde_json::from_str::<Value>(tool["content"].as_str().unwrap()).unwrap(), json!({"ok": true, "answer": "Excel"}));
}

/// Automatico decides per message (host-workspace's finding: it was «on» for every message), and a
/// level the conversation keeps applies to a send that names none, as its model does (§3).
#[tokio::test]
async fn automatico_thinks_per_message_and_the_conversations_level_applies() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-tools-think-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (port, seen) = fake_engine(vec![]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let mut sent_think = Vec::new();
    for (conversation, text) in [(json!({}), "Hi!"), (json!({}), "Think carefully, step by step: compare two cache designs"), (json!({"reasoning": "high"}), "Hi!")] {
        let (_, conv) = call(&svc, "POST", "/conversations", serde_json::to_vec(&conversation).unwrap(), vec![]).await;
        let conv = conv["id"].as_str().unwrap().to_string();
        let body = json!({"client_message_id": "a", "text": text});
        let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
        let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
        assert_eq!(answer["status"], "complete", "{answer}");
        sent_think.push(seen.lock().unwrap().last().unwrap()["think"].clone());
    }
    assert_eq!(sent_think, [json!(false), json!(true), json!("high")]);
    let _ = std::fs::remove_dir_all(&root);
}

/// Gate A3 with rule b (founder, 2026-12-11): a later question about an earlier photo sends the photo again, on its
/// own message, to the model that reads it; the new question carries none.
#[tokio::test]
async fn a_later_question_about_an_earlier_photo_sends_that_photo_again() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-vision-followup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (port, seen) = fake_engine_listing(
        vec![json!({"role": "assistant", "content": "The total is 71.70 EUR and 3 desk lamps were bought."}), json!({"role": "assistant", "content": "The bulbs cost 12.00 EUR."})],
        seeing_levels(),
    );
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let id = upload(&svc, &conv, "receipt.png", "image/png", b"\x89PNG\r\n\x1a\nreceipt".to_vec()).await;
    let send = |cmid: &'static str, text: &'static str, attachments: Value| {
        let (svc, conv) = (svc.clone(), conv.clone());
        async move {
            let body = json!({"client_message_id": cmid, "text": text, "attachments": attachments});
            let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
            settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
        }
    };
    let first = send("r1", "What is the order total, and how many desk lamps were bought?", json!([id])).await;
    assert_eq!(first["status"], "complete", "{first}");
    let second = send("r2", "And how much did the bulbs cost altogether?", json!([])).await;
    assert_eq!(second["status"], "complete", "{second}");
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "one request a turn");
    let users: Vec<Value> = requests[1]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "user").cloned().collect();
    let earlier = users.iter().find(|m| m["content"].as_str().unwrap().contains("What is the order total")).expect("the earlier question is in the history");
    assert_eq!(earlier["images"], json!([earendel_chat_tools::vision::base64(b"\x89PNG\r\n\x1a\nreceipt")]), "the photo goes again with its question: {earlier}");
    assert!(users.last().unwrap().get("images").is_none(), "the new question carries no photo of its own");
    let _ = std::fs::remove_dir_all(&root);
}

/// A chat whose photo was read before (by Arc Light, or by the images model before rc.20) keeps that reading with
/// its question when a model that reads pictures answers later: the message carries the reading or the photo,
/// never both.
#[tokio::test]
async fn an_earlier_photo_already_read_keeps_its_reading_and_is_not_sent_again() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-vision-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let listed = Arc::new(Mutex::new(json!({"models": [{"name": "qwen3.5:9b", "earendel_vision": true}, {"name": "qwen3.8:27b"}, {"name": "qwen3.6:35b-coding"}]})));
    let (port, seen) = fake_engine_with(
        vec![
            json!({"role": "assistant", "content": "Order 4471. Bulb E14 5 x 2.40 EUR = 12.00 EUR. Total 71.70 EUR."}),
            json!({"role": "assistant", "content": "The total is 71.70 EUR."}),
            json!({"role": "assistant", "content": "The bulbs cost 12.00 EUR."}),
        ],
        listed.clone(),
    );
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"qwen3.6:35b-coding"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let id = upload(&svc, &conv, "receipt.png", "image/png", b"\x89PNG\r\n\x1a\nreceipt".to_vec()).await;
    let send = |cmid: &'static str, text: &'static str, attachments: Value| {
        let (svc, conv) = (svc.clone(), conv.clone());
        async move {
            let body = json!({"client_message_id": cmid, "text": text, "attachments": attachments});
            let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
            settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
        }
    };
    let first = send("k1", "What is the order total?", json!([id])).await;
    assert_eq!(first["status"], "complete", "{first}");
    *listed.lock().unwrap() = seeing_levels();
    let second = send("k2", "And how much did the bulbs cost altogether?", json!([])).await;
    assert_eq!(second["status"], "complete", "{second}");
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 3, "read by Light, answered, then answered: {requests:?}");
    let earlier = requests[2]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "user" && m["content"].as_str().unwrap().contains("What is the order total")).unwrap().clone();
    assert!(earlier["content"].as_str().unwrap().contains("Bulb E14 5 x 2.40 EUR = 12.00 EUR"), "the reading stays with its question: {earlier}");
    assert!(earlier.get("images").is_none(), "the photo is not sent again beside its reading: {earlier}");
    let _ = std::fs::remove_dir_all(&root);
}

/// An embedder as slow as a long document makes the engine's, that gives no vectors in the end: the
/// index keeps the passages' words, as the host's does when the embedding model fails.
struct SlowEmbedder;

impl earendel_chat::documents::Embedder for SlowEmbedder {
    fn model(&self) -> String {
        "slow-test".into()
    }
    fn embed(&self, _texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        std::thread::sleep(Duration::from_millis(1500));
        Err("no vectors in this test".into())
    }
}

/// Gate A7 (0.6.0-rc.5): a long document sent with its question is still being indexed when the turn
/// starts (the 0.6 composer sends at once; 0.5's waited for the upload to be processed). The answer
/// waits for the host's indexer and reads the passages the question finds, instead of answering from
/// the first pages with «I am still reading the document».
#[tokio::test]
async fn a_question_sent_with_a_document_waits_for_its_index() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-index-wait-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (port, seen) = fake_engine(vec![json!({"role": "assistant", "content": "212 barrels of olive oil, delivered at Porto Vecchio."})]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let config = Config { embedder: Some(Arc::new(SlowEmbedder)), ..Config::default() };
    let svc = ChatService::open(&root.join("chat"), config, Arc::new(runner)).unwrap();
    earendel_chat::documents::start_indexer(&svc);
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"model":"qwen3.5:9b"}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let filler = |n: usize| (0..n).map(|i| format!("Entry {i}. The archive keeps letters, invoices and shipping notes in no particular order.\n")).collect::<String>();
    let text = format!("{}The schooner Marisol carried 212 barrels of olive oil, delivered at Porto Vecchio.\n{}", filler(900), filler(900));
    assert!(text.len() > 150_000);
    let id = upload(&svc, &conv, "archive.txt", "text/plain", text.into_bytes()).await;
    let body = json!({"client_message_id": "m1", "text": "What was the cargo of the schooner Marisol, and where was it delivered?", "attachments": [id]});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let (_, a) = call(&svc, "GET", &format!("/attachments/{id}"), vec![], vec![]).await;
    assert_eq!(a["text_status"], "pending", "still being indexed");
    assert!(seen.lock().unwrap().is_empty(), "the model is not asked while the document is being indexed");
    let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let request = seen.lock().unwrap()[0].clone();
    let system = request["messages"][0]["content"].as_str().unwrap().to_string();
    assert!(!system.contains(earendel_i18n::tr(earendel_chat_tools::context::READING_LINE)), "not answered from the first pages");
    assert!(system.contains("212 barrels of olive oil"), "the passage the question finds");
    let _ = std::fs::remove_dir_all(&root);
}

/// The table note is off only in the turn that sends a photo with the person's message (founder, 2026-12-11:
/// «in un turno con la foto»). An earlier photo, sent again with the history, does not turn it off for later turns:
/// a figure no query gave about a table attached after it is still named.
#[tokio::test]
async fn an_earlier_photo_does_not_turn_the_table_note_off_for_a_later_turn() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-vision-later-table-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    tables_cache();
    let (port, seen) = fake_engine_listing(
        vec![
            json!({"role": "assistant", "content": "It is a shop receipt."}),
            json!({"role": "assistant", "content": "In the North region the best month had 4471 units."}),
        ],
        seeing_levels(),
    );
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let photo = upload(&svc, &conv, "receipt.png", "image/png", b"\x89PNG\r\n\x1a\nreceipt".to_vec()).await;
    let body = json!({"client_message_id": "lt1", "text": "What is this?", "attachments": [photo]});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    assert_eq!(settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await["status"], "complete");
    let csv = "region,month,units\nNorth,Jan,51\nNorth,Feb,29\nNorth,Mar,60\nNorth,Apr,93\nNorth,May,16\nSouth,Jan,19\nSouth,Apr,56\n";
    let table = upload(&svc, &conv, "sales.csv", "text/csv", csv.as_bytes().to_vec()).await;
    let body = json!({"client_message_id": "lt2", "text": "Which month had the most units in the North region?", "attachments": [table]});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    assert!(seen.lock().unwrap()[1].to_string().contains("\"images\""), "the earlier photo went again");
    let text: String = answer["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "text").map(|p| p["text"].as_str().unwrap()).collect();
    assert!(text.contains("4471._") || text.contains("4471."), "{text}");
    assert!(text.matches("4471").count() >= 2, "the table note names the figure no query gave: {text}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Gate A8 (0.6.0-rc.5): a photo and a small table in one message. A figure the answer takes from the
/// photo (the order number) is not flagged as one the table should have given. Since rule b (2026-12-11) the photo
/// goes straight to the model and the host has no reading to tell its figures by: in a turn whose model sees a
/// photo, the table note names no figure.
#[tokio::test]
async fn a_figure_from_the_photos_reading_is_not_flagged_as_an_unqueried_table_figure() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-vision-table-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    tables_cache();
    let (port, seen) = fake_engine_listing(
        vec![json!({"role": "assistant", "content": "The receipt's order number is 4471. In the North region the month with the most units is April, with 93 units."})],
        seeing_levels(),
    );
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let photo = upload(&svc, &conv, "receipt.png", "image/png", b"\x89PNG\r\n\x1a\nreceipt".to_vec()).await;
    let csv = "region,month,units\nNorth,Jan,51\nNorth,Feb,29\nNorth,Mar,60\nNorth,Apr,93\nNorth,May,16\nSouth,Jan,19\nSouth,Apr,56\n";
    let table = upload(&svc, &conv, "sales.csv", "text/csv", csv.as_bytes().to_vec()).await;
    let body = json!({"client_message_id": "t1", "text": "Two questions: the receipt's order number, and the month with the most units in the North region.", "attachments": [photo, table]});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert_eq!(answer["status"], "complete", "{answer}");
    let text: String = answer["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "text").map(|p| p["text"].as_str().unwrap()).collect();
    assert!(text.contains("4471") && text.contains("93"), "{text}");
    assert!(!text.contains("4471._"), "the order number comes from the photo: no table note names it: {text}");
    assert!(seen.lock().unwrap()[0].to_string().contains("\"images\""), "the photo went straight to the model");
    let _ = std::fs::remove_dir_all(&root);
}
