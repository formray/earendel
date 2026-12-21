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

#[path = "chat_tools_turn/project_followup.rs"]
mod project_followup;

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
            let hint = if message["tool_calls"][0]["function"]["name"] == "write_file" {
                format!("{}\n", json!({"message":{"content":""}, "done":false, "earendel_call":{"name":"write_file","path":"private-name.docx"}}))
            } else {
                String::new()
            };
            let lines = format!(
                "{hint}{}\n{}\n",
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
async fn readback_refuses_corrupt_or_symlinked_existing_blobs() {
    let root = std::env::temp_dir().join(format!("chat-readback-corrupt-{}", std::process::id()));
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path":"a.txt","content":"first"})),
        tool_call("write_file", json!({"path":"b.txt","content":"second"})),
        json!({"role":"assistant","content":"Done."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let store = svc.store();
    let first = store.put_bytes(b"first").unwrap();
    std::fs::write(store.bytes_path(&first), b"other").unwrap();
    let second = store.bytes_path(&earendel_chat::store::sha256_hex(b"second"));
    std::fs::create_dir_all(second.parent().unwrap()).unwrap();
    std::fs::write(root.join("target"), b"second").unwrap();
    std::os::unix::fs::symlink(root.join("target"), second).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", vec![], vec![]).await;
    let conv = conv["id"].as_str().unwrap();
    let body = json!({"client_message_id":"write", "text":"Create two files"});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), body.to_string().into_bytes(), vec![]).await;
    settled(&svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 3);
    for request in &requests[1..] {
        let tool = request["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "tool").unwrap();
        let receipt: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
        assert_eq!(receipt["ok"], false);
        assert_eq!(receipt["error"], "readback_failed");
        assert!(!receipt.to_string().contains("other"));
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn readback_is_bounded_in_bytes_even_for_temporary_chats() {
    let root = std::env::temp_dir().join(format!("chat-readback-limit-{}", std::process::id()));
    let short = format!("{}x\n", "é".repeat(63));
    let long = format!("{short}y");
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path":"short.txt","content":short})),
        tool_call("write_file", json!({"path":"long.txt","content":long})),
        json!({"role":"assistant","content":"Done."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", br#"{"temporary":true}"#.to_vec(), vec![]).await;
    let conv = conv["id"].as_str().unwrap();
    let body = json!({"client_message_id":"write", "text":"Create two files"});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), body.to_string().into_bytes(), vec![]).await;
    settled(&svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let requests = seen.lock().unwrap();
    let receipts: Vec<Value> = requests[2]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool")
        .map(|m| serde_json::from_str(m["content"].as_str().unwrap()).unwrap()).collect();
    assert_eq!(receipts[0]["readback"], json!({"bytes":128, "exact_utf8":short}));
    assert_eq!(receipts[1]["readback"], json!({"bytes":129}));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn final_newline_corrects_the_same_file_and_preserves_every_other_byte() {
    let root = std::env::temp_dir().join(format!("chat-newline-{}", std::process::id()));
    let original = "  α\r\nb\nc\\n \t";
    let cases = [
        ("retry.txt", original, "lf", "  α\r\nb\nc\\n \t\n"),
        ("double.txt", "a\r\n\n", "crlf", "a\r\n\r\n"),
        ("keep.txt", "a\n\r\n", "crlf", "a\n\r\n"),
        ("source.rs", "a\r\n \r\n\n", "none", "a\r\n "),
        ("swap.txt", "a\r\n", "lf", "a\n"),
    ];
    let calls: Vec<_> = cases.iter().map(|(name, text, mode, _)| {
        tool_call("write_file", json!({"path":name,"content":text,"final_newline":mode}))["tool_calls"][0].clone()
    }).collect();
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path":"retry.txt", "content":original})),
        json!({"role":"assistant", "content":"", "tool_calls":calls}),
        json!({"role":"assistant", "content":"Done."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", vec![], vec![]).await;
    let conv = conv["id"].as_str().unwrap();
    let body = json!({"client_message_id":"write", "text":"Make the files."});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), body.to_string().into_bytes(), vec![]).await;
    settled(&svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let requests = seen.lock().unwrap().clone();
    let receipts: Vec<Value> = requests[2]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool")
        .map(|m| serde_json::from_str(m["content"].as_str().unwrap()).unwrap()).collect();
    assert_eq!(receipts.len(), cases.len() + 1);
    assert_eq!(receipts[0]["readback"]["exact_utf8"], original);
    assert_eq!(receipts[0]["file"]["id"], receipts[1]["file"]["id"]);
    for ((name, _, _, expected), receipt) in cases.iter().zip(&receipts[1..]) {
        let id = receipt["file"]["id"].as_str().unwrap();
        assert_eq!(content(&svc, id).await, expected.as_bytes(), "{name}");
    }
    assert!(receipts[0]["note"].as_str().unwrap().contains("final_newline"));
    let schema = requests[0]["tools"].as_array().unwrap().iter().find(|t| t["function"]["name"] == "write_file").unwrap();
    assert_eq!(schema["function"]["parameters"]["properties"]["final_newline"]["enum"], json!(["lf","crlf","none"]));
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn final_newline_invalid_options_do_not_write_even_one_file() {
    let root = std::env::temp_dir().join(format!("chat-bad-newline-{}", std::process::id()));
    let bad = [
        ("unsupported.txt", "test", json!("LF")),
        ("wrong.txt", "test", json!(false)),
        ("null.txt", "test", Value::Null),
        ("empty.txt", "\r\n\n", json!("none")),
        ("rendered.DOCX", "test", json!("lf")),
        ("table.csv ", "test", json!("crlf")),
    ];
    let mut calls: Vec<_> = bad.iter().map(|(name, text, mode)| {
        tool_call("write_file", json!({"path":name,"content":text,"final_newline":mode}))["tool_calls"][0].clone()
    }).collect();
    calls.push(tool_call("write_file", json!({"path":"zero.txt","content":""}))["tool_calls"][0].clone());
    let (port, seen) = fake_engine(vec![
        json!({"role":"assistant", "content":"", "tool_calls":calls}),
        json!({"role":"assistant", "content":"Done."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", vec![], vec![]).await;
    let conv = conv["id"].as_str().unwrap();
    let body = json!({"client_message_id":"write", "text":"Make the files."});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), body.to_string().into_bytes(), vec![]).await;
    let answer = settled(&svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    assert!(!answer["parts"].as_array().unwrap().iter().any(|p| p["type"] == "file"));
    let requests = seen.lock().unwrap();
    let receipts: Vec<_> = requests[1]["messages"].as_array().unwrap().iter().filter(|m| m["role"] == "tool").collect();
    assert_eq!(receipts.len(), bad.len() + 1);
    for tool in receipts {
        let receipt: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
        assert_eq!(receipt["ok"], false);
        assert_eq!(receipt["error"], "invalid_final_newline");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn readback_reports_exact_bytes_only_to_the_live_local_model_and_allows_correction() {
    let root = std::env::temp_dir().join(format!("chat-readback-{}", std::process::id()));
    let first = "aé";
    let corrected = "aé\r\n";
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path": "result.txt", "content": first})),
        tool_call("write_file", json!({"path": "result.txt", "content": corrected})),
        json!({"role": "assistant", "content": "Done."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", vec![], vec![]).await;
    let conv = conv["id"].as_str().unwrap();
    let body = json!({"client_message_id":"write", "text":"Create result.txt"});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), body.to_string().into_bytes(), vec![]).await;
    let answer = settled(&svc, conv, sent["assistant"]["id"].as_str().unwrap()).await;
    let id = answer["parts"].as_array().unwrap().iter().find(|p| p["type"] == "file").unwrap()["attachment_id"].as_str().unwrap();
    assert_eq!(content(&svc, id).await, corrected.as_bytes());
    assert!(!answer.to_string().contains("readback"), "no extra copy in history");
    let requests = seen.lock().unwrap();
    for (request, expected) in requests[1..].iter().zip([first, corrected]) {
        let tool = request["messages"].as_array().unwrap().iter().rev().find(|m| m["role"] == "tool").unwrap();
        let receipt: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
        assert_eq!(receipt["file"]["id"], id);
        assert_eq!(receipt["readback"]["bytes"], expected.len());
        assert_eq!(receipt["readback"]["exact_utf8"], expected);
    }
    assert_eq!(requests.len(), 3);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn midi_score_reaches_the_attachment_and_the_schema_is_turn_scoped() {
    let root = std::env::temp_dir().join(format!("chat-midi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let score = json!({"bpm":100,"tracks":[{"name":"Keys","channel":2,"notes":[[0,1,69,76]]}]});
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path":"Rhodes.mid", "content":score.to_string()})),
        json!({"role":"assistant","content":"Saved."}),
        json!({"role":"assistant","content":"Yes."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc,"POST","/conversations",b"{}".to_vec(),vec![]).await;
    let id = conv["id"].as_str().unwrap();
    for (cmid, text) in [("m1","Compose a MIDI file Rhodes.mid."), ("m2","Did it work?")] {
        let body = json!({"client_message_id":cmid, "text":text});
        let (_, sent) = call(&svc, "POST", &format!("/conversations/{id}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
        let answer = settled(&svc,id,sent["assistant"]["id"].as_str().unwrap()).await;
        if cmid == "m1" {
            let item = answer["parts"].as_array().unwrap().iter().find(|p| p["type"]=="file").unwrap();
            let bytes = content(&svc,item["attachment_id"].as_str().unwrap()).await;
            assert!(bytes.starts_with(b"MThd"));
            assert!(bytes.windows(3).any(|s| s == [0x91, 69, 76]));
        }
    }
    let calls = seen.lock().unwrap();
    assert!(calls[0]["tools"].to_string().contains("quarter notes"));
    assert!(!calls.last().unwrap()["tools"].to_string().contains("quarter notes"));
}

#[tokio::test]
async fn downloadable_midi_recovers_a_missing_attachment_without_starting_a_project() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-midi-download-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let score = json!({"bpm":115,"tracks":[{"name":"Keys","channel":1,"notes":[[0,1,62,80]]}]});
    let (port, seen) = fake_engine(vec![
        json!({"role":"assistant","content":"Here is the music."}),
        tool_call("write_file", json!({"path":"Studio.midi", "content":score.to_string()})),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc,"POST","/conversations",b"{}".to_vec(),vec![]).await;
    let id = conv["id"].as_str().unwrap();
    let body = json!({"client_message_id":"m1", "text":"Vorrei un file MIDI da scaricare con un re."});
    let (_, sent) = call(&svc, "POST", &format!("/conversations/{id}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
    let answer = settled(&svc,id,sent["assistant"]["id"].as_str().unwrap()).await;
    let calls = seen.lock().unwrap().clone();
    assert!(calls[0]["tools"].to_string().contains("quarter notes"));
    assert!(!calls[0]["tools"].as_array().unwrap().iter().any(|t| t["function"]["name"] == "start_project"));
    assert_eq!(calls.len(), 2);
    let item = answer["parts"].as_array().unwrap().iter().find(|p| p["type"]=="file").unwrap();
    let bytes = content(&svc,item["attachment_id"].as_str().unwrap()).await;
    assert!(bytes.starts_with(b"MThd"));
    assert!(bytes.windows(3).any(|s| s == [0x90, 62, 80]));
}

#[tokio::test]
async fn midi_variation_uses_real_source_and_never_replaces_it() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-midi-edit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let score = json!({"bpm":100,"tracks":[
        {"name":"Keys","channel":2,"notes":[[0,4,69,76],[4,4,67,84]]},
        {"name":"Bass","channel":1,"notes":[[0,4,45,91],[4,4,47,83]]}
    ]});
    let forged = json!({"bpm":90,"tracks":[{"name":"Bass","channel":1,"notes":[[0,1,44,55]]}]});
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path":"Glass.mid", "content":score.to_string()})),
        json!({"role":"assistant","content":"Saved."}),
        tool_call("write_file", json!({"path":"Glass.mid", "content":forged.to_string()})),
        tool_call("write_file", json!({"path":"New.mid", "content":forged.to_string()})),
        tool_call("write_file", json!({"path":"Glass.mid","channel":1,"first_bar":2,"last_bar":2,"semitones":-12})),
        tool_call("write_file", json!({"path":"New.mid","channel":1,"first_bar":2,"last_bar":2,"semitones":-12})),
        json!({"role":"assistant","content":"Done."}),
        tool_call("write_file", json!({"path":"Glass.mid", "content":forged.to_string()})),
        json!({"role":"assistant","content":"Could not replace the file."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc,"POST","/conversations",b"{}".to_vec(),vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let ask = |cmid: &'static str, text: &'static str| {
        let (svc, conv) = (svc.clone(), conv.clone());
        async move {
            let body = json!({"client_message_id": cmid, "text": text});
            let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
            settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
        }
    };
    let cards = |msg: &Value| msg["parts"].as_array().unwrap().iter().filter(|p| p["type"]=="file")
        .map(|p| p["attachment_id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let original = ask("one","Compose a MIDI file Glass.mid.").await;
    let id = cards(&original)[0].clone();
    let before = content(&svc,&id).await;
    let changed = ask("two","Lower the bass in bar 2 by an octave in Glass.mid. Save as New.mid.").await;
    assert!(before == content(&svc,&id).await, "original changed");
    let new = cards(&changed);
    assert_eq!(new.len(),1);
    assert_ne!(new[0],id);
    let mut expected = before.clone();
    for status in [0x90,0x80] {
        let pos = expected.windows(2).position(|w| w == [status,47]).unwrap();
        expected[pos+1]=35;
    }
    assert_eq!(content(&svc,&new[0]).await,expected);
    let other = ask("three","Tell me the tempo.").await;
    assert!(cards(&other).is_empty());
    assert_eq!(before,content(&svc,&id).await);
    let calls = seen.lock().unwrap();
    let schema = calls[2]["tools"].as_array().unwrap().iter().find(|t| t["function"]["name"]=="write_file").unwrap();
    assert!(schema["function"]["parameters"]["properties"]["semitones"].is_object());
    assert!(schema["function"]["description"].as_str().unwrap().contains("Bass"));
    assert!(!calls.last().unwrap()["tools"].to_string().contains("first_bar"));
}

#[tokio::test]
async fn explanation_only_on_a_fresh_chat_cannot_execute_an_invented_write() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-explain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path":"extra.txt","content":"No."})),
        json!({"role":"assistant","content":"Counts the lines."}),
        tool_call("write_file", json!({"path":"note.txt","content":"done"})),
        json!({"role":"assistant","content":"Ready."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let id = conv["id"].as_str().unwrap();
    for (cmid, text) in [("first", "Do not run anything. Just explain what wc -l does."),
                         ("next", "Create a file called note.txt with the word 'done'.")] {
        let body = json!({"client_message_id": cmid, "text": text});
        let (_, sent) = call(&svc, "POST", &format!("/conversations/{id}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
        let reply = settled(&svc, id, sent["assistant"]["id"].as_str().unwrap()).await;
        if cmid == "first" {
            assert!(!reply["parts"].as_array().unwrap().iter().any(|p| matches!(p["type"].as_str(), Some("file" | "job" | "tool_call"))), "{reply}");
            assert!(reply["parts"].to_string().contains("Counts the lines."));
        } else {
            let files = reply["parts"].as_array().unwrap().iter().filter(|p| p["type"]=="file").collect::<Vec<_>>();
            assert_eq!(files.len(), 1);
            assert_eq!(content(&svc, files[0]["attachment_id"].as_str().unwrap()).await, b"done");
        }
    }
    let calls = seen.lock().unwrap();
    assert_eq!(calls.len(), 4);
    for call in &calls[..2] {
        assert!(call["tools"].as_array().is_none_or(Vec::is_empty));
    }
    assert!(offered(&calls[2]).iter().any(|name| name=="write_file"));
}

#[tokio::test]
async fn read_only_file_question_cannot_replace_the_delivery_even_with_a_hallucinated_call() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-read-only-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path":"Brief.pdf","content":"# Original"})),
        json!({"role":"assistant","content":"Saved."}),
        tool_call("write_file", json!({"path":"Brief.pdf","content":"Incorrect."})),
        json!({"role":"assistant","content":"Original [1]."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc,"POST","/conversations",b"{}".to_vec(),vec![]).await;
    let conv = conv["id"].as_str().unwrap().to_string();
    let ask = |cmid: &'static str, text: &'static str| {
        let (svc, conv) = (svc.clone(), conv.clone());
        async move {
            let body = json!({"client_message_id": cmid, "text": text});
            let (_, sent) = call(&svc, "POST", &format!("/conversations/{conv}/messages"), serde_json::to_vec(&body).unwrap(), vec![]).await;
            settled(&svc, &conv, sent["assistant"]["id"].as_str().unwrap()).await
        }
    };
    let cards = |msg: &Value| msg["parts"].as_array().unwrap().iter().filter(|p| p["type"]=="file")
        .map(|p| p["attachment_id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let original = ask("one","Create a PDF document named Brief.pdf.").await;
    let id = cards(&original)[0].clone();
    let before = content(&svc,&id).await;
    let answer = ask("two","Riapri Brief.pdf e dimmi il titolo. Non creare nulla.").await;
    assert!(cards(&answer).is_empty());
    assert_eq!(before,content(&svc,&id).await);
    assert!(answer["parts"].as_array().unwrap().iter().any(|p| p["type"]=="sources"));
    assert!(!offered(&seen.lock().unwrap()[2]).iter().any(|s| s=="write_file" || s=="start_project"));
}

#[tokio::test]
async fn named_word_patch_changes_only_the_requested_fragments() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-tools-patch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let doc = "# Handoff\n\nKeep this **errror**.\n\n| Place | Time |\n|---|---|\n| East room | 17:30 |\n\n[pagebreak]\n\n[Instructions](https://example.org)";
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path":"Brief.docx", "content":doc})),
        json!({"role":"assistant", "content":"Saved."}),
        tool_call("write_file", json!({"path":"Brief.docx","content":"A lossy rewrite."})),
        tool_call("write_file", json!({"path":"Brief.docx","edits":[
            {"old":"East room","new":"West room"},{"old":"17:30","new":"09:00"}
        ]})),
        json!({"role":"assistant", "content":"Updated."}),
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

    let first = ask("create", "Please create a Word document named Brief.docx.").await;
    let id = file_of(&first).unwrap();
    let before = content(&svc, &id).await;
    let second = ask("patch", "In Brief.docx change only East room to West room and 17:30 to 09:00. Keep everything else exactly as it is.").await;
    let after = content(&svc, &id).await;
    let entries = |data: &[u8]| {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
        (0..archive.len()).map(|i| {
            let mut item = archive.by_index(i).unwrap();
            let mut xml = String::new();
            std::io::Read::read_to_string(&mut item, &mut xml).unwrap();
            (item.name().to_owned(), xml)
        }).collect::<std::collections::BTreeMap<_,_>>()
    };
    let mut expected = entries(&before);
    let body = expected.get_mut("word/document.xml").unwrap();
    assert!(body.contains("East room") && body.contains("17:30"));
    *body = body.replace("East room","West room").replace("17:30","09:00");
    assert!(entries(&after) == expected, "full rewrite or unrelated change in Word package");
    assert_eq!(file_of(&second).as_deref(), Some(id.as_str()));
    let seen = seen.lock().unwrap();
    assert!(seen[2]["tools"].as_array().unwrap().iter().any(|t| t["function"]["parameters"]["properties"]["edits"].is_object()));
    assert!(!seen[0]["tools"].to_string().contains("\"edits\""));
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
    {
        let db = rusqlite::Connection::open_with_flags(root.join("chat/chat.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut events = db.prepare("SELECT frame FROM events WHERE stream=?1 ORDER BY seq").unwrap();
        let frames: Vec<Value> = events.query_map([&conv], |r| r.get::<_, String>(0)).unwrap()
            .map(|r| serde_json::from_str(&r.unwrap()).unwrap()).collect();
        let activities: Vec<_> = frames.iter().filter(|e| e["type"] == "turn.activity").map(|e| &e["data"]).collect();
        assert_eq!(activities, [
            &json!({"message_id":first["id"], "preparing_file":true}),
            &json!({"message_id":first["id"], "preparing_file":false}),
        ]);
        let prepared = frames.iter().rposition(|e| e["type"] == "turn.activity").unwrap();
        let dispatched = frames.iter().position(|e| e["type"] == "part.added" && e["data"]["part"]["type"] == "tool_call").unwrap();
        assert!(prepared < dispatched, "preparation ends before execution");
    }
    let id = file_of(&first).expect("the answer carries the file");
    let docx = content(&svc, &id).await;
    let text = format!("{:?}", earendel_documents::extract_in_thread(earendel_documents::Kind::of("a.docx").unwrap(), &docx, &earendel_documents::LIMITS));
    assert!(text.contains("Consulting") && text.contains("240"), "a real Word file: {text}");
    let tool = seen.lock().unwrap()[1]["messages"].as_array().unwrap().iter().find(|m| m["role"] == "tool").unwrap().clone();
    let receipt: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
    assert_eq!(receipt["file"]["id"], id.as_str());
    assert_eq!(receipt["readback"], json!({"bytes": docx.len()}));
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

/// The ordinary model endpoint receives only the guide for this user message.
/// Test the actual bytes after a model invents a text payload for a WAV.
#[tokio::test]
async fn local_skills_measure_and_cut_an_upload_then_leave_the_next_topic_alone() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-audio-{}", std::process::id()));
    let (port, seen) = fake_engine(vec![
        json!({"role":"assistant","content":"Measured."}),
        tool_call("write_file", json!({"path":"source.wav","content":"invalid"})),
        tool_call("write_file", json!({"path":"clip.wav","start_seconds":0.25,"end_seconds":0.75})),
        json!({"role":"assistant","content":"Done."}),
        json!({"role":"assistant","content":"Rome."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let id = conv["id"].as_str().unwrap();
    let mut wav = b"RIFF".to_vec();
    wav.extend(16036u32.to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16000u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(16000u32.to_le_bytes());
    for i in 0..8000i16 {
        wav.extend(i.to_le_bytes());
    }
    let headers = vec![
        ("X-Name".into(), "source.wav".into()),
        ("Content-Type".into(), "audio/wav".into()),
        ("X-Conversation-Id".into(), id.to_owned()),
    ];
    let (status, file) = call(&svc, "POST", "/attachments", wav.clone(), headers).await;
    assert_eq!(status, 201);
    for (cmid, q, a) in [
        ("a", "Quanto dura questa registrazione e qual è il picco? Rispondi solo in chat.", json!([file["id"]])),
        ("b", "Da source.wav ritaglia tra 0,25 e 0,75 secondi e salva clip.wav.", json!([])),
        ("c", "What is the capital of Italy?", json!([])),
    ] {
        let body = json!({"client_message_id":cmid,"text":q,"attachments":a});
        let (_, sent) =
            call(&svc, "POST", &format!("/conversations/{id}/messages"), serde_json::to_vec(&body).unwrap(), vec![])
                .await;
        let answer = settled(&svc, id, sent["assistant"]["id"].as_str().unwrap()).await;
        let parts = answer["parts"].as_array().unwrap();
        if cmid == "a" {
            assert!(parts.iter().any(|p| p["name"] == "analyze_audio" && p["status"] == "ok"), "{answer}");
        }
        if cmid == "b" {
            let cards = parts.iter().filter(|p| p["type"] == "file").collect::<Vec<_>>();
            assert_eq!(cards.len(), 1, "{answer}");
            let bytes = content(&svc, cards[0]["attachment_id"].as_str().unwrap()).await;
            assert_eq!(&bytes[44..], &wav[4044..12044]);
            assert_eq!(content(&svc, file["id"].as_str().unwrap()).await, wav);
        }
    }
    let requests = seen.lock().unwrap();
    assert!(requests[0]["messages"].to_string().contains("peak_dbfs"));
    assert!(!offered(&requests[0]).iter().any(|x| x == "write_file"));
    assert!(requests[1]["tools"].to_string().contains("start_seconds"));
    assert!(!requests.last().unwrap()["messages"][0]["content"].as_str().unwrap().contains("earendel-music"));
    assert!(!requests.last().unwrap()["tools"].to_string().contains("start_seconds"));
}

#[tokio::test]
async fn local_skills_render_a_named_midi_and_preserve_the_score() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("chat-audition-{}", std::process::id()));
    let score = json!({"bpm":120,"tracks":[{"name":"Keys","channel":2,"notes":[[0,2,69,76]]}]});
    let (port, seen) = fake_engine(vec![
        tool_call("write_file", json!({"path":"Phrase.mid","content":score.to_string()})),
        json!({"role":"assistant","content":"Saved."}),
        tool_call("write_file", json!({"path":"Phrase.wav","channel":2})),
        json!({"role":"assistant","content":"Saved."}),
    ]);
    let runner = ArcRunner { projects: root.join("projects"), engine_port: Some(port), web: None };
    let svc = ChatService::open(&root.join("chat"), Config::default(), Arc::new(runner)).unwrap();
    let (_, conv) = call(&svc, "POST", "/conversations", b"{}".to_vec(), vec![]).await;
    let id = conv["id"].as_str().unwrap();
    let mut ids = Vec::new();
    for (cmid, q) in [
        ("a", "Write an original MIDI file Phrase.mid."),
        ("b", "Render channel 2 of Phrase.mid as a WAV preview called Phrase.wav."),
    ] {
        let body = json!({"client_message_id":cmid,"text":q});
        let (_, sent) =
            call(&svc, "POST", &format!("/conversations/{id}/messages"), serde_json::to_vec(&body).unwrap(), vec![])
                .await;
        let answer = settled(&svc, id, sent["assistant"]["id"].as_str().unwrap()).await;
        ids.push(
            answer["parts"].as_array().unwrap().iter().find(|p| p["type"] == "file").expect("delivery")
                ["attachment_id"]
                .as_str()
                .unwrap()
                .to_string(),
        );
    }
    let wav = content(&svc, &ids[1]).await;
    assert!(wav.starts_with(b"RIFF") && wav.len() == 44 + 48000 * 4);
    assert!(wav[44..].iter().any(|x| *x != 0));
    assert!(content(&svc, &ids[0]).await.starts_with(b"MThd"));
    let requests = seen.lock().unwrap();
    assert!(requests[0]["messages"][0]["content"].as_str().unwrap().contains("earendel-music"));
    // Composition needs a duration reference. Export of the verified
    // events must use the recorded durations instead of re-scoring them.
    let creating = requests[0]["tools"].to_string();
    assert!(creating.contains("semibreve") && creating.contains("duration"));
    assert!(!requests[2]["tools"].to_string().contains("semibreve"));
    assert!(requests[2]["tools"].to_string().contains("channel"));
}
