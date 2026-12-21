//! A large file's passages found by meaning, with the person's Documents settings (contract 1.44.0),
//! as b17's chat finds a file's chunks (`query_doc` and, hybrid on, `query_doc_with_hybrid_search`
//! with `RerankCompressor`, no reranker): the question shares no word with the passage it needs.
//! The service is built as the host builds it (`chat_v1::documents_search`); the settings are read
//! from an Open WebUI database of the test's own. The engine is a loopback fake whose `/api/embed`
//! gives a scripted vector (one axis for the ship's meaning, another per other passage): this proves
//! the path from the settings and the engine to the template, not the real embedder's quality.

use earendel_chat::{api, Body, ChatService, Config, Request};
use earendel_host::chat_v1::runner::ArcRunner;
use earendel_host::personal_memory;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Words that carry the ship's meaning; the question and the passage share none of them.
const SHIP: [&str; 6] = ["ship", "leave", "port", "vessel", "departed", "harbour"];
const DIMS: usize = 8;

/// The scripted vector of a text: the first axis when it speaks of the ship, else one axis of the
/// other seven chosen by its bytes.
fn vector(text: &str) -> Vec<f64> {
    let lower = text.to_lowercase();
    let mut v = vec![0.0; DIMS];
    if SHIP.iter().any(|w| lower.split(|c: char| !c.is_alphanumeric()).any(|t| t == *w)) {
        v[0] = 1.0;
    } else {
        let sum: usize = text.bytes().map(usize::from).sum();
        v[1 + sum % (DIMS - 1)] = 1.0;
    }
    v
}

/// The rerank requests the engine's port got as the person's external reranker (body, its
/// `Authorization`), and whether it answers 500.
static RERANKS: Mutex<Vec<(Value, String)>> = Mutex::new(Vec::new());
static RERANK_DOWN: AtomicBool = AtomicBool::new(false);
/// Every text `/api/embed` was given, in order.
static EMBEDDED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// While set, `/api/embed` waits before it answers (an engine slow to embed).
static HOLD_EMBED: AtomicBool = AtomicBool::new(false);
/// While set, every chat is answered with no text (a model that closes without an answer).
static EMPTY_ANSWER: AtomicBool = AtomicBool::new(false);

/// Lists `qwen3.5:9b`, embeds as [`vector`] (a 500 while `down`), reranks at `/v1/rerank` (each
/// document scored by its place, so the last comes first; a 500 while [`RERANK_DOWN`]) and answers
/// every chat with «Ok.»; keeps the chat requests and counts the embeddings given.
fn engine() -> (u16, Arc<Mutex<Vec<Value>>>, Arc<Mutex<usize>>, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let embeds = Arc::new(Mutex::new(0usize));
    let down = Arc::new(AtomicBool::new(false));
    let (kept, counted, off) = (seen.clone(), embeds.clone(), down.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut len, mut auth) = (String::new(), 0usize, String::new());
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
                if line.to_ascii_lowercase().starts_with("authorization:") {
                    auth = line["authorization:".len()..].trim().to_string();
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
            let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            if first.starts_with("GET /api/tags") {
                whole(&mut stream, json!({"models": [{"name": "qwen3.5:9b", "model": "qwen3.5:9b", "details": {"format": "gguf", "family": "qwen"}}]}));
                continue;
            }
            if first.starts_with("POST /v1/rerank") {
                RERANKS.lock().unwrap().push((request.clone(), auth.clone()));
                if RERANK_DOWN.load(Ordering::SeqCst) {
                    let head = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(head.as_bytes());
                    continue;
                }
                let n = request["documents"].as_array().map_or(0, Vec::len);
                // Results in another order than the documents', as a reranker may give them.
                let results: Vec<Value> = (0..n).rev().map(|i| json!({"index": i, "relevance_score": i as f64})).collect();
                whole(&mut stream, json!({"results": results}));
                continue;
            }
            while first.starts_with("POST /api/embed") && HOLD_EMBED.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            if first.starts_with("POST /api/embed") && off.load(Ordering::SeqCst) {
                let text = "{\"error\":\"embedding model not loaded\"}";
                let head = format!("HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", text.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(text.as_bytes());
                continue;
            }
            if first.starts_with("POST /api/embed") {
                let inputs = request["input"].as_array().cloned().unwrap_or_default();
                *counted.lock().unwrap() += inputs.len();
                EMBEDDED.lock().unwrap().extend(inputs.iter().map(|t| t.as_str().unwrap_or("").to_string()));
                let rows: Vec<Vec<f64>> = inputs.iter().map(|t| vector(t.as_str().unwrap_or(""))).collect();
                whole(&mut stream, json!({"model": request["model"], "embeddings": rows}));
                continue;
            }
            if !first.starts_with("POST /api/chat") {
                whole(&mut stream, json!({}));
                continue;
            }
            kept.lock().unwrap().push(request);
            let lines = format!(
                "{}\n{}\n",
                json!({"message": {"role": "assistant", "content": if EMPTY_ANSWER.load(Ordering::SeqCst) { "" } else { "Ok." }}, "done": false}),
                json!({"message": {"role": "assistant", "content": ""}, "done": true, "done_reason": "stop", "prompt_eval_count": 10, "eval_count": 5})
            );
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", lines.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(lines.as_bytes());
        }
    });
    (port, seen, embeds, down)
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

/// Sends a question and waits for its answer: the chat requests its turn made.
async fn ask(svc: &ChatService, seen: &Arc<Mutex<Vec<Value>>>, conv: &str, id: &str, text: &str, attachments: Value) -> Vec<Value> {
    let before = seen.lock().unwrap().len();
    let answer_id = send(svc, conv, id, text, attachments).await;
    let m = ended(svc, conv, &answer_id).await;
    assert_eq!(m["status"], "complete", "{m}");
    seen.lock().unwrap()[before..].to_vec()
}

/// Sends a question; the answer's id.
async fn send(svc: &ChatService, conv: &str, id: &str, text: &str, attachments: Value) -> String {
    let (status, sent) = call(svc, "POST", &format!("/conversations/{conv}/messages"), json!({"client_message_id": id, "text": text, "attachments": attachments})).await;
    assert_eq!(status, 202, "{sent}");
    sent["assistant"]["id"].as_str().unwrap().to_string()
}

/// The answer as the conversation shows it now.
async fn answer(svc: &ChatService, conv: &str, answer_id: &str) -> Value {
    let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    snap["messages"].as_array().unwrap().iter().find(|m| m["id"] == answer_id).cloned().unwrap()
}

/// The answer once its turn has ended.
async fn ended(svc: &ChatService, conv: &str, answer_id: &str) -> Value {
    for _ in 0..800 {
        let m = answer(svc, conv, answer_id).await;
        if !["running", "queued"].contains(&m["status"].as_str().unwrap()) {
            return m;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the turn did not end");
}

/// The last answer of a conversation.
async fn last_answer(svc: &ChatService, conv: &str) -> Value {
    let (_, snap) = call(svc, "GET", &format!("/conversations/{conv}"), Value::Null).await;
    snap["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "assistant").cloned().unwrap()
}

/// The file search's steps an answer shows (`search_document` tool calls).
fn steps(m: &Value) -> Vec<Value> {
    m["parts"].as_array().unwrap().iter().filter(|p| p["type"] == "tool_call" && p["name"] == "search_document").cloned().collect()
}

/// The bodies of the `<source>` blocks in the system message's `<context>`.
fn blocks(request: &Value) -> Vec<String> {
    let system = request["messages"][0]["content"].as_str().unwrap_or("");
    let (Some(start), Some(end)) = (system.find("<context>\n"), system.rfind("\n</context>")) else { return Vec::new() };
    let mut rest = &system[start..end];
    let mut out = Vec::new();
    while let Some(at) = rest.find("<source ") {
        let open_end = at + rest[at..].find('>').unwrap() + 1;
        let close = open_end + rest[open_end..].find("</source>").unwrap();
        out.push(rest[open_end..close].to_string());
        rest = &rest[close + "</source>".len()..];
    }
    out
}

/// Open WebUI's `config` table with these settings (key, JSON value), as its database keeps them.
fn settings(db: &std::path::Path, rows: &[(&str, Value)]) {
    let c = rusqlite::Connection::open(db).unwrap();
    c.execute_batch("CREATE TABLE IF NOT EXISTS config (key TEXT PRIMARY KEY, value JSON); DELETE FROM config;").unwrap();
    for (key, value) in rows {
        c.execute("INSERT INTO config (key, value) VALUES (?1, ?2)", rusqlite::params![key, value.to_string()]).unwrap();
    }
}

/// A ledger of about 23 KB (big.txt's size, searched, not whole) whose middle holds the one
/// paragraph about the ship; no other paragraph uses a word of the question.
fn ledger(code: &str) -> String {
    let mut text = String::new();
    for n in 1..=260 {
        if n == 130 {
            text.push_str(&format!("Our vessel departed harbour at dawn, carrying grain; its registry code is {code}.\n\n"));
        }
        text.push_str(&format!("Ledger entry {n}: apples counted, oranges weighed, invoices filed by clerk {n} in office {}.\n\n", n % 9));
    }
    text
}

async fn upload(svc: &ChatService, conv: &str, name: &str, mime: &str, text: &str) -> String {
    use earendel_chat::{attachments, model::AttachmentSource};
    let file = attachments::put(svc, name, mime, text.as_bytes(), AttachmentSource::Upload, Some(conv), None, None, None, None).unwrap();
    for _ in 0..250 {
        let (_, meta) = call(svc, "GET", &format!("/attachments/{}", file.id), Value::Null).await;
        if meta["text_status"] == "ready" {
            return file.id;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("indexing {name} did not finish");
}

#[tokio::test]
async fn a_large_file_is_read_by_the_passages_nearest_the_question_with_the_persons_settings() {
    let dir = std::env::temp_dir().join(format!("earendel-chat-file-meaning-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let (support, home, projects, memory, owui) = (dir.join("support"), dir.join("home"), dir.join("projects"), dir.join("memory"), dir.join("open-webui"));
    for d in [&support, &home, &projects, &memory, &owui] {
        std::fs::create_dir_all(d).unwrap();
    }
    let db = owui.join("webui.db");
    settings(&db, &[("rag.top_k", json!(2)), ("rag.enable_hybrid_search", json!(false))]);
    let (port, seen, embeds, down) = engine();
    std::env::set_var("EARENDEL_TEST_ISOLATION", "1");
    // The steps' sentences in English (the app's language set to English).
    std::env::set_var("EARENDEL_LANGUAGE", "en");
    std::env::set_var("EARENDEL_SUPPORT_DIR", &support);
    std::env::set_var("EARENDEL_PROJECTS_DIR", &projects);
    std::env::set_var("HOME", &home);
    std::env::set_var(personal_memory::ENV, &memory);
    std::env::set_var("EARENDEL_OPENWEBUI_DATA", &owui);
    std::env::set_var(earendel_address::PORT_ENV, port.to_string());
    std::fs::create_dir_all(support.join("chat")).unwrap();
    std::fs::write(support.join("chat/person.json"), r#"{"id":"test-person","from":"local"}"#).unwrap();
    let runner = ArcRunner { projects: projects.clone(), engine_port: Some(port), web: None };
    let (embedder, retrieval, reranker) = earendel_host::chat_v1::documents_search();
    let config = Config { person_memory: Some(Arc::new(earendel_host::chat_v1::onboarding::HostMemory)), embedder, retrieval, reranker, ..Config::default() };
    let svc = ChatService::open(&dir.join("chat"), config, Arc::new(runner)).unwrap();

    let (_, conv) = call(&svc, "POST", "/conversations", json!({})).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let headers = vec![
        ("Authorization".into(), format!("Bearer {}", svc.token())),
        ("X-Name".into(), "ledger.txt".into()),
        ("Content-Type".into(), "text/plain".into()),
        ("X-Conversation-Id".into(), conv.clone()),
    ];
    let reply = svc.handle(Request { method: "POST".into(), target: format!("{}/attachments", api::BASE), headers, body: ledger("KESTREL-7").into_bytes() }).await;
    let Body::Bytes(b) = reply.body else { panic!("an upload answers with its attachment") };
    let file: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(reply.status, 201, "{file}");
    let id = file["id"].as_str().unwrap().to_string();
    assert_eq!(earendel_chat::documents::index(&svc, &id).unwrap(), earendel_chat::model::TextStatus::Ready);
    assert!(*embeds.lock().unwrap() > 1, "the file's passages were embedded by the engine");

    // Hybrid off (Open WebUI's default and the person's): the `top_k` passages nearest by meaning,
    // though the question shares no word with the one it needs.
    let question = "When did the ship leave port?";
    let embedded_before = EMBEDDED.lock().unwrap().len();
    let calls = ask(&svc, &seen, &conv, "m1", question, json!([id])).await;
    let found = blocks(&calls[0]);
    // The search embeds the person's message as the model receives it (b17 searches after Earendel's
    // filter: the saved chat's `<attached_files>`, the question, the language tail), not the bare words.
    let sent = calls[0]["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "user").unwrap()["content"].as_str().unwrap().to_string();
    assert!(sent.contains("<attached_files>") && sent.contains(question) && sent.len() > question.len() + 40, "{sent}");
    let queries: Vec<String> = EMBEDDED.lock().unwrap()[embedded_before..].to_vec();
    assert_eq!(queries, vec![sent.clone()], "the one text embedded for the question is the message as sent");
    assert_eq!(found.len(), 2, "rag.top_k = 2 passages: {found:?}");
    assert!(found[0].contains("KESTREL-7"), "the nearest passage first: {found:?}");
    assert!(!found[0].starts_with("Ledger entry 1:"), "a passage, not the first pages");
    assert_eq!(steps(&last_answer(&svc, &conv).await), Vec::<Value>::new(), "a quick search by meaning shows no step");

    // Hybrid on with a threshold: candidates by words and by meaning scored again by cosine, those
    // under 0.9 dropped (every other passage is orthogonal to the question here).
    settings(&db, &[("rag.top_k", json!(5)), ("rag.top_k_reranker", json!(5)), ("rag.enable_hybrid_search", json!(true)), ("rag.relevance_threshold", json!(0.9))]);
    let calls = ask(&svc, &seen, &conv, "m2", "Which ship leaves port?", json!([])).await;
    let found = blocks(&calls[0]);
    assert!(!found.is_empty() && found.iter().all(|p| p.contains("KESTREL-7")), "only the passages over the threshold: {found:?}");

    // `rag.top_k` read at each turn: 1 now.
    settings(&db, &[("rag.top_k", json!(1))]);
    let calls = ask(&svc, &seen, &conv, "m3", "The ship: when did it leave port?", json!([])).await;
    let found = blocks(&calls[0]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("KESTREL-7"), "{found:?}");

    // A file indexed while the engine gave no vectors (as every file indexed before 1.44.0) is read
    // by words; at its first question, the engine answering, it is embedded before the answer.
    down.store(true, Ordering::SeqCst);
    let (_, old) = call(&svc, "POST", "/conversations", json!({})).await;
    let old = old["id"].as_str().unwrap().to_string();
    let headers = vec![
        ("Authorization".into(), format!("Bearer {}", svc.token())),
        ("X-Name".into(), "ledger-old.txt".into()),
        ("Content-Type".into(), "text/plain".into()),
        ("X-Conversation-Id".into(), old.clone()),
    ];
    let reply = svc.handle(Request { method: "POST".into(), target: format!("{}/attachments", api::BASE), headers, body: ledger("OSPREY-3").into_bytes() }).await;
    let Body::Bytes(b) = reply.body else { panic!("an upload answers with its attachment") };
    let old_id = serde_json::from_slice::<Value>(&b).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(earendel_chat::documents::index(&svc, &old_id).unwrap(), earendel_chat::model::TextStatus::Ready, "words only, still ready");
    let r = earendel_chat::documents::Retrieval { top_k: 2, ..Default::default() };
    let words = earendel_chat::documents::retrieve(&svc, "registry code", &old, &old_id, &r).unwrap();
    assert!(matches!(words.fallbacks[..], [earendel_chat::documents::Fallback::QuestionNotEmbedded(_)]), "{:?}", words.fallbacks);
    let words = words.hits;
    assert!(!words.is_empty() && words.iter().all(|h| h.matched == earendel_chat::model::MatchKind::Text), "by words while the engine gives no vectors: {words:?}");
    down.store(false, Ordering::SeqCst);
    let before = *embeds.lock().unwrap();
    settings(&db, &[("rag.top_k", json!(2))]);
    let calls = ask(&svc, &seen, &old, "o1", question, json!([old_id])).await;
    let found = blocks(&calls[0]);
    assert!(*embeds.lock().unwrap() > before + 2, "the file's passages embedded before the answer");
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].contains("OSPREY-3"), "read by meaning at its first question: {found:?}");

    // Hybrid search with the person's external reranker (Admin › Documents): the candidates by words
    // and by meaning go to it, its scores order them, the best `min(top_k, top_k_reranker)` are kept.
    let reranker = [
        ("rag.enable_hybrid_search", json!(true)),
        ("rag.reranking_engine", json!("external")),
        ("rag.reranking_model", json!("rerank-test")),
        ("rag.external_reranker_url", json!(format!("http://127.0.0.1:{port}/v1/rerank"))),
        ("rag.external_reranker_api_key", json!("key-1")),
    ];
    settings(&db, &[&reranker[..], &[("rag.top_k", json!(3)), ("rag.top_k_reranker", json!(2))]].concat());
    let calls = ask(&svc, &seen, &conv, "r1", "Ledger entry 12: which ship?", json!([])).await;
    let (asked, auth) = RERANKS.lock().unwrap().last().cloned().expect("the reranker was asked");
    assert_eq!(auth, "Bearer key-1");
    assert_eq!((asked["model"].as_str(), asked["query"].as_str()), (Some("rerank-test"), Some("Ledger entry 12: which ship?")));
    let documents: Vec<String> = asked["documents"].as_array().unwrap().iter().map(|d| d.as_str().unwrap().to_string()).collect();
    assert_eq!(asked["top_n"], json!(documents.len()));
    assert!(documents.len() > 2, "words and meaning candidates, up to top_k each: {}", documents.len());
    let found = blocks(&calls[0]);
    let mut expected: Vec<String> = documents.iter().rev().take(2).cloned().collect();
    expected.truncate(2);
    assert_eq!(found, expected, "the reranker's order, top_k_reranker of them");

    // A reranker that fails: the ensemble's candidates, uncut (top_k is not under top_k_reranker).
    RERANK_DOWN.store(true, Ordering::SeqCst);
    let calls = ask(&svc, &seen, &conv, "r2", "Ledger entry 12: which ship?", json!([])).await;
    let (failed, _) = RERANKS.lock().unwrap().last().cloned().unwrap();
    let mut asked_texts: Vec<String> = failed["documents"].as_array().unwrap().iter().map(|d| d.as_str().unwrap().to_string()).collect();
    let mut found = blocks(&calls[0]);
    assert_eq!(found.len(), asked_texts.len(), "every candidate, in the ensemble's order");
    asked_texts.sort();
    found.sort();
    assert_eq!(found, asked_texts);
    let shown = steps(&last_answer(&svc, &conv).await);
    assert_eq!(shown.len(), 1, "the reranker's failure is said: {shown:?}");
    assert_eq!(shown[0]["status"], "error");
    assert!(shown[0]["output"].as_str().unwrap().contains("reranker"), "{shown:?}");
    RERANK_DOWN.store(false, Ordering::SeqCst);
    settings(&db, &[("rag.enable_hybrid_search", json!(false)), ("rag.reranking_engine", json!("")), ("rag.top_k", json!(2))]);

    // The engine cannot embed the question: the answer still arrives, with the passages found by
    // words, and the turn says so.
    down.store(true, Ordering::SeqCst);
    let calls = ask(&svc, &seen, &conv, "e1", "Ledger entry 12: which ship?", json!([])).await;
    let found = blocks(&calls[0]);
    assert!(!found.is_empty() && found[0].contains("Ledger entry 12"), "by words: {found:?}");
    let shown = steps(&last_answer(&svc, &conv).await);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0]["status"], "error");
    assert!(shown[0]["output"].as_str().unwrap().contains("words only"), "{shown:?}");

    // A model that then closes with no text: the step and the sources are not an answer (the runner
    // ends it `empty`).
    EMPTY_ANSWER.store(true, Ordering::SeqCst);
    let empty = send(&svc, &conv, "e2", "Ledger entry 12: which ship?", json!([])).await;
    let m = ended(&svc, &conv, &empty).await;
    assert_eq!(m["status"], "empty", "{m}");
    EMPTY_ANSWER.store(false, Ordering::SeqCst);
    down.store(false, Ordering::SeqCst);

    // An engine slow to embed: while the search waits, the turn shows it, then what it found.
    HOLD_EMBED.store(true, Ordering::SeqCst);
    let slow = send(&svc, &conv, "s1", "When did the ship leave port?", json!([])).await;
    let mut running = false;
    for _ in 0..400 {
        let m = answer(&svc, &conv, &slow).await;
        if steps(&m).iter().any(|p| p["status"] == "running") {
            running = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    HOLD_EMBED.store(false, Ordering::SeqCst);
    assert!(running, "a running step while the engine embeds");
    let m = ended(&svc, &conv, &slow).await;
    assert_eq!(m["status"], "complete", "{m}");
    let shown = steps(&m);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0]["status"], "ok", "{shown:?}");
    // The production upload queue prepares text even when the embedding model is cold.
    use earendel_chat::{documents, model::MatchKind};
    documents::start_indexer(&svc);
    let (_, a) = call(&svc, "POST", "/conversations", json!({})).await;
    let (_, b) = call(&svc, "POST", "/conversations", json!({})).await;
    let (a, b) = (a["id"].as_str().unwrap(), b["id"].as_str().unwrap());
    let count = || EMBEDDED.lock().unwrap().len();
    let before = count();
    let note = upload(&svc, a, "note.txt", "text/plain", "A vessel departed harbour at dawn carrying indigo.").await;
    let table = upload(&svc, a, "fruit.csv", "text/csv", "fruit,count\npear,14\nplum,27\n").await;
    let other = upload(&svc, b, "other.txt", "text/plain", "A vessel departed at midnight.").await;
    assert_eq!(count(), before, "upload should not start a second model");
    let calls = ask(&svc, &seen, a, "direct", "Read both files.", json!([note, table])).await;
    let prompt = calls[0]["messages"].to_string();
    assert!(prompt.contains("indigo") && prompt.contains("pear"), "{prompt}");
    assert_eq!(count(), before, "reading the files directly does not need vectors");

    // Explicit search still finds the note by meaning, and embeds only the requested scope.
    let hits = documents::search(&svc, "ship", Some(a), 10).unwrap().hits;
    assert!(hits.iter().any(|h| h.attachment_id == note && h.matched == MatchKind::Vector));
    assert_eq!(count(), before + 3, "the question and two passages");
    documents::search(&svc, "ship", Some(a), 10).unwrap();
    assert_eq!(count(), before + 4, "only the new question");
    let hits = documents::search(&svc, "ship", None, 50).unwrap().hits;
    assert!(hits.iter().any(|h| h.attachment_id == other && h.matched == MatchKind::Vector));
    assert_eq!(count(), before + 6, "the question and the remaining passage");

    // Even when a table cannot fit whole, its exact query path needs no vectors.
    let (_, c) = call(&svc, "POST", "/conversations", json!({})).await;
    let c = c["id"].as_str().unwrap();
    let before = count();
    let csv = include_str!("fixtures/oracle-b17/big.csv");
    let big = upload(&svc, c, "big.csv", "text/csv", csv).await;
    let calls = ask(&svc, &seen, c, "table", "How many rows are there?", json!([big])).await;
    assert_eq!(blocks(&calls[0]), [include_str!("fixtures/oracle-b17/source-16.txt")]);
    assert_eq!(count(), before, "the table card does not need semantic search");

    // A long document in the same conversation gets vectors when it is actually read.
    let long = upload(&svc, c, "log.txt", "text/plain", &ledger("KITE-2")).await;
    assert_eq!(count(), before);
    let calls = ask(&svc, &seen, c, "search", question, json!([long])).await;
    assert!(blocks(&calls[0]).iter().any(|text| text.contains("KITE-2")));
    assert_eq!(count(), before + 1 + documents::passages_of(&ledger("KITE-2"), 1000, 100).len(),
        "only the searchable document and the question");
    let _ = std::fs::remove_dir_all(&dir);
}
